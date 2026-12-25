//! FSM coverage (`--code-coverage=fsm`): the states a state machine can take
//! and the transitions the source declares between them.
//!
//! A state machine is recognised on the elaborated design, before any block is
//! lowered, from the clocked block that writes its state variable. The state
//! variable is a scalar integral signal of at most 64 bits that the block
//! assigns from a constant or from one variable — the two shapes real FSMs
//! take (`state <= RUN;` and `state <= next;`). Its states are the members of
//! its enum type, the labels its `case` items compare it against and the
//! constants assigned to it or to its next-state variable; the transitions are
//! the `(label, assigned constant)` pairs those branches spell out.
//!
//! Counting is done by the runtime, not by the structure: every assignment to
//! the state variable is preceded by `$__xz_fsm(<fsm>, <value>)`, which reads
//! the variable's current value (the arc's source — the hook runs before the
//! assignment lands, and a nonblocking assignment lands later still), maps
//! both values to their states with one binary search each and adds one to the
//! state's counter and to the arc's. A value that is not a declared state (X
//! during reset, a value from a `default` arm) counts nothing, so a run is
//! never credited with a transition the source does not declare. The cost is
//! two lookups per state assignment and nothing at all in a run that asks for
//! no FSM coverage.
use super::*;
use crate::compiler::elaborate::AlwaysBlock;
use code_cov::{marker_id, CodeCov};

/// The name a state goes by in the report: an instance's elaboration
/// qualifies the names it copies (`u0.IDLE`), and the source's is the leaf.
pub(super) fn state_label(name: &str) -> String {
    name.rsplit('.').next().unwrap_or(name).to_string()
}

/// One state of an extracted machine: the name the source gives it, its value
/// and the statement counter a hit lands in.
pub(super) struct FsmStateSite {
    pub name: String,
    pub value: u64,
    pub counter: u32,
}

/// An extracted machine: the state variable, its states in value order, and
/// the declared transitions as an `n * n` table of counter ids (`u32::MAX`
/// where the source declares no transition between the two states).
pub(super) struct FsmSite {
    pub scope: u32,
    /// The state variable's name within its scope.
    pub var: String,
    /// Signal whose value before an assignment is the transition's source.
    pub signal: u32,
    pub width: u32,
    pub states: Vec<FsmStateSite>,
    pub arc: Vec<u32>,
}

impl FsmSite {
    fn index_of(&self, value: u64) -> Option<usize> {
        self.states
            .binary_search_by_key(&value, |s| s.value)
            .ok()
    }

    fn arc_counter(&self, from: usize, to: usize) -> Option<u32> {
        match self.arc.get(from * self.states.len() + to) {
            Some(&c) if c != u32::MAX => Some(c),
            _ => None,
        }
    }
}

/// A state machine found while planning, before its counters exist.
struct Draft {
    scope: u32,
    var: String,
    /// Variables the machine assigns its state variable from (`state <= next`).
    next: Vec<String>,
    signal: u32,
    width: u32,
    states: BTreeMap<u64, String>,
    arcs: BTreeSet<(u64, u64)>,
    /// How many of `states` came from the variable's enum type.
    enum_states: usize,
}

impl Draft {
    fn mask(&self, value: u64) -> u64 {
        if self.width >= 64 {
            value
        } else {
            value & ((1u64 << self.width) - 1)
        }
    }

    /// The variables a branch's assignments spell out: the state variable
    /// itself and its next-state variables.
    fn targets(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.var.as_str()).chain(self.next.iter().map(String::as_str))
    }
}

/// The single-segment identifier an expression names, if it names one.
fn simple_name(e: &Expression) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(h) if h.path.len() == 1 => Some(h.path[0].name.name.as_str()),
        _ => None,
    }
}

fn peel(e: &Expression) -> &Expression {
    let mut e = e;
    while let ExprKind::Paren(inner) = &e.kind {
        e = inner;
    }
    e
}

