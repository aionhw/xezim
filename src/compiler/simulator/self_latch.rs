//! `@*` blocks that read a variable before they overwrite it.
//!
//! IEEE 1800-2023 §9.4.2.2, §4.4: `always @(*) begin d = sel ? in : q; q = aq;
//! end` runs at each change of its inputs. When `sel` follows the same clock
//! as `aq` through some logic, its change comes after `aq`'s, so the block
//! runs twice and the second run reads the new `q`. The settle loop runs an
//! entry once, after all its inputs have settled, and left `d` on the old `q`.
//! Such an entry runs a second time when the source of an overwritten
//! variable changed two or more combinational levels before its last input,
//! counted along the signals that did change.
//! When nothing arrives that late, the block runs once, and `c = b; b = a;`
//! stays one change behind, as written.

use super::bytecode::Insn;
use super::comb_compilation::signal_id_u32;
use super::*;

/// One signal in the sensitivity of a self-latching entry.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct SelfLatchInput {
    id: u32,
    /// An overwritten variable takes its new value from this signal.
    source: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SelfLatch {
    pub(super) inputs: Vec<SelfLatchInput>,
    /// In the first self-latching entry only (`set_self_latch_cone`).
    cone: Vec<ConeEntry>,
}

/// Inputs above this count keep the single run.
const MAX_INPUTS: usize = 256;

/// A variable by name, with the index of an element when that is a literal.
#[derive(Clone, PartialEq)]
struct Var {
    base: String,
    index: Option<i64>,
    /// Names only some bits, members or elements of it, or an unknown one.
    part: bool,
}

impl Var {
    fn of(e: &Expression) -> Option<Self> {
        match &e.kind {
            ExprKind::Paren(e) => Self::of(e),
            ExprKind::Ident(h) => {
                let base: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                let mut selects = h.path.iter().flat_map(|s| &s.selects);
                let index = h.path.last()?.selects.first().and_then(literal_index);
                let first = selects.next();
                Some(Self {
                    base: base.join("."),
                    index,
                    part: selects.next().is_some() || first.is_some() && index.is_none(),
                })
            }
            ExprKind::Index { expr, index } => {
                let mut v = Self::of(expr)?;
                v.part = true;
                if let ExprKind::Ident(h) = &expr.kind
                    && h.path.iter().all(|s| s.selects.is_empty())
                {
                    v.index = literal_index(index);
                    v.part = v.index.is_none();
                }
                Some(v)
            }
            ExprKind::RangeSelect(sel) => Some(Self {
                part: true,
                ..Self::of(&sel.expr)?
            }),
            ExprKind::MemberAccess(access) => Some(Self {
                part: true,
                ..Self::of(&access.expr)?
            }),
            _ => None,
        }
    }

    /// Does a write of `self` leave nothing of `other` as it was?
    fn covers(&self, other: &Self) -> bool {
        !self.part
            && match self.index {
                None => within(&other.base, &self.base),
                Some(_) => self.base == other.base && self.index == other.index,
            }
    }

    fn overlaps(&self, other: &Self) -> bool {
        (within(&self.base, &other.base) || within(&other.base, &self.base))
            && match (self.index, other.index) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }
}

