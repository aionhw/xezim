//! Code coverage: statement, branch, toggle, condition, expression and FSM
//! counts, collected when the run asks for them (`--code-coverage`, `+cover`)
//! and written to the results file beside the functional coverage. The FSM
//! extraction and its runtime live in `fsm_cov`.
//!
//! Statements and branches are instrumented at compile time, on the
//! elaborated design, before any block is lowered: a counted statement gets a
//! `$__xz_cov(<n>)` call in front of it, a branch arm one at its start, and a
//! `?:` condition is wrapped in `$__xz_covc(<n>, cond)`. The bytecode
//! compiler turns those into `Insn::CovHit`; the interpreter counts them
//! itself. Every execution path therefore counts the same way, and a run
//! without code coverage compiles exactly the design it did before.
//! Continuous assignments count in their comb entry (`ca_counter`). Toggles
//! compare each tracked signal with its value at the end of the previous
//! time slot, off the dirty set the waveform writers share; a slot sampled
//! more than once (once per tick and at its end) counts only its net change.
use super::fsm_cov::FsmSite;
use super::*;
use crate::ast::Span;
use crate::compiler::elaborate::InitialBlock;

pub const KIND_STATEMENT: u8 = 1;
pub const KIND_BRANCH: u8 = 2;
pub const KIND_TOGGLE: u8 = 4;
pub const KIND_CONDITION: u8 = 8;
pub const KIND_EXPRESSION: u8 = 16;
pub const KIND_FSM_STATE: u8 = 32;
pub const KIND_FSM_TRANSITION: u8 = 64;
/// Result names of the kinds, bit `i` of a kind mask naming entry `i`.
const KIND_NAMES: [&str; 7] = [
    "statement",
    "branch",
    "toggle",
    "condition",
    "expression",
    "fsm_state",
    "fsm_transition",
];
type Tallies = [Tally; KIND_NAMES.len()];

/// `$coverage_get`/`$coverage_get_max`/`$coverage_control` coverage types
/// (IEEE 1800 §38.36.2/.3/.6). Branch, condition, expression and FSM
/// transition have no `SV_COV_*` constant and are not mapped here.
pub const SV_COV_ASSERTION: i64 = 20;
pub const SV_COV_FSM_STATE: i64 = 21;
pub const SV_COV_STATEMENT: i64 = 22;
pub const SV_COV_TOGGLE: i64 = 23;
/// `$coverage_control` commands (§38.36.6).
pub const SV_COV_START: i64 = 0;
pub const SV_COV_STOP: i64 = 1;
pub const SV_COV_RESET: i64 = 2;
pub const SV_COV_CHECK: i64 = 3;
/// `$coverage_control` status return codes (§38.36.6).
pub const SV_COV_ERROR: i64 = -1;
pub const SV_COV_NOCOV: i64 = 0;
pub const SV_COV_OK: i64 = 1;
pub const SV_COV_PARTIAL: i64 = 2;

/// `$__xz_cov(<n>)`: counts counter `n` (a statement or a branch arm).
pub(crate) const HIT_TASK: &str = "$__xz_cov";
/// `$__xz_covc(<n>, cond)`: yields `cond`, counting counter `n` when it is
/// true and `n + 1` when it is false (a `?:` condition).
pub(crate) const COND_FN: &str = "$__xz_covc";
/// `$__xz_fsm(<fsm>, <value>)`: counts the state `value` denotes and the arc
/// from the state variable's current value to it (see `fsm_cov`).
pub(crate) const FSM_TASK: &str = "$__xz_fsm";

/// Library packages left out unless `--code-coverage-scope` names them.
const LIBRARY_PACKAGES: [&str; 2] = ["std", "uvm_pkg"];

/// What the command line asked for. `scopes` limits every kind to the
/// instances at or below the listed paths and to the listed packages (empty:
/// the whole design).
#[derive(Clone, Debug, Default)]
pub struct CodeCoverage {
    pub kinds: u8,
    pub scopes: Vec<String>,
}

static CONFIG: Mutex<Option<CodeCoverage>> = Mutex::new(None);
static DB_PATH: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

/// Set the coverage work area's output file before starting simulation.
pub fn set_coverage_db_path(path: std::path::PathBuf) {
    if let Ok(mut current) = DB_PATH.lock() {
        *current = Some(path);
    }
}

pub(super) fn coverage_db_path() -> std::path::PathBuf {
    std::env::var_os("XEZIM_COV_DB")
        .map(std::path::PathBuf::from)
        .or_else(|| DB_PATH.lock().ok()?.clone())
        .unwrap_or_else(|| "xezim_cov.json".into())
}

/// Select code coverage for the simulators built after this call; `None` or
/// no kinds turns it off.
pub fn set_code_coverage(cfg: Option<CodeCoverage>) {
    if let Ok(mut c) = CONFIG.lock() {
        *c = cfg.filter(|c| c.kinds != 0);
    }
}

pub(crate) fn code_coverage() -> Option<CodeCoverage> {
    CONFIG.lock().ok().and_then(|c| c.clone())
}

/// The kinds a `--code-coverage` list names: `stmt` (or `statement`, `s`),
/// `branch` (`b`), `toggle` (`t`), `condition` (`c`), `expression` (`e`) or
/// `fsm` (`f`; `fsm_state` and `fsm_transition` narrow it), separated by
/// commas.
pub fn parse_kinds(spec: &str) -> Result<u8, String> {
    let mut kinds = 0u8;
    for k in spec.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        kinds |= match k {
            "stmt" | "statement" | "s" => KIND_STATEMENT,
            "branch" | "b" => KIND_BRANCH,
            "toggle" | "t" => KIND_TOGGLE,
            "condition" | "cond" | "c" => KIND_CONDITION,
            "expression" | "expr" | "e" => KIND_EXPRESSION,
            "fsm" | "f" => KIND_FSM_STATE | KIND_FSM_TRANSITION,
            "fsm_state" | "fs" => KIND_FSM_STATE,
            "fsm_transition" | "ft" => KIND_FSM_TRANSITION,
            "all" => {
                KIND_STATEMENT
                    | KIND_BRANCH
                    | KIND_TOGGLE
                    | KIND_CONDITION
                    | KIND_EXPRESSION
                    | KIND_FSM_STATE
                    | KIND_FSM_TRANSITION
            }
            _ => {
                return Err(format!(
                    "unknown code coverage kind '{}' (want stmt, branch, toggle, condition, expression, fsm, fsm_state, fsm_transition or all)",
                    k
                ));
            }
        };
    }
    if kinds == 0 {
        return Err("--code-coverage needs at least one kind".to_string());
    }
    Ok(kinds)
}

/// Whether FSM state or transition coverage is collected.
fn kinds_fsm(kinds: u8) -> bool {
    kinds & (KIND_FSM_STATE | KIND_FSM_TRANSITION) != 0
}

/// The counter a coverage marker's first argument carries.
pub(crate) fn marker_id(e: &Expression) -> Option<u32> {
    match &e.kind {
        ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {  value, ..  } = &**bx_number else { unreachable!() }; value.parse().ok() },
        _ => None,
    }
}

fn number(n: u32, span: Span) -> Expression {
    Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: None,
            signed: false,
            base: NumberBase::Decimal,
            value: n.to_string(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })),
        span,
    )
}

fn hit(counter: u32, span: Span) -> Statement {
    Statement::new(
        StatementKind::Expr(Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: HIT_TASK.to_string(),
                args: vec![number(counter, span)],
            })),
            span,
        )),
        span,
    )
}

/// The single-segment identifier an lvalue names, if it names one.
fn simple_state_name(e: &Expression) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(h) if h.path.len() == 1 => Some(h.path[0].name.name.as_str()),
        _ => None,
    }
}

/// The marker observes the RHS separately. Only duplicate reads and pure
/// operators, never calls, increment expressions or assignment expressions.
fn fsm_observable(e: &Expression, module: &ElaboratedModule) -> bool {
    let observable = |expr: &Expression| fsm_observable(expr, module);
    use crate::ast::expr::UnaryOp;
    match &e.kind {
        ExprKind::Number(_) => true,
        // §13.4. A zero-argument function can omit the parentheses.
        ExprKind::Ident(h) => {
            !Simulator::names_user_function(e, module)
                && !h.path.last().is_some_and(|p| module.dpi_imports.contains_key(&p.name.name))
                && h.path.iter().all(|p| p.selects.iter().all(observable))
        }
        ExprKind::Paren(inner) => observable(inner),
        ExprKind::Unary { op, operand } => {
            !matches!(op, UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr)
                && observable(operand)
        }
        ExprKind::Binary { left, right, .. } => observable(left) && observable(right),
        ExprKind::Conditional { condition, then_expr, else_expr } => {
            observable(condition) && observable(then_expr) && observable(else_expr)
        }
        ExprKind::Index { expr, index } => observable(expr) && observable(index),
        ExprKind::Concatenation(parts) => parts.iter().all(observable),
        _ => false,
    }
}

/// `$__xz_fsm(<fsm>, <value>)`: the FSM transition hook (`fsm_cov`).
fn fsm_hit(fsm: u32, value: &Expression, span: Span) -> Statement {
    Statement::new(
        StatementKind::Expr(Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: FSM_TASK.to_string(),
                args: vec![number(fsm, span), value.clone()],
            })),
            span,
        )),
        span,
    )
}

/// One statement list as a single statement.
fn block(mut v: Vec<Statement>, span: Span) -> Statement {
    if v.len() == 1 {
        v.pop().unwrap()
    } else {
        Statement::new(
            StatementKind::SeqBlock {
                name: None,
                stmts: v.into(),
            },
            span,
        )
    }
}

/// A reported scope: a module instance, or the package (or `$unit`, or the
/// declaring module) that holds classes and subroutines outside instances.
#[derive(serde::Serialize)]
struct Scope {
    /// Printed name: the hierarchical instance path, or the package name.
    name: String,
    unit: String,
    kind: &'static str,
    src: Option<u32>,
    /// Source declaration of this instance/module/package, for UCIS export.
    decl: Option<(String, u32)>,
}

#[derive(serde::Serialize)]
struct StmtSite {
    scope: u32,
    span: Span,
    kind: &'static str,
    counter: u32,
}

#[derive(serde::Serialize)]
struct Arm {
    span: Span,
    label: &'static str,
    /// `None` for the implicit `else` / `default`: the branch's entry count
    /// minus the other arms.
    counter: Option<u32>,
}

#[derive(serde::Serialize)]
struct BranchSite {
    scope: u32,
    span: Span,
    kind: &'static str,
    entry: Option<u32>,
    arms: Vec<Arm>,
}

/// One atomic boolean condition in an `if` / `else if`, `while`, `do while`,
/// `for` or `?:` guard: a paired `true` / `false` counter counted through the
/// existing `$__xz_covc` runtime path.
#[derive(serde::Serialize)]
struct ConditionSite {
    scope: u32,
    span: Span,
    kind: &'static str,
    true_counter: u32,
    false_counter: u32,
    false_includes_true: bool,
}

/// One boolean subexpression used outside a control-flow guard: a paired
/// `true` / `false` counter on the same `$__xz_covc` runtime path.
#[derive(serde::Serialize)]
struct ExpressionSite {
    scope: u32,
    span: Span,
    kind: &'static str,
    true_counter: u32,
    false_counter: u32,
}

/// One 64-bit word of a tracked signal, as toggle coverage last saw it.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Word {
    /// Value at the last sample.
    v: u64,
    x: u64,
    /// Time of the last change, `u64::MAX` before the first.
    at: u64,
    /// Value at the end of the slot before that change: the slot's toggles
    /// count from it.
    bv: u64,
    bx: u64,
}

/// Per-bit rise/fall counts and time-at-1 / time-at-X/Z of the tracked signals.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Toggle {
    /// Signal id -> tracked index, `u32::MAX` when not tracked.
    slot: Vec<u32>,
    ids: Vec<u32>,
    width: Vec<u32>,
    /// First word of each tracked signal in `words`.
    word0: Vec<u32>,
    /// First bit of each tracked signal in `rise` / `fall` / `t1` / `tx`.
    bit0: Vec<u32>,
    words: Vec<Word>,
    rise: Vec<u32>,
    fall: Vec<u32>,
    /// Accumulated simulated time each bit spent at logic `1` before the
    /// current word's `at` timestamp (#1795).
    t1: Vec<u64>,
    /// Accumulated simulated time each bit spent at `x` or `z` before the
    /// current word's `at` timestamp (#1795).
    tx: Vec<u64>,
    /// (scope, name within the scope, tracked index); aliases of one signal
    /// share the tracked index.
    names: Vec<(u32, String, u32)>,
}