/// The value and reported name of a constant state expression: an enum
/// member, a parameter or a literal.
fn state_const(e: &Expression, params: &HashMap<String, Value>) -> Option<(u64, String)> {
    let e = peel(e);
    let value = xezim_core::elaborate::const_eval_i64_with_params(e, Some(params))?;
    let name = match simple_name(e) {
        Some(n) => n.to_string(),
        None => (value as u64).to_string(),
    };
    Some((value as u64, name))
}

impl Simulator {
    /// Plan the design's state machines and their counters. Runs before the
    /// always blocks are instrumented, which is where the hooks go.
    pub(super) fn cov_plan_fsms(
        &mut self,
        cov: &mut CodeCov,
        inst_paths: &HashSet<String>,
        blocks: &[AlwaysBlock],
    ) {
        if cov.kinds & (KIND_FSM_STATE | KIND_FSM_TRANSITION) == 0 {
            return;
        }
        let mut drafts: Vec<Draft> = Vec::new();
        let mut seen: HashMap<(u32, String), usize> = HashMap::default();
        for ab in blocks {
            if !Self::fsm_clocked(ab) {
                continue;
            }
            let Some(scope) = Self::cov_instance_scope(&self.module, cov, inst_paths, &ab.scope)
            else {
                continue;
            };
            let mut assigned: Vec<(String, Option<String>)> = Vec::new();
            Self::fsm_assignments(&ab.stmt, &mut assigned);
            for (var, next) in assigned {
                if let Some(&i) = seen.get(&(scope, var.clone())) {
                    if let Some(n) = next {
                        if !drafts[i].next.contains(&n) {
                            drafts[i].next.push(n);
                        }
                    }
                    continue;
                }
                let Some((signal, width)) = self.fsm_signal(&ab.scope, &var) else {
                    continue;
                };
                // A wide state vector is not a state machine: the arc table
                // and the value search would both explode.
                if width == 0 || width > 64 {
                    continue;
                }
                seen.insert((scope, var.clone()), drafts.len());
                drafts.push(Draft {
                    scope,
                    var,
                    next: next.into_iter().collect(),
                    signal,
                    width,
                    states: BTreeMap::new(),
                    arcs: BTreeSet::new(),
                    enum_states: 0,
                });
            }
        }
        if drafts.is_empty() {
            return;
        }
        let params = std::mem::take(&mut self.module.parameters);
        // Pass two: the states and declared transitions, from the branches
        // that label the state variable — in this block for a machine whose
        // clocked block spells out the next state, in whatever block computes
        // the next-state variable otherwise.
        // Index once so each candidate visits only blocks in its own instance.
        let mut by_scope: HashMap<u32, Vec<&AlwaysBlock>> = HashMap::default();
        for ab in blocks {
            if let Some(scope) = Self::cov_instance_scope(&self.module, cov, inst_paths, &ab.scope) {
                by_scope.entry(scope).or_default().push(ab);
            }
        }
        for d in drafts.iter_mut() {
            for ab in by_scope.get(&d.scope).into_iter().flatten() {
                let (mut states, mut arcs) = (BTreeMap::new(), BTreeSet::new());
                Self::fsm_scan(d, &ab.stmt, &params, &[], &mut states, &mut arcs);
                d.states.extend(states);
                d.arcs.extend(arcs);
            }
            let members = self.fsm_enum_states(&d.var);
            d.enum_states = members.len();
            for (value, name) in members {
                d.states.entry(d.mask(value)).or_insert(name);
            }
        }
        self.module.parameters = params;
        for d in drafts {
            // A state machine has states to be in and ways to move between
            // them. An enum type says that by itself; without one, a lone
            // constant assignment is a counter or a flag, not a machine.
            if d.enum_states < 2 && (d.states.len() < 2 || d.arcs.is_empty()) {
                continue;
            }
            if d.states.len() > 64 {
                continue;
            }
            let states: Vec<(u64, String)> = d.states.into_iter().collect();
            let n = states.len();
            let mut arc = vec![u32::MAX; n * n];
            let index = |value: u64| states.binary_search_by_key(&value, |s| s.0).ok();
            for (from, to) in d.arcs {
                let (Some(from), Some(to)) = (index(from), index(to)) else {
                    continue;
                };
                if arc[from * n + to] == u32::MAX {
                    arc[from * n + to] = cov.next_counter();
                }
            }
            let states: Vec<FsmStateSite> = states
                .into_iter()
                .map(|(value, name)| FsmStateSite {
                    name,
                    value,
                    counter: cov.next_counter(),
                })
                .collect();
            let id = cov.fsms.len() as u32;
            cov.fsms.push(FsmSite {
                scope: d.scope,
                var: d.var.clone(),
                signal: d.signal,
                width: d.width,
                states,
                arc,
            });
            cov.fsm_index.insert((d.scope, d.var), id);
        }
    }