/// Is `a` the name `b`, or a member of it?
fn within(a: &str, b: &str) -> bool {
    a.strip_prefix(b)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The writes of two branches that happen whichever one runs.
fn common_writes(a: &[Var], b: &[Var]) -> Vec<Var> {
    let covered = |v: &&Var, by: &[Var]| by.iter().any(|w| w.covers(v));
    let of_a = a.iter().filter(|v| covered(v, b));
    let of_b = b.iter().filter(|v| covered(v, a));
    of_a.chain(of_b).cloned().collect()
}

fn literal_index(e: &Expression) -> Option<i64> {
    match &e.kind {
        ExprKind::Number(n) if matches!(**n, NumberLiteral::Integer { .. }) => {
            super::elaborate::const_eval_i64_with_params(e, None)
        }
        ExprKind::Paren(e) => literal_index(e),
        _ => None,
    }
}

/// Variables `e` reads. `None` for anything but plain operators and selects:
/// a call may have effects, which a second run would repeat.
fn expr_reads(e: &Expression, out: &mut Vec<Var>) -> Option<()> {
    match &e.kind {
        ExprKind::Number(_) | ExprKind::StringLiteral(_) => {}
        ExprKind::Paren(e) => expr_reads(e, out)?,
        ExprKind::Ident(h) => {
            for s in h.path.iter().flat_map(|s| &s.selects) {
                expr_reads(s, out)?;
            }
            out.push(Var::of(e)?);
        }
        ExprKind::Index { expr, index } => {
            expr_reads(index, out)?;
            select_base_reads(expr, out)?;
            out.push(Var::of(e)?);
        }
        ExprKind::RangeSelect(sel) => {
            expr_reads(&sel.left, out)?;
            expr_reads(&sel.right, out)?;
            select_base_reads(&sel.expr, out)?;
            out.push(Var::of(e)?);
        }
        ExprKind::MemberAccess(access) => {
            select_base_reads(&access.expr, out)?;
            out.push(Var::of(e)?);
        }
        ExprKind::Unary { op, operand } => {
            if matches!(
                op,
                UnaryOp::PreIncr | UnaryOp::PreDecr | UnaryOp::PostIncr | UnaryOp::PostDecr
            ) {
                return None;
            }
            expr_reads(operand, out)?;
        }
        ExprKind::Binary { left, right, .. } => {
            expr_reads(left, out)?;
            expr_reads(right, out)?;
        }
        ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_reads(condition, out)?;
            expr_reads(then_expr, out)?;
            expr_reads(else_expr, out)?;
        }
        ExprKind::Concatenation(parts) => {
            for p in parts {
                expr_reads(p, out)?;
            }
        }
        ExprKind::Replication(rep) => {
            expr_reads(&rep.count, out)?;
            for p in &rep.exprs {
                expr_reads(p, out)?;
            }
        }
        ExprKind::SystemCall(call) if call.name == "$signed" || call.name == "$unsigned" => {
            for a in &call.args {
                expr_reads(a, out)?;
            }
        }
        _ => return None,
    }
    Some(())
}

/// The index expressions below a select's base; the base itself is no read of
/// its own (`m[1][j]` reads `m[1]`, not all of `m`).
fn select_base_reads(e: &Expression, out: &mut Vec<Var>) -> Option<()> {
    match &e.kind {
        ExprKind::Paren(e) => select_base_reads(e, out),
        ExprKind::MemberAccess(access) => select_base_reads(&access.expr, out),
        ExprKind::Ident(h) => {
            for s in h.path.iter().flat_map(|s| &s.selects) {
                expr_reads(s, out)?;
            }
            Some(())
        }
        ExprKind::Index { expr, index } => {
            expr_reads(index, out)?;
            select_base_reads(expr, out)
        }
        ExprKind::RangeSelect(sel) => {
            expr_reads(&sel.left, out)?;
            expr_reads(&sel.right, out)?;
            select_base_reads(&sel.expr, out)
        }
        _ => expr_reads(e, out),
    }
}

#[derive(Default)]
struct BodyScan {
    /// Reads of a variable that may still hold a value of the run before.
    exposed: Vec<Var>,
    writes: Vec<Var>,
    /// Each write to a variable in `exposed`: its right-hand reads, and what
    /// decides whether and where it happens (conditions, selectors, indices).
    overwrites: Vec<(Vec<Var>, Vec<Var>)>,
    /// Reads of the conditions around the current statement.
    steer: Vec<Var>,
}

impl BodyScan {
    fn reads(&mut self, e: &Expression, written: &[Var]) -> Option<Vec<Var>> {
        let mut reads = Vec::new();
        expr_reads(e, &mut reads)?;
        for r in &reads {
            if !written.iter().any(|w| w.covers(r)) {
                self.exposed.push(r.clone());
            }
        }
        Some(reads)
    }