impl Toggle {
    /// Credit elapsed duration `dt` to `t1` (for bits at `1`) and `tx` (for
    /// bits at `x`/`z`) across one 64-bit word starting at `base`.
    #[inline]
    fn add_time(t1: &mut [u64], tx: &mut [u64], base: usize, v: u64, x: u64, dt: u64) {
        if dt == 0 {
            return;
        }
        let mut ones = v & !x;
        while ones != 0 {
            let b = ones.trailing_zeros() as usize;
            t1[base + b] = t1[base + b].saturating_add(dt);
            ones &= ones - 1;
        }
        let mut unk = x;
        while unk != 0 {
            let b = unk.trailing_zeros() as usize;
            tx[base + b] = tx[base + b].saturating_add(dt);
            unk &= unk - 1;
        }
    }

    /// Sample word `word` of tracked signal `k` at time `now`. A slot can be
    /// sampled more than once (every tick flushes, and so does the end of
    /// the slot); the counts hold the change from the end of the previous
    /// slot to the latest sample, so a value changed and changed back within
    /// one slot does not toggle.
    fn sample(&mut self, k: usize, v: u64, x: u64, word: usize, now: u64) {
        let w = self.word0[k] as usize + word;
        let s = &mut self.words[w];
        let (pv, px) = (s.v, s.x);
        if v == pv && x == px {
            return;
        }
        s.v = v;
        s.x = x;
        let base = self.bit0[k] as usize + word * 64;
        if s.at == now {
            self.resample(w, base, pv, px);
            return;
        }
        // The slot's first change: the previous sample held over
        // `[prev_time, now)`, so credit its time at 1 and at X/Z (#1795).
        let prev_time = if s.at == u64::MAX { 0 } else { s.at };
        let dt = now.saturating_sub(prev_time);
        s.at = now;
        s.bv = pv;
        s.bx = px;
        Self::add_time(&mut self.t1, &mut self.tx, base, pv, px, dt);
        let known = !(x | px);
        let mut rise = v & !pv & known;
        let mut fall = pv & !v & known;
        while rise != 0 {
            let b = rise.trailing_zeros() as usize;
            self.rise[base + b] = self.rise[base + b].saturating_add(1);
            rise &= rise - 1;
        }
        while fall != 0 {
            let b = fall.trailing_zeros() as usize;
            self.fall[base + b] = self.fall[base + b].saturating_add(1);
            fall &= fall - 1;
        }
    }

    /// Word `w` changed again in the slot it last changed in: move its
    /// counts from the transition counted so far (baseline to `pv`/`px`)
    /// to the one from the baseline to its new value.
    #[cold]
    fn resample(&mut self, w: usize, base: usize, pv: u64, px: u64) {
        let s = self.words[w];
        let (v, x, bv, bx) = (s.v, s.x, s.bv, s.bx);
        let was = !(bx | px);
        let known = !(bx | x);
        Self::recount(&mut self.rise, base, pv & !bv & was, v & !bv & known);
        Self::recount(&mut self.fall, base, bv & !pv & was, bv & !v & known);
    }

    /// Move the counts of bits `bit..bit + 64` from the transitions in `old`
    /// to those in `new`.
    fn recount(n: &mut [u32], bit: usize, old: u64, new: u64) {
        let mut add = new & !old;
        while add != 0 {
            let b = bit + add.trailing_zeros() as usize;
            n[b] = n[b].saturating_add(1);
            add &= add - 1;
        }
        let mut sub = old & !new;
        while sub != 0 {
            let b = bit + sub.trailing_zeros() as usize;
            n[b] = n[b].saturating_sub(1);
            sub &= sub - 1;
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct CodeCov {
    pub(super) kinds: u8,
    limit: Vec<String>,
    scopes: Vec<Scope>,
    scope_index: HashMap<String, u32>,
    stmts: Vec<StmtSite>,
    branches: Vec<BranchSite>,
    conditions: Vec<ConditionSite>,
    expressions: Vec<ExpressionSite>,
    /// Extracted state machines (`fsm_cov`), and the state variable each one
    /// was found on, so an assignment can find its hook by (scope, name).
    #[serde(skip)]
    pub(super) fsms: Vec<FsmSite>,
    #[serde(skip)]
    pub(super) fsm_index: HashMap<(u32, String), u32>,
    counters: u32,
    /// Continuous assignment (origin span start, end, scope) -> its counter.
    ca_counter: HashMap<(usize, usize, String), u32>,
    /// Instance paths below the top.
    inst_paths: HashSet<String>,
    pub(crate) toggle: Option<Toggle>,
}

/// Rewrites one scope's statements; see the module docs.
struct Instr<'a> {
    cov: &'a mut CodeCov,
    kinds: u8,
    scope: u32,
    /// Whether assignments to an extracted state machine's variable get the
    /// `$__xz_fsm` hook: only a clocked block that writes it is a transition.
    fsm: Option<&'a ElaboratedModule>,
}

impl CodeCov {
    /// The next free counter id; every site owns one.
    pub(super) fn next_counter(&mut self) -> u32 {
        let c = self.counters;
        self.counters += 1;
        c
    }
}

impl Instr<'_> {
    fn counter(&mut self) -> u32 {
        self.cov.next_counter()
    }

    /// Count the transition an assignment to an extracted state machine's
    /// variable makes, before the assignment lands: the hook reads the
    /// variable's current value as the arc's source.
    fn fsm_hook(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        span: Span,
        out: &mut Vec<Statement>,
    ) {
        let Some(module) = self.fsm else { return };
        if !kinds_fsm(self.cov.kinds) {
            return;
        }
        let Some(name) = simple_state_name(lvalue) else {
            return;
        };
        let Some(&fsm) = self.cov.fsm_index.get(&(self.scope, name.to_string())) else {
            return;
        };
        if fsm_observable(rvalue, module) {
            out.push(fsm_hit(fsm, rvalue, span));
        }
    }

    fn count(&mut self, span: Span, kind: &'static str, out: &mut Vec<Statement>) {
        if self.kinds & KIND_STATEMENT == 0 {
            return;
        }
        let counter = self.counter();
        self.cov.stmts.push(StmtSite {
            scope: self.scope,
            span,
            kind,
            counter,
        });
        out.push(hit(counter, span));
    }

    /// A statement in a single-statement position.
    fn wrap(&mut self, s: Statement) -> Statement {
        let span = s.span;
        let mut v = Vec::new();
        self.stmt(s, &mut v);
        block(v, span)
    }

    /// A branch arm: its counter, then the arm's own statements.
    fn arm(&mut self, s: Statement, counter: u32) -> Statement {
        let span = s.span;
        let mut v = vec![hit(counter, span)];
        self.stmt(s, &mut v);
        block(v, span)
    }

    fn stmts(&mut self, items: Vec<Statement>) -> Vec<Statement> {
        let mut v = Vec::with_capacity(items.len() * 2);
        for s in items {
            self.stmt(s, &mut v);
        }
        v
    }

    /// An `always` body: the construct itself counts each time the body
    /// starts (after its leading event or delay control, if any), and the
    /// body's statements count as usual.
    fn always(&mut self, s: Statement, kind: &'static str) -> Statement {
        let span = s.span;
        let mut v = Vec::new();
        match s.kind {
            StatementKind::TimingControl {
                control,
                stmt: inner,
            } => {
                self.count(span, kind, &mut v);
                self.stmt(*inner, &mut v);
                Statement::new(
                    StatementKind::TimingControl {
                        control,
                        stmt: Box::new(block(v, span)),
                    },
                    span,
                )
            }
            other => {
                self.count(span, kind, &mut v);
                self.stmt(Statement::new(other, span), &mut v);
                block(v, span)
            }
        }
    }

    fn stmt(&mut self, s: Statement, out: &mut Vec<Statement>) {
        let span = s.span;
        let rebuilt = |kind| Statement::new(kind, span);
        match s.kind {
            StatementKind::SeqBlock { name, stmts } => {
                let stmts = self.stmts(stmts.to_vec());
                out.push(rebuilt(StatementKind::SeqBlock { name, stmts: stmts.into() }));
            }
            // Each fork branch stays one process.
            StatementKind::ParBlock {
                name,
                join_type,
                stmts,
            } => {
                let stmts = stmts.into_iter().map(|c| self.wrap(c)).collect();
                out.push(rebuilt(StatementKind::ParBlock {
                    name,
                    join_type,
                    stmts,
                }));
            }
            StatementKind::If {
                unique_priority,
                condition,
                then_stmt,
                else_stmt,
            } => self.if_stmt(unique_priority, condition, then_stmt, else_stmt, span, out),
            StatementKind::Case {
                unique_priority,
                kind,
                expr,
                items,
            } => self.case_stmt(unique_priority, kind, expr, items, span, out),
            StatementKind::RandCase { items } => {
                let items = if self.kinds & KIND_BRANCH != 0 {
                    let mut arms = Vec::new();
                    let items = items
                        .into_iter()
                        .map(|(w, st)| {
                            let c = self.counter();
                            arms.push(Arm {
                                span: st.span,
                                label: "item",
                                counter: Some(c),
                            });
                            (w, self.arm(st, c))
                        })
                        .collect();
                    self.cov.branches.push(BranchSite {
                        scope: self.scope,
                        span,
                        kind: "randcase",
                        entry: None,
                        arms,
                    });
                    items
                } else {
                    items
                        .into_iter()
                        .map(|(w, st)| (w, self.wrap(st)))
                        .collect()
                };
                out.push(rebuilt(StatementKind::RandCase { items }));
            }
            StatementKind::For {
                init,
                mut condition,
                step,
                body,
            } => {
                self.count(span, "for", out);
                if let Some(c) = condition.as_mut() {
                    self.condition(c, "for");
                }
                let body = Box::new(self.wrap(*body));
                out.push(rebuilt(StatementKind::For {
                    init,
                    condition,
                    step,
                    body,
                }));
            }
            StatementKind::Foreach { array, vars, body } => {
                self.count(span, "foreach", out);
                let body = Box::new(self.wrap(*body));
                out.push(rebuilt(StatementKind::Foreach { array, vars, body }));
            }
            StatementKind::While {
                mut condition,
                body,
            } => {
                self.count(span, "while", out);
                self.condition(&mut condition, "while");
                let body = Box::new(self.wrap(*body));
                out.push(rebuilt(StatementKind::While { condition, body }));
            }
            StatementKind::DoWhile {
                body,
                mut condition,
            } => {
                self.count(span, "do", out);
                self.condition(&mut condition, "do while");
                let body = Box::new(self.wrap(*body));
                out.push(rebuilt(StatementKind::DoWhile { body, condition }));
            }
            StatementKind::Repeat { count, body } => {
                self.count(span, "repeat", out);
                let body = Box::new(self.wrap(*body));
                out.push(rebuilt(StatementKind::Repeat { count, body }));
            }
            StatementKind::Forever { body } => {
                self.count(span, "forever", out);
                let body = Box::new(self.wrap(*body));
                out.push(rebuilt(StatementKind::Forever { body }));
            }
            StatementKind::TimingControl {
                control,
                stmt: inner,
            } => {
                let kind = match &control {
                    TimingControl::Delay(_) => "delay",
                    TimingControl::Event(_) => "event",
                };
                self.count(span, kind, out);
                let inner = Box::new(self.wrap(*inner));
                out.push(rebuilt(StatementKind::TimingControl {
                    control,
                    stmt: inner,
                }));
            }
            StatementKind::Wait {
                condition,
                stmt: inner,
            } => {
                self.count(span, "wait", out);
                let inner = Box::new(self.wrap(*inner));
                out.push(rebuilt(StatementKind::Wait {
                    condition,
                    stmt: inner,
                }));
            }
            // Not statements of their own: declarations, and the markers and
            // bodies the executor and other constructs own.
            kind @ (StatementKind::Null
            | StatementKind::VarDecl { .. }
            | StatementKind::ParamDecl { .. }
            | StatementKind::Typedef(_)
            | StatementKind::Coverpoint { .. }
            | StatementKind::Cross { .. }
            | StatementKind::ScopePop
            | StatementKind::LoopStep
            | StatementKind::ForeachTail(_)
            | StatementKind::ForeverTail { .. }
            | StatementKind::RsAction { .. }
            | StatementKind::RsReturn) => out.push(rebuilt(kind)),
            StatementKind::BlockingAssign { lvalue, mut rvalue } => {
                self.count(span, "statement", out);
                self.fsm_hook(&lvalue, &rvalue, span, out);
                self.expr(&mut rvalue);
                self.expression(&mut rvalue, "assign");
                out.push(rebuilt(StatementKind::BlockingAssign { lvalue, rvalue }));
            }
            StatementKind::NonblockingAssign {
                lvalue,
                delay,
                mut rvalue,
            } => {
                self.count(span, "statement", out);
                self.fsm_hook(&lvalue, &rvalue, span, out);
                self.expr(&mut rvalue);
                self.expression(&mut rvalue, "assign");
                out.push(rebuilt(StatementKind::NonblockingAssign {
                    lvalue,
                    delay,
                    rvalue,
                }));
            }
            StatementKind::Expr(mut e) => {
                self.count(span, "statement", out);
                match &mut e.kind {
                    ExprKind::Call(bx_call) => {let args = &mut bx_call.args;
                        for a in args.iter_mut() {
                            self.expr(a);
                        }
                    }
                    ExprKind::AssignExpr { rvalue, .. } => self.expr(rvalue),
                    ExprKind::Binary {
                        op: BinaryOp::Assign,
                        right,
                        ..
                    } => self.expr(right),
                    _ => {}
                }
                out.push(rebuilt(StatementKind::Expr(e)));
            }
            StatementKind::Return(Some(mut e)) => {
                self.count(span, "statement", out);
                self.expr(&mut e);
                self.expression(&mut e, "return");
                out.push(rebuilt(StatementKind::Return(Some(e))));
            }
            kind => {
                self.count(span, "statement", out);
                out.push(rebuilt(kind));
            }
        }
    }

    /// An `if`, with its `else if` chain as one branch: one arm per
    /// condition plus the final `else`, written or implicit. A `unique` or
    /// `priority` chain has no implicit arm (no match is a violation).
    fn if_stmt(
        &mut self,
        unique_priority: Option<UniquePriority>,
        condition: Expression,
        then_stmt: Box<Statement>,
        else_stmt: Option<Box<Statement>>,
        span: Span,
        out: &mut Vec<Statement>,
    ) {
        if self.kinds & KIND_BRANCH == 0 {
            let then_stmt = Box::new(self.wrap(*then_stmt));
            let else_stmt = else_stmt.map(|e| Box::new(self.wrap(*e)));
            out.push(self.finish_if(unique_priority, condition, then_stmt, else_stmt, span, "if"));
            return;
        }
        let mut has_else = false;
        let mut tail = else_stmt.as_deref();
        while let Some(e) = tail {
            match &e.kind {
                StatementKind::If { else_stmt, .. } => tail = else_stmt.as_deref(),
                _ => {
                    has_else = true;
                    break;
                }
            }
        }
        let implicit = !has_else && unique_priority.is_none();
        let entry = implicit.then(|| self.counter());
        let site = self.cov.branches.len();
        self.cov.branches.push(BranchSite {
            scope: self.scope,
            span,
            kind: "if",
            entry,
            arms: Vec::new(),
        });
        let mut arms = Vec::new();
        let rewritten = self.if_arms(
            unique_priority,
            condition,
            then_stmt,
            else_stmt,
            span,
            true,
            &mut arms,
        );
        if implicit {
            arms.push(Arm {
                span,
                label: "else (implicit)",
                counter: None,
            });
        }
        self.cov.branches[site].arms = arms;
        if let Some(e) = entry {
            out.push(hit(e, span));
        }
        out.push(rewritten);
    }

    #[allow(clippy::too_many_arguments)]
    fn if_arms(
        &mut self,
        unique_priority: Option<UniquePriority>,
        condition: Expression,
        then_stmt: Box<Statement>,
        else_stmt: Option<Box<Statement>>,
        span: Span,
        first: bool,
        arms: &mut Vec<Arm>,
    ) -> Statement {
        let c = self.counter();
        arms.push(Arm {
            span: then_stmt.span,
            label: if first { "if" } else { "else if" },
            counter: Some(c),
        });
        let then_stmt = Box::new(self.arm(*then_stmt, c));
        let else_stmt = else_stmt.map(|e| {
            let e = *e;
            let espan = e.span;
            Box::new(match e.kind {
                StatementKind::If {
                    unique_priority: up,
                    condition: cond,
                    then_stmt: t,
                    else_stmt: el,
                } => {
                    self.if_arms(up, cond, t, el, espan, false, arms)
                }
                kind => {
                    let c = self.counter();
                    arms.push(Arm {
                        span: espan,
                        label: "else",
                        counter: Some(c),
                    });
                    self.arm(Statement::new(kind, espan), c)
                }
            })
        });
        let label = if first { "if" } else { "else if" };
        self.finish_if(unique_priority, condition, then_stmt, else_stmt, span, label)
    }

    fn finish_if(
        &mut self,
        unique_priority: Option<UniquePriority>,
        mut condition: Expression,
        mut then_stmt: Box<Statement>,
        else_stmt: Option<Box<Statement>>,
        span: Span,
        label: &'static str,
    ) -> Statement {
        let match_entry = if self.kinds & KIND_CONDITION != 0
            && super::Simulator::cond_uses_pattern_match(&condition)
        {
            // §12.6: keep a match in the if condition so the interpreter
            // installs its bindings inside the then branch.
            let (matched, entered) = self.condition_site(condition.span, label, true);
            let arm_span = then_stmt.span;
            then_stmt = Box::new(block(vec![hit(matched, arm_span), *then_stmt], arm_span));
            Some(entered)
        } else {
            self.condition(&mut condition, label);
            self.expr(&mut condition);
            None
        };
        let stmt = Statement::new(
            StatementKind::If {
                unique_priority,
                condition,
                then_stmt,
                else_stmt,
            },
            span,
        );
        match match_entry {
            Some(entered) => block(vec![hit(entered, span), stmt], span),
            None => stmt,
        }
    }

    /// A `case`: one arm per item, plus an implicit `default` when there is
    /// none (except for `unique` / `priority` cases).
    fn case_stmt(
        &mut self,
        unique_priority: Option<UniquePriority>,
        kind: CaseKind,
        expr: Expression,
        mut items: Vec<CaseItem>,
        span: Span,
        out: &mut Vec<Statement>,
    ) {
        if self.kinds & KIND_BRANCH == 0 {
            for it in items.iter_mut() {
                let st = std::mem::replace(&mut it.stmt, Statement::new(StatementKind::Null, span));
                it.stmt = self.wrap(st);
            }
        } else {
            let implicit = !items.iter().any(|it| it.is_default) && unique_priority.is_none();
            let entry = implicit.then(|| self.counter());
            let site = self.cov.branches.len();
            self.cov.branches.push(BranchSite {
                scope: self.scope,
                span,
                kind: match kind {
                    CaseKind::Case => "case",
                    CaseKind::Casez => "casez",
                    CaseKind::Casex => "casex",
                    CaseKind::CaseInside => "case inside",
                },
                entry,
                arms: Vec::new(),
            });
            let mut arms = Vec::new();
            for it in items.iter_mut() {
                let c = self.counter();
                arms.push(Arm {
                    span: it.span,
                    label: if it.is_default { "default" } else { "item" },
                    counter: Some(c),
                });
                let st = std::mem::replace(&mut it.stmt, Statement::new(StatementKind::Null, span));
                it.stmt = self.arm(st, c);
            }
            if implicit {
                arms.push(Arm {
                    span,
                    label: "default (implicit)",
                    counter: None,
                });
            }
            self.cov.branches[site].arms = arms;
            if let Some(e) = entry {
                out.push(hit(e, span));
            }
        }
        out.push(Statement::new(
            StatementKind::Case {
                unique_priority,
                kind,
                expr,
                items,
            },
            span,
        ));
    }

    /// Whether `e` is one atomic boolean condition that owns a true/false
    /// pair: a relational or equality test, an `inside` / `matches` test, or a
    /// bare boolean identifier. Arithmetic, calls, concatenations and
    /// multi-bit selects are truthiness contexts, not boolean conditions.
    fn atomic_condition(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(_) => true,
            ExprKind::Paren(inner) => Self::atomic_condition(inner),
            ExprKind::Binary { op, .. } => matches!(
                op,
                BinaryOp::Eq
                    | BinaryOp::Neq
                    | BinaryOp::CaseEq
                    | BinaryOp::CaseNeq
                    | BinaryOp::WildcardEq
                    | BinaryOp::WildcardNeq
                    | BinaryOp::Lt
                    | BinaryOp::Leq
                    | BinaryOp::Gt
                    | BinaryOp::Geq
            ),
            ExprKind::Inside(_) | ExprKind::Matches { .. } => true,
            _ => false,
        }
    }