    /// A block whose body starts on a clock edge.
    fn fsm_clocked(ab: &AlwaysBlock) -> bool {
        if matches!(ab.kind, crate::ast::decl::AlwaysKind::AlwaysFf) {
            return true;
        }
        match &ab.stmt.kind {
            StatementKind::TimingControl {
                control: TimingControl::Event(EventControl::EventExpr(list)),
                ..
            } => list.iter().any(|e| e.edge.is_some()),
            _ => false,
        }
    }

    /// The state-variable assignments of a block, with the variable each one
    /// assigns from when the value is a plain variable rather than a constant.
    fn fsm_assignments(s: &Statement, out: &mut Vec<(String, Option<String>)>) {
        match &s.kind {
            StatementKind::BlockingAssign { lvalue, rvalue }
            | StatementKind::NonblockingAssign {
                lvalue,
                rvalue,
                delay: _,
            } => {
                let Some(name) = simple_name(lvalue) else {
                    return;
                };
                let next = match peel(rvalue).kind {
                    ExprKind::Ident(_) => simple_name(rvalue).map(str::to_string),
                    _ => None,
                };
                // `state <= state` and self-compares are not transitions.
                out.push((name.to_string(), next.filter(|n| n != name)));
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                for c in stmts.iter() {
                    Self::fsm_assignments(c, out);
                }
            }
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::fsm_assignments(then_stmt, out);
                if let Some(e) = else_stmt {
                    Self::fsm_assignments(e, out);
                }
            }
            StatementKind::Case { items, .. } => {
                for item in items {
                    Self::fsm_assignments(&item.stmt, out);
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => Self::fsm_assignments(body, out),
            _ => {}
        }
    }

    /// The state variable's signal id and width. The block's scope names the
    /// instance the variable lives in; the signal table names it as written
    /// inside the instance or as its path from the top.
    fn fsm_signal(&self, scope: &str, name: &str) -> Option<(u32, u32)> {
        let mut full = String::new();
        if !scope.is_empty() {
            full.push_str(scope);
            full.push('.');
        }
        full.push_str(name);
        let id = [full.as_str(), name]
            .into_iter()
            .find_map(|n| self.signal_name_to_id.get(n).copied())?;
        let width = self.signal_widths.get(id).copied().unwrap_or(0);
        if self.signal_real.get(id).copied().unwrap_or(false) {
            return None;
        }
        Some((id as u32, width))
    }

    /// The members of the state variable's enum type, when it has one: they
    /// are states a run must reach even if no branch mentions them.
    fn fsm_enum_states(&self, var: &str) -> Vec<(u64, String)> {
        let Some(mut ty) = self.module.var_decl_types.get(var).cloned() else {
            return Vec::new();
        };
        // A typedef hides the enum; follow it (bounded, `typedef a b; ` loops
        // are rejected at elaboration already).
        for _ in 0..8 {
            let DataType::TypeReference { name, .. } = &ty else {
                break;
            };
            let tn = &name.name.name;
            let found = self
                .module
                .typedef_types
                .get(tn.as_str())
                .or_else(|| {
                    tn.rsplit_once("::")
                        .and_then(|(_, leaf)| self.module.typedef_types.get(leaf))
                })
                .cloned();
            match found {
                Some(next) => ty = next,
                None => return Vec::new(),
            }
        }
        let DataType::Enum(e) = &ty else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut next = 0i64;
        for m in &e.members {
            let base = match &m.init {
                Some(init) => {
                    xezim_core::elaborate::const_eval_i64_with_params(
                        init,
                        Some(&self.module.parameters),
                    )
                }
                None => Some(next),
            };
            let Some(base) = base else { break };
            match &m.range {
                // §6.19.2: `A[N]` names A0…A(N-1), `A[N:M]` AN…AM.
                Some((lo, hi)) => {
                    let eval = |e| {
                        xezim_core::elaborate::const_eval_i64_with_params(
                            e,
                            Some(&self.module.parameters),
                        )
                    };
                    let (Some(lo), hi) = (eval(lo), eval(hi).unwrap_or(base)) else {
                        continue;
                    };
                    for i in lo.min(hi)..=lo.max(hi) {
                        out.push((i as u64, format!("{}{i}", state_label(&m.name.name))));
                    }
                    next = lo.max(hi) + 1;
                }
                None => {
                    out.push((base as u64, state_label(&m.name.name)));
                    next = base + 1;
                }
            }
        }
        out
    }

    /// Collect the states and declared transitions a block spells out for
    /// `d`. `cur` holds the source states the enclosing labels select.
    fn fsm_scan(
        d: &Draft,
        s: &Statement,
        params: &HashMap<String, Value>,
        cur: &[u64],
        states: &mut BTreeMap<u64, String>,
        arcs: &mut BTreeSet<(u64, u64)>,
    ) {
        match &s.kind {
            // `case (state)`: each item's labels are the source states of the
            // assignments in it.
            StatementKind::Case { expr, items, .. }
                if simple_name(expr) == Some(d.var.as_str()) =>
            {
                for item in items {
                    let mut labels: Vec<u64> = Vec::new();
                    if !item.is_default {
                        let mut known = true;
                        for p in &item.patterns {
                            match state_const(p, params) {
                                Some((v, name)) => {
                                    let v = d.mask(v);
                                    states.entry(v).or_insert_with(|| state_label(&name));
                                    labels.push(v);
                                }
                                // A label that is not a constant (`case` on a
                                // wider expression) attributes nothing.
                                None => {
                                    known = false;
                                    break;
                                }
                            }
                        }
                        if !known {
                            continue;
                        }
                    }
                    let branch: Vec<u64> = if item.is_default {
                        cur.to_vec()
                    } else if cur.is_empty() {
                        labels
                    } else {
                        labels.into_iter().filter(|l| cur.contains(l)).collect()
                    };
                    Self::fsm_scan(d, &item.stmt, params, &branch, states, arcs);
                }
            }
            // `if (state == S)`: the then branch is `S`, the else branch stays
            // open (it is some other state).
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                match Self::eq_state(condition, &d.var, params) {
                    Some((v, name)) => {
                        let v = d.mask(v);
                        states.entry(v).or_insert_with(|| state_label(&name));
                        let narrowed: Vec<u64> = if cur.is_empty() {
                            vec![v]
                        } else {
                            cur.iter().copied().filter(|&c| c == v).collect()
                        };
                        if !narrowed.is_empty() {
                            Self::fsm_scan(d, then_stmt, params, &narrowed, states, arcs);
                        }
                        if let Some(e) = else_stmt {
                            Self::fsm_scan(d, e, params, cur, states, arcs);
                        }
                    }
                    None => {
                        Self::fsm_scan(d, then_stmt, params, cur, states, arcs);
                        if let Some(e) = else_stmt {
                            Self::fsm_scan(d, e, params, cur, states, arcs);
                        }
                    }
                }
            }
            StatementKind::BlockingAssign { lvalue, rvalue }
            | StatementKind::NonblockingAssign {
                lvalue,
                rvalue,
                delay: _,
            } => {
                let Some(target) = simple_name(lvalue) else {
                    return;
                };
                if !d.targets().any(|t| t == target) {
                    return;
                }
                let Some((v, name)) = state_const(rvalue, params) else {
                    return;
                };
                let v = d.mask(v);
                states.entry(v).or_insert_with(|| state_label(&name));
                for &from in cur {
                    arcs.insert((from, v));
                }
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                for c in stmts.iter() {
                    Self::fsm_scan(d, c, params, cur, states, arcs);
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body }
            | StatementKind::TimingControl { stmt: body, .. }
            | StatementKind::Wait { stmt: body, .. } => {
                Self::fsm_scan(d, body, params, cur, states, arcs)
            }
            StatementKind::Case { items, .. } => {
                for item in items {
                    Self::fsm_scan(d, &item.stmt, params, cur, states, arcs);
                }
            }
            _ => {}
        }
    }

    /// `state == S` (either operand order), the shape an `if` chain uses.
    fn eq_state(
        condition: &Expression,
        var: &str,
        params: &HashMap<String, Value>,
    ) -> Option<(u64, String)> {
        let ExprKind::Binary { op, left, right } = &peel(condition).kind else {
            return None;
        };
        if !matches!(op, BinaryOp::Eq | BinaryOp::CaseEq) {
            return None;
        }
        if simple_name(left) == Some(var) {
            state_const(right, params)
        } else if simple_name(right) == Some(var) {
            state_const(left, params)
        } else {
            None
        }
    }

    /// `$__xz_fsm(<fsm>, <value>)` (interpreter side): count the transition
    /// into `<value>` from the state variable's current value.
    pub(super) fn cov_fsm(&mut self, args: &[Expression]) {
        if !self.code_cov_enabled {
            return;
        }
        let Some(fsm) = args.first().and_then(marker_id) else {
            return;
        };
        let Some(expr) = args.get(1) else {
            return;
        };
        let value = self.eval_expr(expr);
        // X/Z is not a state: nothing to count.
        let Some(value) = value.to_i64() else {
            return;
        };
        self.fsm_record(fsm, value as u64);
    }

    /// Count one state entry and the arc that led to it. Out of line: the
    /// executors' hot loops carry a single call.
    #[inline(never)]
    pub(super) fn fsm_record(&mut self, fsm: u32, value: u64) {
        let Some(cov) = self.code_cov.as_ref() else {
            return;
        };
        let Some(site) = cov.fsms.get(fsm as usize) else {
            return;
        };
        let mask = if site.width >= 64 {
            u64::MAX
        } else {
            (1u64 << site.width) - 1
        };
        let Some(to) = site.index_of(value & mask) else {
            return;
        };
        let from = self
            .fsm_signal_value(site.signal, mask)
            .and_then(|old| site.index_of(old));
        let state_counter = site.states[to].counter;
        let arc_counter = from.and_then(|from| site.arc_counter(from, to));
        let hits = &mut self.code_cov_hits;
        if let Some(h) = hits.get_mut(state_counter as usize) {
            *h += 1;
        }
        if let Some(h) = arc_counter.and_then(|c| hits.get_mut(c as usize)) {
            *h += 1;
        }
    }

    /// The state variable's value at the hook, `None` while any bit is X/Z.
    fn fsm_signal_value(&self, signal: u32, mask: u64) -> Option<u64> {
        let id = signal as usize;
        let (v, x) = match self.signal_inline_bits.get(id) {
            Some(sl) => (sl[0], sl[1]),
            None => self.signal_table.get(id)?.raw_bits(),
        };
        (x == 0).then_some(v & mask)
    }
}