    /// Scan `st`, with `written` the variables that every path to it writes.
    /// `None` for a statement whose second run could show.
    fn stmt(&mut self, st: &Statement, written: &mut Vec<Var>) -> Option<()> {
        match &st.kind {
            StatementKind::Null | StatementKind::Import(_) => {}
            StatementKind::SeqBlock { stmts, .. } => {
                for s in stmts.iter() {
                    self.stmt(s, written)?;
                }
            }
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                let outer = self.steer.len();
                let reads = self.reads(condition, written)?;
                self.steer.extend(reads);
                let before = written.len();
                let mut other = written.clone();
                self.stmt(then_stmt, written)?;
                if let Some(e) = else_stmt {
                    self.stmt(e, &mut other)?;
                }
                let both = common_writes(&written[before..], &other[before..]);
                written.truncate(before);
                written.extend(both);
                self.steer.truncate(outer);
            }
            StatementKind::Case { expr, items, .. } => {
                let outer = self.steer.len();
                let reads = self.reads(expr, written)?;
                self.steer.extend(reads);
                let before = written.clone();
                let mut all: Option<Vec<Var>> = None;
                for it in items {
                    if it.pattern.is_some() || it.guard.is_some() {
                        return None;
                    }
                    for p in &it.patterns {
                        let reads = self.reads(p, &before)?;
                        self.steer.extend(reads);
                    }
                    let mut own = before.clone();
                    self.stmt(&it.stmt, &mut own)?;
                    let own = own.split_off(before.len());
                    all = Some(all.map_or_else(|| own.clone(), |a| common_writes(&a, &own)));
                }
                // Without a `default`, a value may match no item.
                if items.iter().any(|it| it.is_default) {
                    written.extend(all.unwrap_or_default());
                }
                self.steer.truncate(outer);
            }
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                let reads = self.reads(rvalue, written)?;
                let mut targets = vec![lvalue];
                while let Some(t) = targets.pop() {
                    if let ExprKind::Concatenation(parts) = &t.kind {
                        targets.extend(parts);
                        continue;
                    }
                    let mut index_reads = Vec::new();
                    select_base_reads(t, &mut index_reads)?;
                    for r in &index_reads {
                        if !written.iter().any(|w| w.covers(r)) {
                            self.exposed.push(r.clone());
                        }
                    }
                    let target = Var::of(t)?;
                    if self.exposed.iter().any(|r| r.overlaps(&target)) {
                        index_reads.extend_from_slice(&self.steer);
                        self.overwrites.push((reads.clone(), index_reads));
                    }
                    self.writes.push(target.clone());
                    written.push(target);
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// The names the overwritten variables of `body` take their new values from.
/// Empty when the body overwrites nothing it has read, when a new value
/// depends on the block's own writes (`t = q + 1; q = t;` would count twice,
/// `case (st) 0: st = a; 1: st = b;` would take two steps), or when a second
/// run could show in any other way.
pub(super) fn self_latch_sources(body: &Statement) -> Vec<String> {
    let mut scan = BodyScan::default();
    if scan.stmt(body, &mut Vec::new()).is_none() || scan.overwrites.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for (reads, steer) in &scan.overwrites {
        if (reads.iter().chain(steer)).any(|r| scan.writes.iter().any(|w| w.overlaps(r))) {
            return Vec::new();
        }
        for r in reads {
            if !out.contains(&r.base) {
                out.push(r.base.clone());
            }
        }
    }
    out
}

/// Does the entry only connect nets (a copy or a constant select)?
fn is_wiring(item: &CombItem) -> bool {
    match item {
        CombItem::DirectCopy { .. }
        | CombItem::FastDirectCopy { .. }
        | CombItem::FastDirectFanout { .. }
        | CombItem::BulkArrayCopy { .. } => true,
        CombItem::CompiledContAssign { compiled } => compiled.instructions.iter().all(|i| {
            matches!(
                i,
                Insn::LoadConst(..)
                    | Insn::LoadSignal(..)
                    | Insn::LoadSignalSigned(..)
                    | Insn::ClearSigned(..)
                    | Insn::Resize(..)
                    | Insn::MoveResize(..)
                    | Insn::BitSelectConst(..)
                    | Insn::RangeSelectConst(..)
                    | Insn::BlockingAssign(..)
                    | Insn::BlockingAssignRange(..)
            )
        }),
        _ => false,
    }
}

/// A comb entry that feeds a self-latching block, as it was before fusion.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct ConeEntry {
    reads: Vec<u32>,
    writes: Vec<u32>,
    wiring: bool,
    /// Also reads an array that `reads` leaves out.
    array: bool,
}

/// Give the first self-latching entry the logic behind the inputs of all of
/// them. Runs before the fusion passes, while each entry is one construct.
pub(super) fn set_self_latch_cone(entries: &mut [CombEntry]) {
    let Some(first) = entries.iter().position(|e| e.cold.self_latch.is_some()) else {
        return;
    };
    let mut writers: HashMap<u32, Vec<usize>> = HashMap::default();
    for (i, e) in entries.iter().enumerate() {
        // A delayed assignment changes its net in a settle of its own.
        let delayed = match &e.item {
            CombItem::ContAssign {
                delay, delay_exprs, ..
            } => *delay != 0 || delay_exprs.is_some(),
            CombItem::NetDelay { .. } => true,
            _ => false,
        };
        if !delayed {
            for &id in &e.cold.write_signal_ids {
                writers.entry(id).or_default().push(i);
            }
        }
    }
    let mut todo: Vec<u32> = (entries.iter())
        .filter_map(|e| e.cold.self_latch.as_ref())
        .flat_map(|l| l.inputs.iter().map(|i| i.id))
        .collect();
    let mut cone = Vec::new();
    let mut listed: HashSet<usize> = HashSet::default();
    while let Some(id) = todo.pop() {
        for i in writers.remove(&id).unwrap_or_default() {
            if !listed.insert(i) {
                continue;
            }
            let cold = &entries[i].cold;
            cone.push(ConeEntry {
                reads: cold.read_signal_ids.clone(),
                writes: cold.write_signal_ids.clone(),
                wiring: is_wiring(&entries[i].item),
                array: !cold.read_packed_segs.is_empty() || !cold.read_sig_ranges.is_empty(),
            });
            todo.extend(&cold.read_signal_ids);
        }
    }
    if let Some(l) = &mut entries[first].cold.self_latch {
        l.cone = cone;
    }
}

/// The signals the logic behind self-latching blocks writes. Chain fusion
/// hides the changes of the ones it absorbs.
pub(super) fn self_latch_cone_signals(entries: &[CombEntry]) -> HashSet<u32> {
    (entries.iter())
        .filter_map(|e| e.cold.self_latch.as_ref())
        .flat_map(|l| l.cone.iter().flat_map(|c| &c.writes))
        .copied()
        .collect()
}

/// What a self-latching entry carries; `None` when it has no second run.
pub(super) fn self_latch_of(reads: &[usize], sources: &[usize]) -> Option<Box<SelfLatch>> {
    if sources.is_empty() || reads.len() > MAX_INPUTS || reads.iter().any(|&id| is_packed_id(id)) {
        return None;
    }
    let inputs = (reads.iter())
        .map(|&id| SelfLatchInput {
            id: signal_id_u32(id),
            source: sources.contains(&id),
        })
        .collect();
    Some(Box::new(SelfLatch {
        inputs,
        cone: Vec::new(),
    }))
}

/// Run-time state for the self-latching entries. Empty in a design without one.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct SelfLatchState {
    /// Per comb entry, the input values at its last run.
    last: Vec<Vec<Value>>,
    cone: Vec<ConeEntry>,
    /// `cone` entries by the signal they write.
    writers: HashMap<u32, Vec<u32>>,
    /// The settle in progress, or the next one. A settle that defers
    /// processes counts as part of the full one after it.
    settle: u64,
    /// Per signal, the settle of its last change.
    changed: Vec<u64>,
    /// Per signal, the settle its level was worked out in, and the level.
    levels: HashMap<u32, (u64, u32)>,
}

impl SelfLatchState {
    pub(super) fn is_empty(&self) -> bool {
        self.last.is_empty()
    }