    /// Instrument the atomic conditions in a guard expression, wrapping each in
    /// `$__xz_covc`. `&&` / `||` split into their operands; `!` and
    /// parentheses pass through without owning a site themselves.
    fn condition(&mut self, e: &mut Expression, label: &'static str) {
        if self.kinds & KIND_CONDITION == 0 {
            return;
        }
        self.probe_condition(e, label);
    }

    fn probe_condition(&mut self, e: &mut Expression, label: &'static str) {
        let splits = matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::LogAnd | BinaryOp::LogOr,
                ..
            } | ExprKind::Unary {
                op: UnaryOp::LogNot,
                ..
            } | ExprKind::Paren(_)
        );
        if splits {
            match &mut e.kind {
                ExprKind::Binary { left, right, .. } => {
                    self.probe_condition(left, label);
                    self.probe_condition(right, label);
                }
                ExprKind::Unary { operand, .. } => self.probe_condition(operand, label),
                ExprKind::Paren(inner) => self.probe_condition(inner, label),
                _ => {}
            }
        } else if Self::atomic_condition(e) {
            self.wrap_condition(e, label);
        }
    }

    fn condition_site(&mut self, span: Span, label: &'static str, false_includes_true: bool) -> (u32, u32) {
        let t = self.counter();
        let f = self.counter();
        self.cov.conditions.push(ConditionSite {
            scope: self.scope,
            span,
            kind: label,
            true_counter: t,
            false_counter: f,
            false_includes_true,
        });
        (t, f)
    }

    fn wrap_condition(&mut self, e: &mut Expression, label: &'static str) {
        let (t, _) = self.condition_site(e.span, label, false);
        let cspan = e.span;
        let cond = std::mem::replace(e, Expression::new(ExprKind::Empty, cspan));
        *e = Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: COND_FN.to_string(),
                args: vec![number(t, cspan), cond],
            })),
            cspan,
        );
    }

    /// Instrument the boolean subexpressions in a value-producing expression,
    /// outside the control-flow guards covered by condition coverage.
    fn expression(&mut self, e: &mut Expression, label: &'static str) {
        if self.kinds & KIND_EXPRESSION == 0 {
            return;
        }
        // §7.6: an identifier alone can be a whole-array copy. Wrapping
        // it in a scalar counter call loses its collection identity.
        // Identifiers under logical operators still have boolean context.
        let mut root = &*e;
        while let ExprKind::Paren(inner) = &root.kind {
            root = inner;
        }
        if !matches!(root.kind, ExprKind::Ident(_)) {
            self.probe_expression(e, label);
        }
    }

    fn probe_expression(&mut self, e: &mut Expression, label: &'static str) {
        let splits = matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::LogAnd | BinaryOp::LogOr,
                ..
            } | ExprKind::Unary {
                op: UnaryOp::LogNot,
                ..
            } | ExprKind::Paren(_)
        );
        if splits {
            match &mut e.kind {
                ExprKind::Binary { left, right, .. } => {
                    self.probe_expression(left, label);
                    self.probe_expression(right, label);
                    self.wrap_expression(e, "logical");
                }
                ExprKind::Unary { operand, .. } => {
                    self.probe_expression(operand, label);
                    self.wrap_expression(e, "logical");
                }
                ExprKind::Paren(inner) => self.probe_expression(inner, label),
                _ => {}
            }
        } else if Self::atomic_condition(e) {
            self.wrap_expression(e, label);
        }
    }

    fn expression_site(&mut self, span: Span, label: &'static str) -> (u32, u32) {
        let t = self.counter();
        let f = self.counter();
        self.cov.expressions.push(ExpressionSite {
            scope: self.scope,
            span,
            kind: label,
            true_counter: t,
            false_counter: f,
        });
        (t, f)
    }

    fn wrap_expression(&mut self, e: &mut Expression, label: &'static str) {
        let (t, _) = self.expression_site(e.span, label);
        let cspan = e.span;
        let expr = std::mem::replace(e, Expression::new(ExprKind::Empty, cspan));
        *e = Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: COND_FN.to_string(),
                args: vec![number(t, cspan), expr],
            })),
            cspan,
        );
    }

    /// Wrap the condition of every `?:` in `e` (see `COND_FN`). Stops at
    /// system calls, whose arguments some tasks read by shape.
    fn expr(&mut self, e: &mut Expression) {
        if self.kinds & (KIND_BRANCH | KIND_CONDITION) == 0 {
            return;
        }
        let espan = e.span;
        match &mut e.kind {
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr(condition);
                self.expr(then_expr);
                self.expr(else_expr);
                self.condition(condition, "ternary");
                if self.kinds & KIND_BRANCH != 0 {
                    let t = self.counter();
                    let f = self.counter();
                    self.cov.branches.push(BranchSite {
                        scope: self.scope,
                        span: espan,
                        kind: "ternary",
                        entry: None,
                        arms: vec![
                            Arm {
                                span: then_expr.span,
                                label: "true",
                                counter: Some(t),
                            },
                            Arm {
                                span: else_expr.span,
                                label: "false",
                                counter: Some(f),
                            },
                        ],
                    });
                    let cspan = condition.span;
                    let cond =
                        std::mem::replace(&mut **condition, Expression::new(ExprKind::Empty, cspan));
                    **condition = Expression::new(
                        ExprKind::SystemCall(Box::new(SystemCallData {
                            name: COND_FN.to_string(),
                            args: vec![number(t, cspan), cond],
                        })),
                        cspan,
                    );
                }
            }
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Paren(inner) => self.expr(inner),
            ExprKind::Concatenation(parts) => {
                for p in parts.iter_mut() {
                    self.expr(p);
                }
            }
            ExprKind::Replication(bx_replication) => {let exprs = &mut bx_replication.exprs;
                for p in exprs.iter_mut() {
                    self.expr(p);
                }
            }
            ExprKind::Index { expr, index } => {
                self.expr(expr);
                self.expr(index);
            }
            ExprKind::Call(bx_call1) => {let args = &mut bx_call1.args;
                for a in args.iter_mut() {
                    self.expr(a);
                }
            }
            _ => {}
        }
    }
}

/// Newline offsets of each retained source text, built on first use.
struct Lines<'a> {
    module: &'a ElaboratedModule,
    nl: HashMap<usize, Vec<usize>>,
}

impl Lines<'_> {
    /// File and line of `span`, in the text `src` names or else the only
    /// text long enough to contain it.
    fn locate(&mut self, span: Span, src: Option<u32>) -> Option<(String, u32)> {
        let texts = &self.module.source_texts;
        let i = match src
            .map(|s| s as usize)
            .filter(|&s| texts.get(s).is_some_and(|t| (span.start as usize) < t.len()))
        {
            Some(i) => i,
            None => {
                let mut fits = texts
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| (span.start as usize) < t.len());
                let (i, _) = fits.next()?;
                if fits.next().is_some() {
                    return None;
                }
                i
            }
        };
        let nl = self.nl.entry(i).or_insert_with(|| {
            texts[i]
                .bytes()
                .enumerate()
                .filter(|&(_, b)| b == b'\n')
                .map(|(p, _)| p)
                .collect()
        });
        let out_line = nl.partition_point(|&p| p < span.start as usize);
        if let Some(m) = self.module.source_line_maps.get(i).and_then(|m| m.as_ref()) {
            if let Some((f, l)) = m.file_line(out_line) {
                return Some((f.to_string(), l));
            }
        }
        let file = self.module.source_files.get(i).filter(|f| !f.is_empty())?;
        Some((file.clone(), out_line as u32 + 1))
    }
}

/// Offset of a module/interface/program/package declaration, ignoring comments
/// and string contents. Elaboration keeps instance offsets but not definition
/// spans; the defining source text is still available for this small lookup.
fn definition_offset(text: &str, name: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut declaration = None;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && &bytes[i..i + 2] != b"*/" {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                } else {
                    let end = bytes[i] == b'"';
                    i += 1;
                    if end {
                        break;
                    }
                }
            }
            continue;
        }
        let start = i;
        let escaped = bytes[i] == b'\\';
        if escaped {
            i += 1;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        } else if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' || bytes[i] == b'$' {
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$'))
            {
                i += 1;
            }
        } else {
            i += 1;
            declaration = None;
            continue;
        }
        let token = &text[start..i];
        let token = token.strip_prefix('\\').unwrap_or(token);
        if let Some(keyword) = declaration {
            if matches!(token, "automatic" | "static") {
                continue;
            }
            declaration = None;
            if token == name {
                return Some(keyword);
            }
        }
        if matches!(token, "module" | "interface" | "program" | "package") {
            declaration = Some(start);
        }
    }
    None
}