    #[inline]
    pub(super) fn note_change(&mut self, id: usize) {
        if let Some(c) = self.changed.get_mut(id) {
            *c = self.settle;
        }
    }

    pub(super) fn end_settle(&mut self) {
        self.settle += 1;
    }

    fn changed_now(&self, id: u32) -> bool {
        self.changed.get(id as usize) == Some(&self.settle)
    }

    /// Logic levels the change of `id` came through in this settle: the
    /// longest path of changed signals behind it. A signal that nothing
    /// changed drives (a register, a process output) is at level 0.
    fn levels(&mut self, id: u32) -> u32 {
        let known = |s: &Self, id: u32| match s.levels.get(&id) {
            Some(&(settle, n)) if settle == s.settle => Some(n),
            _ => None,
        };
        // Explicit stack: a carry chain is thousands of gates deep. The flag
        // says the signals behind the entry have been visited.
        let mut stack = vec![(id, false)];
        while let Some((id, visited)) = stack.pop() {
            if !visited && known(self, id).is_some() {
                continue;
            }
            let writers = self.writers.get(&id).map_or(&[][..], |w| w);
            if !visited {
                // A signal on a loop counts as level 0 for the others on it.
                self.levels.insert(id, (self.settle, 0));
                stack.push((id, true));
                for &w in writers {
                    for &r in &self.cone[w as usize].reads {
                        if self.changed_now(r) && known(self, r).is_none() {
                            stack.push((r, false));
                        }
                    }
                }
                continue;
            }
            let mut n = 0;
            for &w in writers {
                let e = &self.cone[w as usize];
                let reads = e.reads.iter().filter(|&&r| self.changed_now(r));
                let behind = reads.filter_map(|&r| known(self, r)).max();
                if let Some(behind) = behind.or(e.array.then_some(0)) {
                    n = n.max(behind + u32::from(!e.wiring));
                }
            }
            self.levels.insert(id, (self.settle, n));
        }
        known(self, id).unwrap_or(0)
    }
}

impl Simulator {
    pub(super) fn build_self_latch(&mut self) {
        self.self_latch = SelfLatchState::default();
        if self
            .comb_entries
            .iter()
            .all(|e| e.cold.self_latch.is_none())
        {
            return;
        }
        let values = |e: &CombEntry| {
            (e.cold.self_latch.iter())
                .flat_map(|l| &l.inputs)
                .map(|i| self.signal_table[i.id as usize].clone())
                .collect()
        };
        let mut s = SelfLatchState {
            last: self.comb_entries.iter().map(values).collect(),
            settle: 1,
            changed: vec![0; self.signal_table.len()],
            ..Default::default()
        };
        for l in self
            .comb_entries
            .iter()
            .filter_map(|e| e.cold.self_latch.as_ref())
        {
            for e in &l.cone {
                let i = signal_id_u32(s.cone.len());
                for &w in &e.writes {
                    s.writers.entry(w).or_default().push(i);
                }
                s.cone.push(e.clone());
            }
        }
        self.self_latch = s;
    }

    /// The entry is about to run: must it run again afterwards? Keeps the
    /// input values for the next call.
    pub(super) fn self_latch_runs_twice(&mut self, eidx: usize, inputs: &[SelfLatchInput]) -> bool {
        let Some(last) = self.self_latch.last.get_mut(eidx) else {
            return false;
        };
        let mut moved: Vec<SelfLatchInput> = Vec::new();
        for (i, old) in inputs.iter().zip(last) {
            let now = &self.signal_table[i.id as usize];
            if old != now {
                old.clone_from(now);
                moved.push(*i);
            }
        }
        if moved.len() < 2 || !moved.iter().any(|i| i.source) {
            return false;
        }
        let mut source = None;
        let mut deepest = 0;
        for i in moved {
            let n = self.self_latch.levels(i.id);
            deepest = deepest.max(n);
            if i.source {
                source = Some(source.map_or(n, |s: u32| s.min(n)));
            }
        }
        // The source wakes the block while the first level behind a register
        // is already waiting to run, so that level is settled when the block
        // gets its turn. Anything deeper comes later and wakes it again.
        source.is_some_and(|n| n + 1 < deepest)
    }
}