/// Source text for one coverage expression. Preprocessed text is intentional:
/// it is the expression whose counters were actually instrumented.
fn expression_text(module: &ElaboratedModule, src: Option<u32>, span: Span) -> String {
    src.and_then(|src| module.source_texts.get(src as usize))
        .and_then(|text| text.get(span.start as usize..span.end as usize))
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// Declaration source of a scope. Child instances already carry their exact
/// source offset; top-level definitions use `definition_offset` above.
fn scope_declaration(
    module: &ElaboratedModule,
    unit: &str,
    instance: &str,
) -> Option<(String, u32)> {
    let mut lines = Lines {
        module,
        nl: HashMap::default(),
    };
    if !instance.is_empty()
        && let Some(record) = module.instances.iter().find(|item| item.path == instance)
    {
        let parent_unit = if record.parent.is_empty() {
            if module.name == xezim_core::MULTI_TOP_WRAPPER {
                record.def_name.to_string()
            } else {
                module.name.clone()
            }
        } else {
            module
                .instances
                .iter()
                .find(|item| item.path == record.parent)
                .map(|item| item.def_name.to_string())
                .unwrap_or_default()
        };
        let src = module.src_file_of_module.get(&parent_unit).copied();
        if let Some(found) = lines.locate(
            Span::from_usize(record.src_pos, record.src_pos.saturating_add(1)),
            src,
        ) {
            return Some(found);
        }
    }
    let src = module.src_file_of_module.get(unit).copied()?;
    let offset = definition_offset(module.source_texts.get(src as usize)?, unit)?;
    lines.locate(Span::from_usize(offset, offset + 1), Some(src))
}

/// One reported statement, arm or toggle row after locating and merging.
#[derive(Clone)]
struct StmtRow {
    file: String,
    line: u32,
    start: usize,
    kind: &'static str,
    count: u64,
}

#[derive(Clone)]
struct ArmRow {
    line: u32,
    label: &'static str,
    count: u64,
}

#[derive(Clone)]
struct BranchRow {
    file: String,
    line: u32,
    start: usize,
    kind: &'static str,
    arms: Vec<ArmRow>,
}

#[derive(Clone)]
struct ConditionRow {
    file: String,
    line: u32,
    start: usize,
    kind: &'static str,
    text: String,
    true_count: u64,
    false_count: u64,
}

#[derive(Clone)]
struct ExpressionRow {
    file: String,
    line: u32,
    start: usize,
    kind: &'static str,
    text: String,
    true_count: u64,
    false_count: u64,
}

/// One extracted state machine as reported: its states in value order, each
/// with its hit count, and the declared transitions by state index.
#[derive(Clone)]
struct FsmRow {
    var: String,
    width: u32,
    states: Vec<(String, u64, u64)>,
    arcs: Vec<(usize, usize, u64)>,
}

#[derive(Clone)]
struct ToggleRow {
    name: String,
    rise: Vec<u32>,
    fall: Vec<u32>,
    t1: Vec<u64>,
    tx: Vec<u64>,
}

#[derive(Default)]
struct Report {
    stmts: Vec<StmtRow>,
    branches: Vec<BranchRow>,
    conditions: Vec<ConditionRow>,
    expressions: Vec<ExpressionRow>,
    fsms: Vec<FsmRow>,
    toggles: Vec<ToggleRow>,
}

#[derive(Clone, Copy, Default)]
struct Tally {
    covered: u64,
    total: u64,
}

impl Tally {
    fn add(&mut self, o: Tally) {
        self.covered += o.covered;
        self.total += o.total;
    }

    fn json(&self) -> String {
        if self.total == 0 {
            "{\"covered\": 0, \"total\": 0, \"percent\": null}".to_string()
        } else {
            format!(
                "{{\"covered\": {}, \"total\": {}, \"percent\": {:.2}}}",
                self.covered,
                self.total,
                self.percent()
            )
        }
    }

    fn percent(&self) -> f64 {
        100.0 * self.covered as f64 / self.total.max(1) as f64
    }

    fn text(&self) -> String {
        if self.total == 0 {
            "0/0".to_string()
        } else {
            format!("{}/{} ({:.2}%)", self.covered, self.total, self.percent())
        }
    }
}

impl Report {
    fn tallies(&self) -> Tallies {
        let mut t = Tallies::default();
        for s in &self.stmts {
            t[0].total += 1;
            t[0].covered += (s.count > 0) as u64;
        }
        for b in &self.branches {
            for a in &b.arms {
                t[1].total += 1;
                t[1].covered += (a.count > 0) as u64;
            }
        }
        for r in &self.toggles {
            t[2].total += 2 * r.rise.len() as u64;
            t[2].covered += r.rise.iter().filter(|&&c| c > 0).count() as u64
                + r.fall.iter().filter(|&&c| c > 0).count() as u64;
        }
        for c in &self.conditions {
            t[3].total += 2;
            t[3].covered += (c.true_count > 0) as u64 + (c.false_count > 0) as u64;
        }
        for e in &self.expressions {
            t[4].total += 2;
            t[4].covered += (e.true_count > 0) as u64 + (e.false_count > 0) as u64;
        }
        for f in &self.fsms {
            for s in &f.states {
                t[5].total += 1;
                t[5].covered += (s.2 > 0) as u64;
            }
            for a in &f.arcs {
                t[6].total += 1;
                t[6].covered += (a.2 > 0) as u64;
            }
        }
        t
    }

    /// Sort, and add up rows that name the same source construct (the
    /// copies a parameterized class or an expanded assignment makes).
    fn normalize(&mut self) {
        self.stmts.sort_by(|a, b| {
            (&a.file, a.line, a.start, a.kind).cmp(&(&b.file, b.line, b.start, b.kind))
        });
        let mut merged: Vec<StmtRow> = Vec::with_capacity(self.stmts.len());
        for s in self.stmts.drain(..) {
            match merged.last_mut() {
                Some(m) if m.file == s.file && m.start == s.start && m.kind == s.kind => {
                    m.count += s.count
                }
                _ => merged.push(s),
            }
        }
        self.stmts = merged;
        self.branches.sort_by(|a, b| {
            (&a.file, a.line, a.start, a.kind).cmp(&(&b.file, b.line, b.start, b.kind))
        });
        let mut merged: Vec<BranchRow> = Vec::with_capacity(self.branches.len());
        for b in self.branches.drain(..) {
            match merged.last_mut() {
                Some(m)
                    if m.file == b.file
                        && m.start == b.start
                        && m.kind == b.kind
                        && m.arms.len() == b.arms.len() =>
                {
                    for (x, y) in m.arms.iter_mut().zip(&b.arms) {
                        x.count += y.count;
                    }
                }
                _ => merged.push(b),
            }
        }
        self.branches = merged;
        self.conditions.sort_by(|a, b| {
            (&a.file, a.line, a.start, a.kind).cmp(&(&b.file, b.line, b.start, b.kind))
        });
        let mut merged: Vec<ConditionRow> = Vec::with_capacity(self.conditions.len());
        for c in self.conditions.drain(..) {
            match merged.last_mut() {
                Some(m) if m.file == c.file && m.start == c.start && m.kind == c.kind => {
                    m.true_count += c.true_count;
                    m.false_count += c.false_count;
                }
                _ => merged.push(c),
            }
        }
        self.conditions = merged;
        self.expressions.sort_by(|a, b| {
            (&a.file, a.line, a.start, a.kind).cmp(&(&b.file, b.line, b.start, b.kind))
        });
        let mut merged: Vec<ExpressionRow> = Vec::with_capacity(self.expressions.len());
        for e in self.expressions.drain(..) {
            match merged.last_mut() {
                Some(m) if m.file == e.file && m.start == e.start && m.kind == e.kind => {
                    m.true_count += e.true_count;
                    m.false_count += e.false_count;
                }
                _ => merged.push(e),
            }
        }
        self.expressions = merged;
        self.fsms.sort_by(|a, b| a.var.cmp(&b.var));
        self.toggles.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// Add another instance of the same design unit (rows keyed by source
    /// position and signal name).
    fn merge(&mut self, o: &Report) {
        self.stmts.extend(o.stmts.iter().cloned());
        self.branches.extend(o.branches.iter().cloned());
        self.conditions.extend(o.conditions.iter().cloned());
        self.expressions.extend(o.expressions.iter().cloned());
        for f in &o.fsms {
            match self.fsms.iter_mut().find(|s| s.var == f.var && s.states.len() == f.states.len()) {
                Some(s) => {
                    for (a, b) in s.states.iter_mut().zip(&f.states) {
                        a.2 += b.2;
                    }
                    for (a, b) in s.arcs.iter_mut().zip(&f.arcs) {
                        a.2 += b.2;
                    }
                }
                None => self.fsms.push(f.clone()),
            }
        }
        let mut by_name: HashMap<String, usize> = self
            .toggles
            .iter()
            .enumerate()
            .map(|(i, r)| (r.name.clone(), i))
            .collect();
        for r in &o.toggles {
            match by_name.get(&r.name) {
                Some(&i) if self.toggles[i].rise.len() == r.rise.len() => {
                    let t = &mut self.toggles[i];
                    for (a, b) in t.rise.iter_mut().zip(&r.rise) {
                        *a = a.saturating_add(*b);
                    }
                    for (a, b) in t.fall.iter_mut().zip(&r.fall) {
                        *a = a.saturating_add(*b);
                    }
                    for (a, b) in t.t1.iter_mut().zip(&r.t1) {
                        *a = a.saturating_add(*b);
                    }
                    for (a, b) in t.tx.iter_mut().zip(&r.tx) {
                        *a = a.saturating_add(*b);
                    }
                }
                _ => {
                    by_name.insert(r.name.clone(), self.toggles.len());
                    self.toggles.push(r.clone());
                }
            }
        }
        self.normalize();
    }

    fn json(&self, kinds: u8, indent: &str, out: &mut String) {
        let t = self.tallies();
        for (i, name) in KIND_NAMES.iter().enumerate() {
            if kinds & (1 << i) != 0 {
                out.push_str(&format!("{}\"{}\": {},\n", indent, name, t[i].json()));
            }
        }
        if kinds & KIND_STATEMENT != 0 {
            out.push_str(&format!("{}\"statements\": [", indent));
            for (i, s) in self.stmts.iter().enumerate() {
                out.push_str(&format!(
                    "{}{{\"file\": \"{}\", \"line\": {}, \"start\": {}, \"kind\": \"{}\", \"count\": {}}}",
                    if i == 0 { "" } else { ", " },
                    json_escape(&s.file),
                    s.line,
                    s.start,
                    s.kind,
                    s.count
                ));
            }
            out.push_str("],\n");
        }
        if kinds & KIND_BRANCH != 0 {
            out.push_str(&format!("{}\"branches\": [", indent));
            for (i, b) in self.branches.iter().enumerate() {
                out.push_str(&format!(
                    "{}{{\"file\": \"{}\", \"line\": {}, \"start\": {}, \"kind\": \"{}\", \"arms\": [",
                    if i == 0 { "" } else { ", " },
                    json_escape(&b.file),
                    b.line,
                    b.start,
                    b.kind
                ));
                for (j, a) in b.arms.iter().enumerate() {
                    out.push_str(&format!(
                        "{}{{\"line\": {}, \"arm\": \"{}\", \"count\": {}}}",
                        if j == 0 { "" } else { ", " },
                        a.line,
                        a.label,
                        a.count
                    ));
                }
                out.push_str("]}");
            }
            out.push_str("],\n");
        }
        if kinds & KIND_CONDITION != 0 {
            out.push_str(&format!("{}\"conditions\": [", indent));
            for (i, c) in self.conditions.iter().enumerate() {
                out.push_str(&format!(
                    "{}{{\"file\": \"{}\", \"line\": {}, \"start\": {}, \"kind\": \"{}\", \"text\": \"{}\", \"true\": {}, \"false\": {}}}",
                    if i == 0 { "" } else { ", " },
                    json_escape(&c.file),
                    c.line,
                    c.start,
                    c.kind,
                    json_escape(&c.text),
                    c.true_count,
                    c.false_count
                ));
            }
            out.push_str("],\n");
        }
        if kinds & KIND_EXPRESSION != 0 {
            out.push_str(&format!("{}\"expressions\": [", indent));
            for (i, e) in self.expressions.iter().enumerate() {
                out.push_str(&format!(
                    "{}{{\"file\": \"{}\", \"line\": {}, \"start\": {}, \"kind\": \"{}\", \"text\": \"{}\", \"true\": {}, \"false\": {}}}",
                    if i == 0 { "" } else { ", " },
                    json_escape(&e.file),
                    e.line,
                    e.start,
                    e.kind,
                    json_escape(&e.text),
                    e.true_count,
                    e.false_count
                ));
            }
            out.push_str("],\n");
        }
        if kinds & (KIND_FSM_STATE | KIND_FSM_TRANSITION) != 0 {
            out.push_str(&format!("{}\"fsms\": [", indent));
            for (i, f) in self.fsms.iter().enumerate() {
                out.push_str(&format!(
                    "{}{{\"fsm\": \"{}\", \"width\": {}",
                    if i == 0 { "" } else { ", " },
                    json_escape(&f.var),
                    f.width
                ));
                if kinds & KIND_FSM_STATE != 0 {
                    out.push_str(", \"states\": [");
                    for (j, (name, value, count)) in f.states.iter().enumerate() {
                        out.push_str(&format!(
                            "{}{{\"state\": \"{}\", \"value\": {}, \"count\": {}}}",
                            if j == 0 { "" } else { ", " },
                            json_escape(name),
                            value,
                            count
                        ));
                    }
                    out.push(']');
                }
                if kinds & KIND_FSM_TRANSITION != 0 {
                    out.push_str(", \"transitions\": [");
                    for (j, (from, to, count)) in f.arcs.iter().enumerate() {
                        out.push_str(&format!(
                            "{}{{\"from\": \"{}\", \"to\": \"{}\", \"count\": {}}}",
                            if j == 0 { "" } else { ", " },
                            json_escape(&f.states[*from].0),
                            json_escape(&f.states[*to].0),
                            count
                        ));
                    }
                    out.push(']');
                }
                out.push('}');
            }
            out.push_str("],\n");
        }
        if kinds & KIND_TOGGLE != 0 {
            out.push_str(&format!("{}\"toggles\": [", indent));
            let list32 = |v: &[u32]| {
                v.iter()
                    .map(|c| c.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let list64 = |v: &[u64]| {
                v.iter()
                    .map(|c| c.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            for (i, r) in self.toggles.iter().enumerate() {
                out.push_str(&format!(
                    "{}{{\"signal\": \"{}\", \"width\": {}, \"rise\": [{}], \"fall\": [{}], \"t1\": [{}], \"tx\": [{}]}}",
                    if i == 0 { "" } else { ", " },
                    json_escape(&r.name),
                    r.rise.len(),
                    list32(&r.rise),
                    list32(&r.fall),
                    list64(&r.t1),
                    list64(&r.tx)
                ));
            }
            out.push_str("],\n");
        }
        // Drop the trailing comma of the last member.
        if out.ends_with(",\n") {
            out.truncate(out.len() - 2);
            out.push('\n');
        }
    }
}

impl Simulator {
    /// Instrument the design for the code coverage the command line asked
    /// for. Runs first in `compile`, before any block is lowered.
    pub(super) fn instrument_code_coverage(&mut self) {
        let Some(cfg) = code_coverage() else {
            return;
        };
        // Every always body is instrumented as a tree (normally none is
        // lazy under coverage; this covers a configuration set late).
        self.flush_deferred_always();
        let kinds = cfg.kinds;
        let inst_paths: HashSet<String> = self
            .module
            .instances
            .iter()
            .map(|i| i.path.to_string())
            .collect();
        let mut cov = CodeCov {
            kinds,
            limit: cfg.scopes,
            scopes: Vec::new(),
            scope_index: HashMap::default(),
            stmts: Vec::new(),
            branches: Vec::new(),
            conditions: Vec::new(),
            expressions: Vec::new(),
            fsms: Vec::new(),
            fsm_index: HashMap::default(),
            counters: 0,
            ca_counter: HashMap::default(),
            inst_paths: inst_paths.clone(),
            toggle: None,
        };
        // Initial blocks and continuous assignments are instrumented where
        // `compile` and `build_comb_entries` take them (`cov_initial`,
        // `cov_contassign`): most of them are still lazy here, and building
        // them early would change the order and the passes they go through.
        if kinds
            & (KIND_STATEMENT
                | KIND_BRANCH
                | KIND_CONDITION
                | KIND_EXPRESSION
                | KIND_FSM_STATE
                | KIND_FSM_TRANSITION)
            != 0
        {
            // The FSM plan must exist before the always blocks are rewritten;
            // it only looks at clocked blocks and allocates its own counters.
            let mut always = std::mem::take(&mut self.module.always_blocks);
            self.cov_plan_fsms(&mut cov, &inst_paths, &always);
            let stmts = kinds & (KIND_STATEMENT | KIND_BRANCH | KIND_CONDITION | KIND_EXPRESSION)
                != 0;
            let mut program = std::mem::take(&mut self.module.program_initial_blocks);
            for ib in program.iter_mut().filter(|_| stmts) {
                if let Some(sc) =
                    Self::cov_instance_scope(&self.module, &mut cov, &inst_paths, &ib.scope)
                {
                    let span = ib.stmt.span;
                    let s =
                        std::mem::replace(&mut ib.stmt, Statement::new(StatementKind::Null, span));
                    ib.stmt = Instr {
                        cov: &mut cov,
                        kinds,
                        scope: sc,
                        fsm: None,
                    }
                    .wrap(s);
                }
            }
            self.module.program_initial_blocks = program;
            let mut fin = std::mem::take(&mut self.module.final_blocks);
            for fb in fin.iter_mut().filter(|_| stmts) {
                if let Some(sc) =
                    Self::cov_instance_scope(&self.module, &mut cov, &inst_paths, &fb.scope)
                {
                    let span = fb.stmt.span;
                    let s =
                        std::mem::replace(&mut fb.stmt, Statement::new(StatementKind::Null, span));
                    fb.stmt = Instr {
                        cov: &mut cov,
                        kinds,
                        scope: sc,
                        fsm: None,
                    }
                    .wrap(s);
                }
            }
            self.module.final_blocks = fin;
            for ab in always.iter_mut() {
                if let Some(sc) =
                    Self::cov_instance_scope(&self.module, &mut cov, &inst_paths, &ab.scope)
                {
                    let kind = match ab.kind {
                        crate::ast::decl::AlwaysKind::Always => "always",
                        crate::ast::decl::AlwaysKind::AlwaysComb => "always_comb",
                        crate::ast::decl::AlwaysKind::AlwaysFf => "always_ff",
                        crate::ast::decl::AlwaysKind::AlwaysLatch => "always_latch",
                    };
                    let span = ab.stmt.span;
                    let s =
                        std::mem::replace(&mut ab.stmt, Statement::new(StatementKind::Null, span));
                    let clocked = matches!(ab.kind, crate::ast::decl::AlwaysKind::AlwaysFf)
                        || matches!(
                            &s.kind,
                            StatementKind::TimingControl {
                                control: TimingControl::Event(EventControl::EventExpr(list)),
                                ..
                            } if list.iter().any(|e| e.edge.is_some())
                        );
                    ab.stmt = Instr {
                        cov: &mut cov,
                        kinds,
                        scope: sc,
                        fsm: clocked.then_some(&self.module),
                    }
                    .always(s, kind);
                }
            }
            self.module.always_blocks = always;
            if stmts {
            // Subroutines: a package's belong to the package, the others to
            // the instance their qualified name starts with.
            // A bare-named copy of an instance's subroutine (same source
            // span) is not the top module's own.
            let dotted: HashSet<(String, usize)> = self
                .module
                .functions
                .iter()
                .map(|(k, f)| (k, f.span))
                .chain(self.module.tasks.iter().map(|(k, t)| (k, t.span)))
                .filter_map(|(k, sp)| {
                    let (_, leaf) = k.rsplit_once('.')?;
                    Some((leaf.to_string(), sp.start as usize))
                })
                .collect();
            let copy = |k: &str, sp: Span| {
                !k.contains('.')
                    && !k.contains("::")
                    && dotted.contains(&(k.to_string(), sp.start as usize))
            };
            // Materialize any deferred instance-scoped callable bodies before
            // instrumenting so per-instance signal references are in place.
            let deferred_fns: Vec<String> =
                self.module.deferred_function_bodies.keys().cloned().collect();
            for key in deferred_fns {
                Self::materialize_deferred_fn_in_place(&mut self.module, &key);
            }
            let deferred_tasks: Vec<String> =
                self.module.deferred_task_bodies.keys().cloned().collect();
            for key in deferred_tasks {
                Self::materialize_deferred_task_in_place(&mut self.module, &key);
            }
            let mut functions = std::mem::take(&mut self.module.functions).into_map();
            for (key, fd) in functions.iter_mut() {
                if copy(key, fd.span) && !self.module.pkg_subr_owner.contains_key(key.as_str()) {
                    continue;
                }
                if let Some(sc) = self.cov_subroutine_scope(&mut cov, &inst_paths, key) {
                    let items = std::mem::take(&mut fd.items);
                    fd.items = Instr {
                        cov: &mut cov,
                        kinds,
                        scope: sc,
                        fsm: None,
                    }
                    .stmts(items.into_vec()).into();
                }
            }
            self.module.functions = xezim_core::elaborate::FuncTable::from_map(functions);
            let mut tasks = std::mem::take(&mut self.module.tasks);
            for (key, td) in tasks.iter_mut() {
                if copy(key, td.span) && !self.module.pkg_subr_owner.contains_key(key.as_str()) {
                    continue;
                }
                if let Some(sc) = self.cov_subroutine_scope(&mut cov, &inst_paths, key) {
                    let items = std::mem::take(&mut td.items);
                    td.items = Instr {
                        cov: &mut cov,
                        kinds,
                        scope: sc,
                        fsm: None,
                    }
                    .stmts(items.into_vec()).into();
                }
            }
            self.module.tasks = tasks;
            self.cov_instrument_classes(&mut cov);
            }
        }
        if kinds & KIND_TOGGLE != 0 {
            let names = std::mem::take(&mut self.code_cov_toggle_names);
            cov.toggle = Some(self.cov_build_toggle(&mut cov, &inst_paths, names));
            self.enable_dump_dirty_tracking();
        }
        self.code_cov_hits = vec![0; cov.counters as usize];
        self.code_cov = Some(Box::new(cov));
    }

    /// An initial block elaboration made rather than the source: a
    /// variable declaration's initializer, or a module-level assertion.
    fn cov_synthesized_initial(s: &Statement) -> bool {
        let dummy = |sp: Span| sp.start == 0 && sp.end == 0;
        match &s.kind {
            _ if dummy(s.span) => true,
            StatementKind::BlockingAssign { lvalue, .. } => dummy(lvalue.span),
            StatementKind::Assertion(a) => a.is_property || a.deferred.is_some(),
            _ => false,
        }
    }

    /// Instrument an initial block as `compile` schedules it.
    pub(super) fn cov_initial(&mut self, mut ib: InitialBlock) -> InitialBlock {
        let Some(mut cov) = self.code_cov.take() else {
            return ib;
        };
        let kinds = cov.kinds;
        if kinds & (KIND_STATEMENT | KIND_BRANCH | KIND_CONDITION | KIND_EXPRESSION) != 0
            && !Self::cov_synthesized_initial(&ib.stmt)
        {
            let paths = std::mem::take(&mut cov.inst_paths);
            if let Some(sc) = Self::cov_instance_scope(&self.module, &mut cov, &paths, &ib.scope) {
                let span = ib.stmt.span;
                let s = std::mem::replace(&mut ib.stmt, Statement::new(StatementKind::Null, span));
                ib.stmt = Instr {
                    cov: &mut cov,
                    kinds,
                    scope: sc,
                    fsm: None,
                }
                .wrap(s);
            }
            cov.inst_paths = paths;
            self.code_cov_hits.resize(cov.counters as usize, 0);
        }
        self.code_cov = Some(cov);
        ib
    }

    /// Instrument a continuous assignment as `build_comb_entries` takes it:
    /// its `?:`s become branches, and it gets its statement counter (shared
    /// by the pieces one assignment expands to), which is returned. Takes
    /// the fields it needs: the caller's iterator holds `module`.
    pub(super) fn cov_contassign(
        module: &ElaboratedModule,
        code_cov: &mut Option<Box<CodeCov>>,
        hits: &mut Vec<u64>,
        ca: &mut crate::compiler::elaborate::FullContinuousAssignment,
    ) -> Option<u32> {
        let (span, scope) = ca.origin().cloned()?;
        let cov = code_cov.as_mut()?;
        let kinds = cov.kinds;
        let scope = if scope.is_empty() {
            Self::cov_lhs_base(&ca.lhs)
                .and_then(|n| n.rsplit_once('.').map(|(p, _)| p.to_string()))
                .unwrap_or_default()
        } else {
            scope.to_string()
        };
        let paths = std::mem::take(&mut cov.inst_paths);
        let sc = Self::cov_instance_scope(module, cov, &paths, &scope);
        cov.inst_paths = paths;
        let sc = sc?;
        let mut ins = Instr {
            cov,
            kinds,
            scope: sc,
            fsm: None,
        };
        ins.expr(&mut ca.rhs);
        ins.expression(&mut ca.rhs, "assign");
        let mut counter = None;
        if kinds & KIND_STATEMENT != 0 {
            let key = (span.start as usize, span.end as usize, scope);
            counter = Some(match ins.cov.ca_counter.get(&key) {
                Some(&c) => c,
                None => {
                    let c = ins.counter();
                    ins.cov.stmts.push(StmtSite {
                        scope: sc,
                        span,
                        kind: "assign",
                        counter: c,
                    });
                    ins.cov.ca_counter.insert(key, c);
                    c
                }
            });
        }
        hits.resize(cov.counters as usize, 0);
        counter
    }

    /// The signal-name base of a continuous assignment's target.
    fn cov_lhs_base(e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(h) => Some(
                h.path
                    .iter()
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            ),
            ExprKind::Index { expr, .. } => { Self::cov_lhs_base(expr) },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; Self::cov_lhs_base(expr) },
            ExprKind::MemberAccess(bx_member_access) => { let expr = &bx_member_access.expr; Self::cov_lhs_base(expr) },
            ExprKind::Paren(expr) => { Self::cov_lhs_base(expr) },
            _ => None,
        }
    }

    /// The instance a block scope (`u0.u1.genblk2`) belongs to: its longest
    /// prefix that names an instance, else the top. `None` when the command
    /// line's scope limit leaves it out.
    pub(super) fn cov_instance_scope(
        module: &ElaboratedModule,
        cov: &mut CodeCov,
        inst_paths: &HashSet<String>,
        scope: &str,
    ) -> Option<u32> {
        let mut path = scope;
        let inst = loop {
            if path.is_empty() || inst_paths.contains(path) {
                break path;
            }
            match path.rsplit_once('.') {
                Some((p, _)) => path = p,
                None => path = "",
            }
        };
        let wrapper = module.name == xezim_core::MULTI_TOP_WRAPPER;
        let name = if wrapper {
            inst.to_string()
        } else if inst.is_empty() {
            module.name.clone()
        } else {
            format!("{}.{}", module.name, inst)
        };
        if name.is_empty() {
            return None;
        }
        if !cov.limit.is_empty()
            && !cov.limit.iter().any(|l| {
                name == *l
                    || name.starts_with(&format!("{}.", l))
                    || (!wrapper && inst == l.as_str())
                    || (!wrapper && inst.starts_with(&format!("{}.", l)))
            })
        {
            return None;
        }
        let key = format!("i:{}", inst);
        if let Some(&i) = cov.scope_index.get(&key) {
            return Some(i);
        }
        let unit = if inst.is_empty() {
            module.name.clone()
        } else {
            module
                .instances
                .iter()
                .find(|i| i.path == inst)
                .map(|i| i.def_name.to_string())
                .unwrap_or_default()
        };
        let src = module.src_file_of_module.get(&unit).copied();
        let i = cov.scopes.len() as u32;
        cov.scopes.push(Scope {
            name,
            decl: scope_declaration(module, &unit, inst),
            unit,
            kind: "instance",
            src,
        });
        cov.scope_index.insert(key, i);
        Some(i)
    }

    /// A scope outside the instance tree: a package, `$unit`, or the module
    /// that declares a class. Library packages count only when named.
    fn cov_package_scope(
        &self,
        cov: &mut CodeCov,
        name: &str,
        src_key: &str,
        kind: &'static str,
    ) -> Option<u32> {
        let listed = cov.limit.iter().any(|l| l == name);
        if !cov.limit.is_empty() && !listed {
            return None;
        }
        if !listed && LIBRARY_PACKAGES.contains(&name) {
            return None;
        }
        let key = format!("p:{}", name);
        if let Some(&i) = cov.scope_index.get(&key) {
            return Some(i);
        }
        let src = self
            .module
            .src_file_of_module
            .get(src_key)
            .or_else(|| self.module.src_file_of_module.get(name))
            .copied();
        let i = cov.scopes.len() as u32;
        cov.scopes.push(Scope {
            name: name.to_string(),
            decl: scope_declaration(&self.module, src_key, ""),
            unit: name.to_string(),
            kind,
            src,
        });
        cov.scope_index.insert(key, i);
        Some(i)
    }

    fn cov_subroutine_scope(
        &self,
        cov: &mut CodeCov,
        inst_paths: &HashSet<String>,
        key: &str,
    ) -> Option<u32> {
        if let Some((pkg, _)) = key.split_once("::") {
            return self.cov_package_scope(cov, pkg, pkg, "package");
        }
        if let Some(pkg) = self.module.pkg_subr_owner.get(key) {
            let pkg = pkg.clone();
            return self.cov_package_scope(cov, &pkg, &pkg, "package");
        }
        let scope = key.rsplit_once('.').map(|(p, _)| p).unwrap_or("");
        Self::cov_instance_scope(&self.module, cov, inst_paths, scope)
    }

    fn cov_instrument_classes(&mut self, cov: &mut CodeCov) {
        let kinds = cov.kinds;
        let mut classes = std::mem::take(&mut self.module.classes);
        let mut done: HashMap<usize, Arc<crate::compiler::elaborate::ElaboratedClass>> =
            HashMap::default();
        let mut keys: Vec<String> = classes.keys().cloned().collect();
        keys.sort();
        for key in keys {
            let Some(arc) = classes.get(&key) else {
                continue;
            };
            let ptr = Arc::as_ptr(arc) as usize;
            if let Some(same) = done.get(&ptr) {
                classes.insert(key, same.clone());
                continue;
            }
            let (scope_name, src_key, kind) = match self.module.class_decl_pkg.get(&arc.name) {
                Some(p) => (p.clone(), p.clone(), "package"),
                None => match &arc.declaring_module {
                    Some(m) => (m.clone(), m.clone(), "module"),
                    None => ("$unit".to_string(), arc.name.clone(), "unit"),
                },
            };
            let Some(sc) = self.cov_package_scope(cov, &scope_name, &src_key, kind) else {
                continue;
            };
            if scope_name == "$unit" || cov.scopes[sc as usize].src.is_none() {
                // A file-scope class: its own entry locates its methods.
                if let Some(&f) = self.module.src_file_of_module.get(&arc.name) {
                    if cov.scopes[sc as usize].src.is_none() {
                        cov.scopes[sc as usize].src = Some(f);
                    }
                }
            }
            let mut arc = classes.remove(&key).unwrap();
            let cls = Arc::make_mut(&mut arc);
            let mut names: Vec<String> = cls.methods.keys().cloned().collect();
            names.sort();
            for m in names {
                let Some(method) = Arc::make_mut(&mut cls.methods).get_mut(&m) else {
                    continue;
                };
                let items = match &mut method.kind {
                    crate::ast::decl::ClassMethodKind::Function(fd)
                    | crate::ast::decl::ClassMethodKind::Extern(fd) => &mut fd.items,
                    crate::ast::decl::ClassMethodKind::Task(td) => &mut td.items,
                    crate::ast::decl::ClassMethodKind::PureVirtual(_) => continue,
                };
                let body = std::mem::take(items);
                *items = Instr {
                    cov: &mut *cov,
                    kinds,
                    scope: sc,
                    fsm: None,
                }
                .stmts(body.into_vec()).into();
            }
            done.insert(ptr, arc.clone());
            classes.insert(key, arc);
        }
        self.module.classes = classes;
    }

    /// Count counter `c` (`Insn::CovHit`). Out of line, so the executors'
    /// hot loops compile as they do without code coverage.
    #[inline(never)]
    pub(super) fn cov_count(&mut self, c: u32) {
        if !self.code_cov_enabled {
            return;
        }
        if let Some(h) = self.code_cov_hits.get_mut(c as usize) {
            *h += 1;
        }
    }

    /// `TsInsn::CovHit`: count, and note the count on the save list so a
    /// bail takes it back (`ts_restore_saved`) before the block runs again.
    #[inline(never)]
    pub(super) fn ts_cov_hit(&mut self, c: u32) {
        self.cov_count(c);
        self.ts_save_list.push((c | TS_SAVE_COV, 0, 0));
    }

    /// Count a coverage marker's counter (interpreter side).
    pub(super) fn cov_hit(&mut self, arg: Option<&Expression>) {
        if !self.code_cov_enabled {
            return;
        }
        if let Some(c) = arg
            .and_then(marker_id)
            .and_then(|id| self.code_cov_hits.get_mut(id as usize))
        {
            *c += 1;
        }
    }

    /// `$__xz_covc(<n>, cond)`: count the condition's outcome, yield it.
    pub(super) fn cov_cond(&mut self, args: &[Expression]) -> Value {
        let Some(cond) = args.get(1) else {
            return Value::new(1);
        };
        let v = self.eval_expr(cond);
        if !self.code_cov_enabled {
            return v;
        }
        if let Some(id) = args.first().and_then(marker_id) {
            let slot = match v.is_nonzero() {
                Some(true) => Some(id),
                Some(false) => Some(id + 1),
                None => None,
            };
            if let Some(c) = slot.and_then(|s| self.code_cov_hits.get_mut(s as usize)) {
                *c += 1;
            }
        }
        v
    }

    /// Nets and variables toggle coverage tracks, by name, taken while the
    /// elaboration signal table still holds their declarations: the integral
    /// ones of instances (including child input/inout ports so each instance
    /// scope and design unit reports its full port activity, #1796), without
    /// unpacked arrays, `time` variables, subroutine variables and class
    /// properties.
    pub(super) fn cov_toggle_candidates(module: &ElaboratedModule) -> Vec<String> {
        let wants = code_coverage().is_some_and(|c| c.kinds & KIND_TOGGLE != 0);
        if !wants {
            return Vec::new();
        }
        let inst_paths: HashSet<&str> = module.instances.iter().map(|i| i.path.as_str()).collect();
        // Each instance's own name, without its array index (`u` for `u[0]`
        // and `g[0].u`), and its module.
        let inst_names: HashSet<(&str, &str)> = module
            .instances
            .iter()
            .map(|i| {
                let leaf = i.path.rsplit('.').next().unwrap_or_default();
                let name = leaf.split('[').next().unwrap_or_default();
                (name, i.def_name.as_str())
            })
            .collect();
        let subr_prefixes: Vec<String> = module
            .functions
            .keys()
            .chain(module.tasks.keys())
            .map(|k| format!("{}.", k))
            .collect();
        let mut out: Vec<String> = module
            .signals
            .iter()
            .filter(|(name, sig)| {
                if sig.is_const || sig.is_real || sig.width == 0 {
                    return false;
                }
                if name.contains("__xz") || name.starts_with("__") || name.contains("::") {
                    return false;
                }
                if let Some((base, _)) = name.split_once('[') {
                    if module.arrays.contains_key(base)
                        || module.arrays_nd.contains_key(base)
                        || module.dynamic_arrays.contains(base)
                        || module.associative_arrays.contains_key(base)
                    {
                        return false;
                    }
                }
                let n = name.as_str();
                // Enum constants and parameters, and the placeholders named
                // after instances.
                if module.parameters.contains_key(n) || inst_paths.contains(n) {
                    return false;
                }
                if module.arrays.contains_key(n)
                    || module.arrays_nd.contains_key(n)
                    || module.dynamic_arrays.contains(n)
                    || module.associative_arrays.contains_key(n)
                    || module.queue_vars.contains(n)
                    || module.string_signals.contains(n)
                    || module.events.contains(n)
                {
                    return false;
                }
                if let Some(t) = &sig.type_name {
                    if module.classes.contains_key(t.as_str())
                        || module.interfaces.contains(t.as_str())
                    {
                        return false;
                    }
                    // Instances and generate blocks are scopes, not signals
                    // (§23.6). Elaboration gives the top module a 1-bit
                    // placeholder signal under each one's name, so that
                    // hierarchical names through it validate: typed
                    // `$genblock` for a generate block and by its module for
                    // an instance, including an instance array and one in a
                    // generate block, which have no instance path of that
                    // name.
                    if t == "$genblock" || inst_names.contains(&(n, t.as_str())) {
                        return false;
                    }
                }
                match module.var_decl_types.get(n) {
                    Some(DataType::IntegerAtom {
                        kind: IntegerAtomType::Time,
                        ..
                    })
                    | Some(DataType::Real { .. })
                    | Some(DataType::Simple { .. })
                    | Some(DataType::Interface { .. }) => return false,
                    _ => {}
                }
                !subr_prefixes.iter().any(|p| n.starts_with(p.as_str()))
            })
            .map(|(name, _)| name.clone())
            .collect();
        out.sort();
        out
    }

    fn cov_build_toggle(
        &mut self,
        cov: &mut CodeCov,
        inst_paths: &HashSet<String>,
        names: Vec<String>,
    ) -> Toggle {
        let mut t = Toggle {
            slot: vec![u32::MAX; self.signal_table.len()],
            ids: Vec::new(),
            width: Vec::new(),
            word0: Vec::new(),
            bit0: Vec::new(),
            words: Vec::new(),
            rise: Vec::new(),
            fall: Vec::new(),
            t1: Vec::new(),
            tx: Vec::new(),
            names: Vec::new(),
        };
        let top_prefix = format!("{}.", self.module.name);
        let lookup_id = |sim: &Simulator, n: &str| -> Option<usize> {
            sim.signal_name_to_id.get(n).copied().or_else(|| {
                sim.signal_name_to_id
                    .get(format!("{}{}", top_prefix, n).as_str())
                    .copied()
            })
        };
        for name in names {
            // #1796: follow `port_aliases` (bounded walk) so a child input or
            // inout port connected to a parent net of the same width shares
            // that net's tracked slot and reports its exact toggles and T1/TX,
            // even when the child port name itself has no separate signal id.
            let mut rep_name: &str = name.as_str();
            let mut id = lookup_id(self, rep_name);
            let orig_width = id.and_then(|i| self.signal_widths.get(i).copied());
            for _ in 0..64 {
                let Some(parent) = self.module.port_aliases.get(rep_name) else {
                    break;
                };
                let parent = parent.as_str();
                if self.module.events.contains(parent) {
                    break;
                }
                let Some(pid) = lookup_id(self, parent) else {
                    rep_name = parent;
                    continue;
                };
                let pwidth = self.signal_widths.get(pid).copied().unwrap_or(0);
                if pwidth == 0
                    || self.signal_real.get(pid).copied().unwrap_or(false)
                    || orig_width.is_some_and(|w| w != pwidth)
                {
                    break;
                }
                id = Some(pid);
                rep_name = parent;
            }
            let Some(id) = id else {
                continue;
            };
            let width = self.signal_widths.get(id).copied().unwrap_or(0);
            if width == 0 || self.signal_real.get(id).copied().unwrap_or(false) {
                continue;
            }
            // The owning instance: the longest instance path the name
            // starts with; the rest is the signal's name within it.
            let mut inst = "";
            let mut rest = name.as_str();
            let mut cut = name.len();
            while let Some(p) = name[..cut].rfind('.') {
                if inst_paths.contains(&name[..p]) {
                    inst = &name[..p];
                    rest = &name[p + 1..];
                    break;
                }
                cut = p;
            }
            let Some(sc) = Self::cov_instance_scope(&self.module, cov, inst_paths, inst) else {
                continue;
            };
            let k = if t.slot[id] != u32::MAX {
                t.slot[id]
            } else {
                let k = t.ids.len() as u32;
                t.slot[id] = k;
                t.ids.push(id as u32);
                t.width.push(width);
                t.word0.push(t.words.len() as u32);
                t.bit0.push(t.rise.len() as u32);
                let words = width.div_ceil(64) as usize;
                let v = &self.signal_table[id];
                for w in 0..words {
                    let n = (width as usize - w * 64).min(64);
                    let (pv, px) = v.slice_bits_swar(w * 64, n);
                    t.words.push(Word {
                        v: pv,
                        x: px,
                        at: u64::MAX,
                        bv: pv,
                        bx: px,
                    });
                }
                t.rise.resize(t.rise.len() + width as usize, 0);
                t.fall.resize(t.fall.len() + width as usize, 0);
                t.t1.resize(t.t1.len() + width as usize, 0);
                t.tx.resize(t.tx.len() + width as usize, 0);
                k
            };
            t.names.push((sc, rest.to_string(), k));
        }
        t
    }

    /// End of a tick or of a time slot: compare every tracked signal written
    /// since the last sample with its value at the end of the previous slot.
    pub(super) fn cov_toggle_sample(&mut self) {
        if !self.code_cov_enabled {
            return;
        }
        let Some(t) = self.code_cov.as_mut().and_then(|c| c.toggle.as_mut()) else {
            return;
        };
        let now = self.time;
        let full = !self.dump_dirty_active;
        let n = if full {
            t.ids.len()
        } else {
            self.dump_dirty.len()
        };
        for i in 0..n {
            let k = if full {
                i
            } else {
                match t.slot.get(self.dump_dirty[i] as usize) {
                    Some(&k) if k != u32::MAX => k as usize,
                    _ => continue,
                }
            };
            let id = t.ids[k] as usize;
            let width = t.width[k] as usize;
            if width <= 64 {
                let (v, x) = match self.signal_inline_bits.get(id) {
                    Some(sl) => (sl[0], sl[1]),
                    None => self.signal_table[id].raw_bits(),
                };
                let mask = if width == 64 {
                    u64::MAX
                } else {
                    (1u64 << width) - 1
                };
                t.sample(k, v & mask, x & mask, 0, now);
            } else {
                for w in 0..width.div_ceil(64) {
                    let n = (width - w * 64).min(64);
                    let (v, x) = self.signal_table[id].slice_bits_swar(w * 64, n);
                    t.sample(k, v, x, w, now);
                }
            }
        }
    }

    /// Reset every runtime counter to zero: the statement/branch/condition/
    /// expression/FSM counters in `code_cov_hits`, and the toggle rise/fall
    /// (and time) counts. Called by `$coverage_control(RESET, ...)`.
    pub(super) fn cov_reset_counters(&mut self) {
        for h in self.code_cov_hits.iter_mut() {
            *h = 0;
        }
        if let Some(t) = self.code_cov.as_mut().and_then(|c| c.toggle.as_mut()) {
            for c in t.rise.iter_mut() {
                *c = 0;
            }
            for c in t.fall.iter_mut() {
                *c = 0;
            }
            for c in t.t1.iter_mut() {
                *c = 0;
            }
            for c in t.tx.iter_mut() {
                *c = 0;
            }
        }
    }

    /// On START after a STOP, refresh each tracked toggle word's baseline to
    /// the signal's current value without crediting rise/fall or time. While
    /// collection was stopped, `cov_toggle_sample` did not run, so the stored
    /// previous value is stale; the first post-START sample would otherwise
    /// count transitions that happened during the stop.
    pub(super) fn cov_toggle_resync(&mut self) {
        let Some(t) = self.code_cov.as_mut().and_then(|c| c.toggle.as_mut()) else {
            return;
        };
        let now = self.time;
        for k in 0..t.ids.len() {
            let id = t.ids[k] as usize;
            let width = t.width[k] as usize;
            let w0 = t.word0[k] as usize;
            if width <= 64 {
                let (v, x) = match self.signal_inline_bits.get(id) {
                    Some(sl) => (sl[0], sl[1]),
                    None => self.signal_table[id].raw_bits(),
                };
                let mask = if width == 64 { u64::MAX } else { (1u64 << width) - 1 };
                let v = v & mask;
                let x = x & mask;
                t.words[w0] = Word { v, x, at: now, bv: v, bx: x };
            } else {
                for w in 0..width.div_ceil(64) {
                    let n = (width - w * 64).min(64);
                    let (v, x) = self.signal_table[id].slice_bits_swar(w * 64, n);
                    t.words[w0 + w] = Word { v, x, at: now, bv: v, bx: x };
                }
            }
        }
    }

    /// Aggregate statement/branch/toggle/condition/expression/FSM tallies for
    /// the whole design (the per-scope `Report`s added up), for the
    /// `$coverage_get`/`$coverage_get_max` queries.
    fn cov_totals(&self) -> Tallies {
        let mut total = Tallies::default();
        for r in self.cov_report() {
            for (t, x) in total.iter_mut().zip(r.tallies()) {
                t.add(x);
            }
        }
        total
    }

    /// Covered (hit) count for a coverage type; `None` when the type has no
    /// tally in this collector. The `scope` and `name` arguments are accepted
    /// but ignored: the first version reports the global aggregate only.
    pub(super) fn cov_query_covered(&self, ty: i64) -> Option<u64> {
        match ty {
            SV_COV_ASSERTION => Some(
                self.assertion_stats
                    .values()
                    .filter(|s| s.pass_count > 0)
                    .count() as u64,
            ),
            SV_COV_STATEMENT => Some(self.cov_totals()[0].covered),
            SV_COV_TOGGLE => Some(self.cov_totals()[2].covered),
            SV_COV_FSM_STATE => Some(self.cov_totals()[5].covered),
            _ => None,
        }
    }

    /// A signed 32-bit `$coverage_control` status return.
    fn cov_status(n: i64) -> Value {
        let mut v = Value::from_u64(n as u64, 32);
        v.is_signed = true;
        v
    }

    /// `$set_coverage_db_name(<name>)`: redirect the coverage DB output file.
    /// Empty name leaves the current/default path in place.
    pub(super) fn cov_set_db_name(&mut self, args: &[Expression]) {
        let name = args
            .first()
            .map(|a| self.eval_expr(a).to_sv_string())
            .unwrap_or_default();
        if !name.trim().is_empty() {
            super::code_cov::set_coverage_db_path(std::path::PathBuf::from(name));
        }
    }

    /// `$coverage_save(<type>, <name>)`: serialize and write the current report
    /// to `<name>`; an empty name uses the default coverage DB path. The
    /// `<type>` argument is accepted but ignored in this version (the whole
    /// report is written, as the collector has no per-type database split).
    pub(super) fn cov_save(&mut self, args: &[Expression]) {
        let name = args
            .get(1)
            .map(|a| self.eval_expr(a).to_sv_string())
            .unwrap_or_default();
        let path = if name.trim().is_empty() {
            super::code_cov::coverage_db_path()
        } else {
            std::path::PathBuf::from(name)
        };
        self.write_coverage_database(&path);
    }

    /// Whether `ty` names a coverage type this collector tallies.
    fn cov_type_known(ty: i64) -> bool {
        matches!(
            ty,
            SV_COV_ASSERTION | SV_COV_FSM_STATE | SV_COV_STATEMENT | SV_COV_TOGGLE
        )
    }

    /// `$coverage_control(<cmd>, <type>, <scope>, <name>)`: START/STOP gate
    /// counting, RESET clears the counters, CHECK reports whether collection
    /// is active and present. `<scope>` and `<name>` are ignored (global
    /// aggregate) in this version.
    pub(super) fn cov_control(&mut self, args: &[Expression]) -> Value {
        let cmd = args.first().and_then(|a| self.eval_expr(a).to_i64()).unwrap_or(-1);
        let ty = args.get(1).and_then(|a| self.eval_expr(a).to_i64()).unwrap_or(-1);
        if !Self::cov_type_known(ty) {
            return Self::cov_status(SV_COV_ERROR);
        }
        match cmd {
            SV_COV_START => {
                if self.code_cov.is_none() && self.assertion_stats.is_empty() {
                    return Self::cov_status(SV_COV_NOCOV);
                }
                self.cov_toggle_resync();
                self.code_cov_enabled = true;
                Self::cov_status(SV_COV_OK)
            }
            SV_COV_STOP => {
                self.code_cov_enabled = false;
                Self::cov_status(SV_COV_OK)
            }
            SV_COV_RESET => {
                self.cov_reset_counters();
                if ty == SV_COV_ASSERTION {
                    for st in self.assertion_stats.values_mut() {
                        st.pass_count = 0;
                        st.fail_count = 0;
                    }
                }
                Self::cov_status(SV_COV_OK)
            }
            SV_COV_CHECK => {
                if !self.code_cov_enabled || (self.code_cov.is_none() && self.assertion_stats.is_empty())
                {
                    Self::cov_status(SV_COV_NOCOV)
                } else {
                    Self::cov_status(SV_COV_OK)
                }
            }
            _ => Self::cov_status(SV_COV_ERROR),
        }
    }

    /// `$coverage_get(<type>, <scope>, <name>)`: covered count for the type;
    /// `<scope>` and `<name>` are ignored (global aggregate).
    pub(super) fn cov_get(&mut self, args: &[Expression]) -> Value {
        let ty = args.first().and_then(|a| self.eval_expr(a).to_i64()).unwrap_or(-1);
        match self.cov_query_covered(ty) {
            Some(n) => Value::from_u64(n, 32),
            None => Self::cov_status(SV_COV_ERROR),
        }
    }

    /// `$coverage_get_max(<type>, <scope>, <name>)`: total site count for the
    /// type; `<scope>` and `<name>` are ignored (global aggregate).
    pub(super) fn cov_get_max(&mut self, args: &[Expression]) -> Value {
        let ty = args.first().and_then(|a| self.eval_expr(a).to_i64()).unwrap_or(-1);
        match self.cov_query_total(ty) {
            Some(n) => Value::from_u64(n, 32),
            None => Self::cov_status(SV_COV_ERROR),
        }
    }

    /// `$coverage_merge(<type>, <name>)` / `$load_coverage_db(<name>)`:
    /// compatibility stubs. The runtime counters are not serialized, the JSON
    /// is a report view only, and there are no stable site ids, so a lossless
    /// cross-run restore/merge is impossible in this revision; deferred to a
    /// later database-schema PR. Each warns once and returns NOCOV / 0.
    pub(super) fn cov_merge_stub(&mut self, name: &str) -> Value {
        self.warn_system_task_once(
            name,
            &format!(
                "Warning: {name} ignored — cross-run coverage database merge/restore \
                 is not supported yet (report JSON only, no stable site ids)"
            ),
        );
        Self::cov_status(SV_COV_NOCOV)
    }

    /// Total (site) count for a coverage type; see `cov_query_covered`.
    pub(super) fn cov_query_total(&self, ty: i64) -> Option<u64> {
        match ty {
            SV_COV_ASSERTION => Some(self.assertion_stats.len() as u64),
            SV_COV_STATEMENT => Some(self.cov_totals()[0].total),
            SV_COV_TOGGLE => Some(self.cov_totals()[2].total),
            SV_COV_FSM_STATE => Some(self.cov_totals()[5].total),
            _ => None,
        }
    }

    fn cov_report(&self) -> Vec<Report> {
        let Some(cov) = self.code_cov.as_ref() else {
            return Vec::new();
        };
        let mut lines = Lines {
            module: &self.module,
            nl: HashMap::default(),
        };
        let mut reports: Vec<Report> = (0..cov.scopes.len()).map(|_| Report::default()).collect();
        let count = |c: u32| self.code_cov_hits.get(c as usize).copied().unwrap_or(0);
        for s in &cov.stmts {
            let src = cov.scopes[s.scope as usize].src;
            let (file, line) = lines.locate(s.span, src).unwrap_or_default();
            reports[s.scope as usize].stmts.push(StmtRow {
                file,
                line,
                start: s.span.start as usize,
                kind: s.kind,
                count: count(s.counter),
            });
        }
        for b in &cov.branches {
            let src = cov.scopes[b.scope as usize].src;
            let (file, line) = lines.locate(b.span, src).unwrap_or_default();
            let taken: u64 = b.arms.iter().filter_map(|a| a.counter).map(count).sum();
            let arms = b
                .arms
                .iter()
                .map(|a| ArmRow {
                    line: lines.locate(a.span, src).map(|(_, l)| l).unwrap_or(line),
                    label: a.label,
                    count: match a.counter {
                        Some(c) => count(c),
                        None => b.entry.map(count).unwrap_or(0).saturating_sub(taken),
                    },
                })
                .collect();
            reports[b.scope as usize].branches.push(BranchRow {
                file,
                line,
                start: b.span.start as usize,
                kind: b.kind,
                arms,
            });
        }
        for c in &cov.conditions {
            let src = cov.scopes[c.scope as usize].src;
            let (file, line) = lines.locate(c.span, src).unwrap_or_default();
            reports[c.scope as usize].conditions.push(ConditionRow {
                file,
                line,
                start: c.span.start as usize,
                kind: c.kind,
                text: expression_text(&self.module, src, c.span),
                true_count: count(c.true_counter),
                false_count: if c.false_includes_true {
                    count(c.false_counter).saturating_sub(count(c.true_counter))
                } else {
                    count(c.false_counter)
                },
            });
        }
        for e in &cov.expressions {
            let src = cov.scopes[e.scope as usize].src;
            let (file, line) = lines.locate(e.span, src).unwrap_or_default();
            reports[e.scope as usize].expressions.push(ExpressionRow {
                file,
                line,
                start: e.span.start as usize,
                kind: e.kind,
                text: expression_text(&self.module, src, e.span),
                true_count: count(e.true_counter),
                false_count: count(e.false_counter),
            });
        }
        if kinds_fsm(cov.kinds) {
            for site in &cov.fsms {
                let n = site.states.len();
                let states = site
                    .states
                    .iter()
                    .map(|s| (s.name.clone(), s.value, count(s.counter)))
                    .collect();
                let arcs = site
                    .arc
                    .iter()
                    .enumerate()
                    .filter(|&(_, c)| *c != u32::MAX)
                    .map(|(cell, &c)| (cell / n, cell % n, count(c)))
                    .collect();
                reports[site.scope as usize].fsms.push(FsmRow {
                    var: site.var.clone(),
                    width: site.width,
                    states,
                    arcs,
                });
            }
        }
        if let Some(t) = &cov.toggle {
            let end_time = self.time;
            for (sc, name, k) in &t.names {
                let k = *k as usize;
                let (b, w) = (t.bit0[k] as usize, t.width[k] as usize);
                let mut t1 = t.t1[b..b + w].to_vec();
                let mut tx = t.tx[b..b + w].to_vec();
                // Credit the final interval `[last_change, end_time)` (#1795).
                let word0 = t.word0[k] as usize;
                let words = w.div_ceil(64);
                for wi in 0..words {
                    let s = t.words[word0 + wi];
                    let prev_time = if s.at == u64::MAX { 0 } else { s.at };
                    let dt = end_time.saturating_sub(prev_time);
                    Toggle::add_time(&mut t1, &mut tx, wi * 64, s.v, s.x, dt);
                }
                reports[*sc as usize].toggles.push(ToggleRow {
                    name: name.clone(),
                    rise: t.rise[b..b + w].to_vec(),
                    fall: t.fall[b..b + w].to_vec(),
                    t1,
                    tx,
                });
            }
        }
        for r in reports.iter_mut() {
            r.normalize();
        }
        reports
    }

    /// The `code_coverage` member of the results file, and the `[COV]`
    /// summary lines.
    pub(super) fn code_coverage_json(&self) -> Option<String> {
        let cov = self.code_cov.as_ref()?;
        let kinds = cov.kinds;
        let reports = self.cov_report();
        let mut order: Vec<usize> = (0..cov.scopes.len()).collect();
        order.sort_by(|&a, &b| {
            (cov.scopes[a].kind, &cov.scopes[a].name)
                .cmp(&(cov.scopes[b].kind, &cov.scopes[b].name))
        });
        let mut total = Tallies::default();
        for r in &reports {
            for (t, x) in total.iter_mut().zip(r.tallies()) {
                t.add(x);
            }
        }
        let kind_names: Vec<&str> = KIND_NAMES
            .iter()
            .enumerate()
            .filter(|(i, _)| kinds & (1 << i) != 0)
            .map(|(_, n)| *n)
            .collect();
        let summary = |t: &Tallies| -> String {
            KIND_NAMES
                .iter()
                .enumerate()
                .filter(|(i, _)| kinds & (1 << i) != 0)
                .map(|(i, n)| format!("{} {}", n, t[i].text()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        chatter!("[COV] code coverage: {}", summary(&total));
        const SHOWN: usize = 50;
        for &i in order.iter().take(SHOWN) {
            let s = &cov.scopes[i];
            chatter!(
                "[COV]   {} ({}): {}",
                s.name,
                s.unit,
                summary(&reports[i].tallies())
            );
        }
        if order.len() > SHOWN {
            chatter!(
                "[COV]   ... {} more scopes in the results file",
                order.len() - SHOWN
            );
        }
        let mut json = String::new();
        json.push_str("  \"code_coverage\": {\n");
        json.push_str(&format!("    \"sim_time\": {},\n", self.time));
        json.push_str(&format!(
            "    \"kinds\": [{}],\n",
            kind_names
                .iter()
                .map(|k| format!("\"{}\"", k))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        for (i, n) in KIND_NAMES.iter().enumerate() {
            if kinds & (1 << i) != 0 {
                json.push_str(&format!("    \"{}\": {},\n", n, total[i].json()));
            }
        }
        json.push_str("    \"scopes\": [\n");
        for (j, &i) in order.iter().enumerate() {
            let s = &cov.scopes[i];
            json.push_str(&format!(
                "      {{\n        \"scope\": \"{}\",\n        \"design_unit\": \"{}\",\n        \"kind\": \"{}\",\n",
                json_escape(&s.name),
                json_escape(&s.unit),
                s.kind
            ));
            if let Some((file, line)) = &s.decl {
                json.push_str(&format!(
                    "        \"file\": \"{}\", \"line\": {},\n",
                    json_escape(file),
                    line
                ));
            }
            reports[i].json(kinds, "        ", &mut json);
            json.push_str(if j + 1 < order.len() {
                "      },\n"
            } else {
                "      }\n"
            });
        }
        json.push_str("    ],\n");
        // Design units: every instance of a module added together.
        let mut units: BTreeMap<String, (usize, Report)> = BTreeMap::new();
        for &i in &order {
            let s = &cov.scopes[i];
            let e = units
                .entry(s.unit.clone())
                .or_insert((0, Report::default()));
            e.0 += 1;
            e.1.merge(&reports[i]);
        }
        json.push_str("    \"design_units\": [\n");
        let n_units = units.len();
        for (j, (unit, (n, r))) in units.iter().enumerate() {
            json.push_str(&format!(
                "      {{\n        \"design_unit\": \"{}\",\n        \"instances\": {},\n",
                json_escape(unit),
                n
            ));
            r.json(kinds, "        ", &mut json);
            json.push_str(if j + 1 < n_units {
                "      },\n"
            } else {
                "      }\n"
            });
        }
        json.push_str("    ]\n  }");
        Some(json)
    }
}
