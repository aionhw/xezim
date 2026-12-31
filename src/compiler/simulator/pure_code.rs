//! Side-effect-free expressions compiled to bytecode once and kept.
//!
//! The booleans of a concurrent assertion's sequences (§16.7, the `Check`
//! edges of `SvaNfa`) are evaluated at every tick of the assertion's clock,
//! and the interpreter walked each one at each evaluation, resolving its
//! names and working out its widths again. Each boolean keeps its program
//! beside it (`PureCode`) and builds it the first time it is evaluated.
//! Timing-check conditions (§31.7) share the compiler set-up and the kept
//! program type.
//!
//! A boolean compiles only when it writes nothing and reads only variables
//! of the design and constants. A sequence's local variable (§16.10), a
//! sampled-value function (§16.9.3), an automatic variable, a class member,
//! a dynamic array, queue or associative array, a string, a real, a call
//! that does not inline, a system function other than the pure ones below,
//! an array of the packed memory arena, a signed literal with a sign in front
//! that `===` or `!==` compares with a wider operand not known to be signed
//! (the interpreter extends it by its sign, the compiler with zeros), a fill
//! literal that a cast, `$signed`, `$unsigned` or a replication gives its own
//! width (the compiler can still fill the operand beside it), a select with a
//! constant index out of the range, with an index wider than 32 bits, of a
//! variable whose declared range is not on file, or one whose declared width
//! or sign the compiler does not find, a name that does not denote the same
//! variable in the flat namespace as in the assertion's scope, or a name of
//! several parts that is not the path of a variable (`cb.d` of a clocking
//! block, `S::d` of a class, `vif.d` of a virtual interface, an enum method,
//! `sva_leaf_path`) leaves the boolean to the interpreter (`[PROF]
//! pure_refused` counts the booleans and their evaluations by reason). The
//! index of any other select is looked at before each run (`SelectCheck`):
//! when it has x or z bits or is out of the range (§11.5.1), the interpreter
//! evaluates the boolean at this tick, which counts under `index_value`. The
//! copy of a boolean that a property with a future sampled-value function
//! makes for one tick (`sva_fold_edge`) is evaluated once, so it is not
//! compiled; its evaluations count under `folded`. The first
//! `COND_AUDIT_EVALS` runs of a program also run the interpreter. A
//! disagreement leaves that boolean to the interpreter for good, prints
//! `[PURE-DIVERGE]` and counts in `audit_off` of `[PROF] pure_exprs`, so a
//! wrong program shows although the run goes on with the interpreter's value.
//! `XEZIM_PURE_VERIFY=1` checks every evaluation; `XEZIM_PURE_EXPRS=0`
//! compiles none of them; `XEZIM_PURE_SITES=1` names each refused boolean
//! and why.
//!
//! A program reads the signal table, where the tick of the assertion has
//! installed the Preponed samples (§16.5.1, `install_preponed`), so it reads
//! what the interpreter reads; the inline mirror, which still holds the live
//! values, is not read. It runs in a register window of its own above
//! the current one.

use super::bytecode::{BytecodeCompiler, CompiledBlock, Insn, RegId, SigId};
use super::*;
use crate::ast::Span;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use xezim_core::elaborate::interface_ports::resolve as resolve_interface_port;

/// One compiled expression: its instructions, how many registers they use
/// and the register that holds the value.
pub(super) struct PureProg {
    pub(super) insns: Box<[Insn]>,
    pub(super) num_regs: u32,
    pub(super) reg: RegId,
    /// The selects whose index has to be looked at before each run, each
    /// after those that its own base and index hold.
    selects: Box<[SelectCheck]>,
}

/// A select in a compiled boolean whose index is known at run time only.
/// Out of the range, or with x or z bits in the index, a program can read
/// another value than the interpreter: x where a 2-state variable gives 0,
/// one x bit for a whole row, or bits at an offset that wrapped in 32 bits.
/// So the program runs only when every index is in its range
/// (`indices_in_range`), and else the interpreter evaluates the boolean.
struct SelectCheck {
    index: SelectIndex,
    signed: bool,
    /// The lowest and the highest index that keep the select in the range.
    labels: (i64, i64),
}

/// The index of a `SelectCheck`: a variable by its signal, or the program
/// of any other expression.
enum SelectIndex {
    Signal(usize),
    Program(PureProg),
}

/// What a boolean rewritten for the compiler reads.
#[derive(Default)]
struct LeafReads {
    /// The cells its names denote, as (first id, count).
    cells: Vec<(usize, usize)>,
    /// Its selects with an index known at run time only.
    selects: Vec<SelectCheck>,
    /// The number of its fill literals (§5.7.1).
    fills: usize,
}

impl PureProg {
    /// The program of `block`, whose value ends in register `reg`.
    pub(super) fn new(block: CompiledBlock, reg: RegId) -> Self {
        Self {
            insns: block.instructions.into_boxed_slice(),
            num_regs: block.num_regs,
            reg,
            selects: Box::default(),
        }
    }
}

/// The program of one boolean of a concurrent assertion (an
/// `SvaEdge::Check`), built at its first evaluation. Neither serialized nor
/// copied: a restored checkpoint or a copied automaton builds it again.
#[derive(Default)]
pub(super) struct PureCode {
    /// `Err(why)` inside: the boolean stays with the interpreter, for the
    /// reason at index `why` of `PureStats::reasons`.
    prog: OnceLock<Result<PureProg, u8>>,
    /// Evaluations still checked against the interpreter.
    audits: AtomicU8,
    /// A check disagreed: the interpreter evaluates the boolean from now on.
    off: AtomicBool,
}

impl Clone for PureCode {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// The reasons with a fixed index in `PureStats::reasons`: a boolean copied
/// for one tick (`PureCode::folded`), a boolean the audit sent back to the
/// interpreter, any reason met when the table is full, and a select whose
/// index was unknown or out of the range (`SelectCheck`). All but `OTHER`
/// count evaluations but no refused boolean.
const FOLDED: u8 = 0;
const AUDIT_OFF: u8 = 1;
const OTHER: u8 = 2;
const INDEX_VALUE: u8 = 3;

impl PureCode {
    /// The code of a boolean that `sva_fold_edge` copied for one tick of a
    /// property with a future sampled-value function (§16.9.3): evaluated
    /// once, so it stays with the interpreter without being compiled. Its
    /// evaluations count under `folded`, and it is not a refused boolean.
    pub(super) fn folded() -> Self {
        Self {
            prog: OnceLock::from(Err(FOLDED)),
            ..Self::default()
        }
    }
}

impl std::fmt::Debug for PureCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PureCode")
    }
}

/// The counts behind `[PROF] pure_exprs` and `[PROF] pure_refused`.
pub(super) struct PureStats {
    /// Booleans compiled, booleans refused, evaluations through a program,
    /// evaluations through the interpreter, and booleans a check sent back
    /// to the interpreter (`audit_off`).
    counts: [u64; 5],
    /// The reasons a boolean stays with the interpreter, those with a fixed
    /// index (`FOLDED`) first and the others in the order first met:
    /// the name, the booleans refused for it and their evaluations through
    /// the interpreter. The evaluations add up to `counts[3]`.
    reasons: Vec<(&'static str, u64, u64)>,
}

impl Default for PureStats {
    fn default() -> Self {
        Self {
            counts: [0; 5],
            reasons: ["folded", "audit_off", "other", "index_value"]
                .map(|why| (why, 0, 0))
                .to_vec(),
        }
    }
}

impl PureStats {
    /// The index of the reason `why` in `reasons`, added at its first use;
    /// `OTHER` once the table holds 256 reasons.
    fn reason(&mut self, why: &'static str) -> u8 {
        let i = match self.reasons.iter().position(|r| r.0 == why) {
            Some(i) => i,
            None => {
                self.reasons.push((why, 0, 0));
                self.reasons.len() - 1
            }
        };
        u8::try_from(i).unwrap_or(OTHER)
    }
}

/// Whether the switch `name` is on: `default` when it is unset, off when
/// it is empty, `0`, `false` or `off`, and on for any other value.
fn env_flag(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => !matches!(v.as_str(), "" | "0" | "false" | "off"),
        Err(_) => default,
    }
}

/// `XEZIM_PURE_EXPRS` (default on): whether booleans are compiled at all.
fn pure_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| env_flag("XEZIM_PURE_EXPRS", true))
}

/// `XEZIM_PURE_VERIFY` (default off): whether every evaluation of a program
/// is checked against the interpreter, not only the first ones.
fn pure_verify() -> bool {
    static VERIFY: OnceLock<bool> = OnceLock::new();
    *VERIFY.get_or_init(|| env_flag("XEZIM_PURE_VERIFY", false))
}

/// `XEZIM_PURE_SITES` (default off): whether each refused boolean is named.
fn pure_sites() -> bool {
    static SITES: OnceLock<bool> = OnceLock::new();
    *SITES.get_or_init(|| env_flag("XEZIM_PURE_SITES", false))
}

/// A 1-bit `x` literal.
fn x_bit() -> Expression {
    Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: Some(1),
            signed: false,
            base: NumberBase::Binary,
            value: "x".to_string(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })),
        Span::dummy(),
    )
}

impl Simulator {
    /// A bytecode compiler for one standalone expression in the flat
    /// namespace: no scope hint, no interpreted parts, and calls only to
    /// functions that write nothing.
    pub(super) fn pure_compiler(&self) -> BytecodeCompiler<'_> {
        let mut compiler = BytecodeCompiler::new(
            &self.signal_name_to_id,
            &self.signal_signed,
            &self.signal_widths,
            &self.module.arrays,
            &self.widths,
        );
        compiler.set_unpacked_structs(&self.unpacked_struct_leaves);
        compiler.set_ast_fallback(false);
        compiler.set_pkg_enum_consts(&self.pkg_enum_consts);
        compiler.set_functions(&self.module.functions);
        compiler.set_deferred_callables(
            &self.module.deferred_function_bodies,
            &self.module.deferred_task_bodies,
            &self.module.packages,
        );
        compiler.set_params(&self.module.parameters);
        compiler.set_param_leaf_idx(self.param_leaf_index());
        compiler.set_cast_widths(&self.cast_widths);
        compiler.set_packed_struct_layouts(&self.packed_struct_layouts);
        compiler.set_packed_elem_widths(&self.module.packed_signal_elem_widths);
        compiler.set_typedefs(&self.module.typedefs, &self.module.typedef_elem_widths);
        compiler.set_typedef_types(&self.module.typedef_types);
        compiler.set_assoc_elem_widths(&self.module.assoc_elem_widths);
        compiler.set_assoc_arrays(&self.module.associative_arrays);
        compiler.set_packed_full_dims(&self.module.packed_full_dims);
        Self::set_pattern_type_tables(&self.module, &mut compiler);
        compiler.set_multi_dim_arrays(&self.multi_dim_array_names);
        compiler.set_arrays_2d(&self.module.arrays_2d);
        compiler.set_collection_denies(&self.module.dynamic_arrays, &self.module.queue_vars);
        compiler.set_array_first_id(&self.array_first_id);
        compiler.set_array_nd_first_id(&self.array_nd_first_id);
        compiler.set_string_signals(&self.module.string_signals);
        compiler.set_signal_real(&self.signal_real);
        compiler.top_module_name = Some(self.module.name.clone());
        compiler.require_read_only_calls();
        compiler
    }

    /// Run `prog` in a register window of its own and return its value.
    /// The program writes nothing: it reads the signal table and its own
    /// registers. The table holds the Preponed samples the tick installed,
    /// but the inline mirror of the native code (`signal_inline_bits`, kept
    /// with `XEZIM_JIT` or `XEZIM_INLINE_BITS=1`) still holds the live
    /// values, so the VM's mirror reads are off while the program runs.
    pub(super) fn run_pure_prog(&mut self, prog: &PureProg) -> Value {
        let frame = self.vm_regs.push_frame(prog.num_regs as usize);
        let mirror = std::mem::take(&mut self.soa_read_ok);
        self.exec_insns(&prog.insns);
        self.soa_read_ok = mirror;
        let v = self.vm_regs[prog.reg as usize].clone();
        self.vm_regs.pop_frame(frame);
        v
    }

    /// Whether every select of `prog` that needs a look at its index
    /// (`SelectCheck`) picks from its range now. The first that does not ends
    /// the look, so an index's own program meets no select out of its range.
    fn indices_in_range(&mut self, prog: &PureProg) -> bool {
        prog.selects.iter().all(|s| {
            let mut index = match &s.index {
                SelectIndex::Signal(id) => self.signal_table[*id].clone(),
                SelectIndex::Program(p) => self.run_pure_prog(p),
            };
            index.is_signed = s.signed;
            index
                .to_index()
                .is_some_and(|i| (s.labels.0..=s.labels.1).contains(&i))
        })
    }

    /// Whether the boolean `e` of a sequence's `Check` edge (§16.7) holds
    /// for a thread whose local variables are `env`: through the program in
    /// `code`, built at the first evaluation, when it has one, else
    /// through `sva_eval_env`.
    pub(super) fn sva_eval_leaf(
        &mut self,
        e: &Expression,
        code: &PureCode,
        env: &mut SvaEnv,
    ) -> bool {
        // `$sva_not(b)`, the negation the automaton builds: the program
        // computes `b`.
        let mut inner = e;
        let mut neg = false;
        while let ExprKind::SystemCall(call) = &inner.kind
            && call.name == "$sva_not"
            && call.args.len() == 1
        {
            inner = &call.args[0];
            neg = !neg;
        }
        let built = match code.prog.get() {
            Some(b) => b,
            None => {
                let b = self.build_sva_leaf(inner);
                code.audits.store(COND_AUDIT_EVALS, Relaxed);
                code.prog.get_or_init(|| b)
            }
        };
        let prog = match built {
            Ok(_) if code.off.load(Relaxed) => Err(AUDIT_OFF),
            Ok(p) if !self.indices_in_range(p) => Err(INDEX_VALUE),
            b => b.as_ref().map_err(|&why| why),
        };
        let prog = match prog {
            Ok(p) => p,
            Err(why) => {
                self.pure_stats.counts[3] += 1;
                if let Some(r) = self.pure_stats.reasons.get_mut(why as usize) {
                    r.2 += 1;
                }
                return self.sva_eval_env(e, env).is_true();
            }
        };
        self.pure_stats.counts[2] += 1;
        let mut held = self.run_pure_prog(prog).is_true();
        let audits = code.audits.load(Relaxed);
        if audits > 0 || pure_verify() {
            code.audits.store(audits.saturating_sub(1), Relaxed);
            let want = self.sva_eval_env(inner, env).is_true();
            if want != held {
                // A wrong program: always reported, so that the fallback to
                // the interpreter does not hide it.
                self.pure_stats.counts[4] += 1;
                eprintln!(
                    "[PURE-DIVERGE] sva_leaf site={:?} bytes={}..{} compiled={held} interpreted={want}",
                    self.active_sva_site, inner.span.start, inner.span.end
                );
                code.off.store(true, Relaxed);
                held = want;
            }
        }
        held != neg
    }

    /// The program for the boolean `e`, or why it stays with the
    /// interpreter: the index in `PureStats::reasons` of a reason of
    /// `compile_sva_leaf`, or of `disabled` with `XEZIM_PURE_EXPRS=0`.
    fn build_sva_leaf(&mut self, e: &Expression) -> Result<PureProg, u8> {
        let built = if pure_on() {
            self.compile_sva_leaf(e)
        } else {
            Err("disabled")
        };
        match built {
            Ok(prog) => {
                self.pure_stats.counts[0] += 1;
                Ok(prog)
            }
            Err(why) => {
                self.pure_stats.counts[1] += 1;
                let i = self.pure_stats.reason(why);
                if let Some(r) = self.pure_stats.reasons.get_mut(i as usize) {
                    r.1 += 1;
                }
                if pure_sites() {
                    eprintln!(
                        "[PURE] sva_leaf refused={why} site={:?} bytes={}..{} `{}`",
                        self.active_sva_site,
                        e.span.start,
                        e.span.end,
                        self.expr_snippet_in(e, None)
                    );
                }
                Err(i)
            }
        }
    }

    /// Compile `e`, a boolean of a concurrent assertion, under the rules in
    /// the module comment. Err: why it stays with the interpreter.
    pub(super) fn compile_sva_leaf(&mut self, e: &Expression) -> Result<PureProg, &'static str> {
        let mut flat = e.clone();
        let mut reads = LeafReads::default();
        self.sva_leaf_flat(&mut flat, &mut reads)?;
        let mut prog = self.compile_sva_flat(&flat, &reads.cells)?;
        prog.selects = reads.selects.into_boxed_slice();
        Ok(prog)
    }

    /// Compile `flat`, which `sva_leaf_flat` rewrote and whose names denote
    /// the cells `reads`. Err: why it stays with the interpreter.
    fn compile_sva_flat(
        &self,
        flat: &Expression,
        reads: &[(usize, usize)],
    ) -> Result<PureProg, &'static str> {
        let mut compiler = self.pure_compiler();
        let Some(reg) = compiler.compile_root_expr(flat) else {
            return Err(compiler.bail_reason.unwrap_or("not_compiled"));
        };
        let block = compiler.finish();
        for insn in &block.instructions {
            self.pure_insn_ok(insn, reads)?;
        }
        Ok(PureProg::new(block, reg))
    }

    /// Rewrite the boolean `e` for the bytecode compiler, which resolves
    /// names in the flat namespace: a signal marker (`SVA_SIG_MARKER`)
    /// becomes its signal's name, a name the assertion's scope resolves
    /// elsewhere becomes the name it resolves to, and `$isunknown(a)`
    /// becomes `(^a) === 1'bx` (§20.9: a reduction XOR is x exactly when an
    /// operand bit is x or z, §11.4.9). `reads` takes the cells the names
    /// denote and the selects to check. Err: why the boolean stays with the
    /// interpreter.
    fn sva_leaf_flat(
        &mut self,
        e: &mut Expression,
        reads: &mut LeafReads,
    ) -> Result<(), &'static str> {
        let span = e.span;
        let new = match &mut e.kind {
            ExprKind::Number(n) => {
                match **n {
                    NumberLiteral::Real(_) | NumberLiteral::Time(_) => return Err("real"),
                    NumberLiteral::UnbasedUnsized(_) => reads.fills += 1,
                    _ => {}
                }
                None
            }
            ExprKind::StringLiteral(_) => return Err("string"),
            ExprKind::Ident(h) => self.sva_leaf_name(h, &mut reads.cells)?,
            ExprKind::SystemCall(call) => match call.name.as_str() {
                SVA_SIG_MARKER => Some(self.sva_leaf_marker(&call.args, &mut reads.cells)?),
                "$isunknown" if call.args.len() == 1 => {
                    let mut a = call.args.pop().ok_or("system_call")?;
                    self.sva_leaf_flat(&mut a, reads)?;
                    Some(Expression::new(
                        ExprKind::Binary {
                            op: BinaryOp::CaseEq,
                            left: Box::new(Expression::new(
                                ExprKind::Unary {
                                    op: UnaryOp::BitXor,
                                    operand: Box::new(a),
                                },
                                span,
                            )),
                            right: Box::new(x_bit()),
                        },
                        span,
                    ))
                }
                "$signed" | "$unsigned" => {
                    if call.args.iter().any(Self::sva_leaf_is_fill) {
                        return Err("fill_literal");
                    }
                    for a in call.args.iter_mut() {
                        self.sva_leaf_flat(a, reads)?;
                    }
                    None
                }
                // The width or type of a cast is read by name.
                "$__xz_size_cast" | "$__xz_named_cast" | "$__xz_type_cast" => {
                    if call.args.iter().skip(1).any(Self::sva_leaf_is_fill) {
                        return Err("fill_literal");
                    }
                    for a in call.args.iter_mut().skip(1) {
                        self.sva_leaf_flat(a, reads)?;
                    }
                    None
                }
                "$past" | "$rose" | "$fell" | "$stable" | "$changed" | "$sampled" => {
                    return Err("sampled_value");
                }
                _ => return Err("system_call"),
            },
            ExprKind::Paren(x) => {
                self.sva_leaf_flat(x, reads)?;
                None
            }
            ExprKind::Unary { op, operand } => {
                if !matches!(
                    op,
                    UnaryOp::Plus
                        | UnaryOp::Minus
                        | UnaryOp::LogNot
                        | UnaryOp::BitNot
                        | UnaryOp::BitAnd
                        | UnaryOp::BitNand
                        | UnaryOp::BitOr
                        | UnaryOp::BitNor
                        | UnaryOp::BitXor
                        | UnaryOp::BitXnor
                ) {
                    return Err("operator");
                }
                self.sva_leaf_flat(operand, reads)?;
                None
            }
            ExprKind::Binary { op, left, right } => {
                use BinaryOp as B;
                if !matches!(
                    op,
                    B::Add
                        | B::Sub
                        | B::Mul
                        | B::Div
                        | B::Mod
                        | B::Power
                        | B::Eq
                        | B::Neq
                        | B::CaseEq
                        | B::CaseNeq
                        | B::WildcardEq
                        | B::WildcardNeq
                        | B::LogAnd
                        | B::LogOr
                        | B::LogImplies
                        | B::LogEquiv
                        | B::Lt
                        | B::Leq
                        | B::Gt
                        | B::Geq
                        | B::BitAnd
                        | B::BitOr
                        | B::BitXor
                        | B::BitXnor
                        | B::ShiftLeft
                        | B::ShiftRight
                        | B::ArithShiftLeft
                        | B::ArithShiftRight
                ) {
                    return Err("operator");
                }
                if matches!(op, B::CaseEq | B::CaseNeq)
                    && self.sva_leaf_literal_reads_apart(&**left, &**right)
                {
                    return Err("signed_literal");
                }
                self.sva_leaf_flat(left, reads)?;
                self.sva_leaf_flat(right, reads)?;
                None
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_leaf_flat(condition, reads)?;
                self.sva_leaf_flat(then_expr, reads)?;
                self.sva_leaf_flat(else_expr, reads)?;
                None
            }
            ExprKind::Concatenation(xs) => {
                for x in xs.iter_mut() {
                    self.sva_leaf_flat(x, reads)?;
                }
                None
            }
            ExprKind::Replication(r) => {
                if let [x] = r.exprs.as_slice()
                    && Self::sva_leaf_is_fill(x)
                {
                    return Err("fill_literal");
                }
                self.sva_leaf_flat(&mut r.count, reads)?;
                for x in r.exprs.iter_mut() {
                    self.sva_leaf_flat(x, reads)?;
                }
                None
            }
            ExprKind::Index { expr, index } => {
                if self.sva_leaf_is_package_constant(expr) {
                    return Err("scoped_name");
                }
                self.sva_leaf_flat(expr, reads)?;
                self.sva_leaf_index(index, reads)?;
                None
            }
            ExprKind::RangeSelect(r) => {
                if self.sva_leaf_is_package_constant(&r.expr) {
                    return Err("scoped_name");
                }
                self.sva_leaf_flat(&mut r.expr, reads)?;
                self.sva_leaf_index(&mut r.left, reads)?;
                self.sva_leaf_index(&mut r.right, reads)?;
                None
            }
            ExprKind::MemberAccess(m) => {
                self.sva_leaf_flat(&mut m.expr, reads)?;
                None
            }
            _ => return Err("shape"),
        };
        if let Some(mut x) = new {
            x.span = span;
            *e = x;
        }
        self.sva_leaf_select(e, reads)
    }

    /// `sva_leaf_flat` for the index or a bound of a select, which is
    /// self-determined (§11.6.1): a fill literal there can have one bit in
    /// the interpreter and more in a program (`a['1]`, `a[~'0]`,
    /// `a['1 + 1'b1]`), so one anywhere in `e` leaves the select to the
    /// interpreter.
    fn sva_leaf_index(
        &mut self,
        e: &mut Expression,
        reads: &mut LeafReads,
    ) -> Result<(), &'static str> {
        let fills = reads.fills;
        self.sva_leaf_flat(e, reads)?;
        if reads.fills == fills {
            Ok(())
        } else {
            Err("fill_literal")
        }
    }

    /// Whether the interpreter and a compiled program read `left === right`
    /// or `left !== right` differently. The interpreter keeps a literal with
    /// a sign in front (`expr_is_negative_literal`) signed and extends its
    /// number by the number's sign, where §11.8.2 makes the comparison
    /// unsigned when the other operand is, and the compiler extends it with
    /// zeros. They differ when the number (under any parentheses) is signed,
    /// its top bit is not 0, and the other operand is wider and not known to
    /// be signed. An operand of unknown width counts as wider.
    fn sva_leaf_literal_reads_apart(&mut self, left: &Expression, right: &Expression) -> bool {
        for (lit, other) in [(left, right), (right, left)] {
            if !Self::expr_is_negative_literal(lit) {
                continue;
            }
            let mut n = lit;
            while let ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } = &n.kind {
                n = x;
            }
            let ExprKind::Number(num) = &n.kind else {
                continue;
            };
            if !matches!(**num, NumberLiteral::Integer { signed: true, .. }) {
                continue;
            }
            let v = self.eval_number(num);
            if v.width == 0 || v.get_bit(v.width as usize - 1) == LogicBit::Zero {
                continue;
            }
            if self.expression_signed_hint(other) == Some(true) {
                continue;
            }
            if self.lrm_self_width(other).is_none_or(|w| w > v.width) {
                return true;
            }
        }
        false
    }

    /// Whether the value of `e` can be a fill (§5.7.1), which takes the width
    /// of the operand beside it: an unbased unsized literal, under any
    /// parentheses, `+`, `-` and `~`, or an arithmetic or bitwise operator or
    /// a `?:` of two such operands, or a shift of one. A cast, a sign
    /// conversion and a replication give their operand its own width
    /// (§6.24.1, §11.4.12, §11.6.1): the interpreter ends the fill there, and
    /// a compiled program can keep it (`bit'('1)`, `{1{'1}}`).
    fn sva_leaf_is_fill(e: &Expression) -> bool {
        use BinaryOp as B;
        match &e.kind {
            ExprKind::Number(n) => matches!(**n, NumberLiteral::UnbasedUnsized(_)),
            ExprKind::Paren(x)
            | ExprKind::Unary {
                op: UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitNot,
                operand: x,
            }
            | ExprKind::Binary {
                op: B::ShiftLeft | B::ShiftRight | B::ArithShiftLeft | B::ArithShiftRight,
                left: x,
                ..
            } => Self::sva_leaf_is_fill(x),
            ExprKind::Binary {
                op:
                    B::Add
                    | B::Sub
                    | B::Mul
                    | B::Div
                    | B::Mod
                    | B::Power
                    | B::BitAnd
                    | B::BitOr
                    | B::BitXor
                    | B::BitXnor,
                left: x,
                right: y,
            }
            | ExprKind::Conditional {
                then_expr: x,
                else_expr: y,
                ..
            } => Self::sva_leaf_is_fill(x) && Self::sva_leaf_is_fill(y),
            _ => false,
        }
    }

    /// Check `e`, flattened, when it is a select (§11.5.1). A constant index
    /// has to be in the declared range; any other is looked at before each run
    /// (`SelectCheck`) and has 32 bits at most: with a wider one, a program
    /// reads another label of a range that goes below 0. Err: why the select
    /// stays with the interpreter.
    fn sva_leaf_select(&self, e: &Expression, reads: &mut LeafReads) -> Result<(), &'static str> {
        let index = match &e.kind {
            ExprKind::Index { index, .. } => index,
            ExprKind::RangeSelect(r) => &r.left,
            _ => return Ok(()),
        };
        let mut compiler = self.pure_compiler();
        let labels = compiler.select_labels(e)?;
        if let Some(i) = compiler.fold_select_i64(index) {
            let inside = (labels.0..=labels.1).contains(&i);
            return inside.then_some(()).ok_or("index_range");
        }
        if !(1..=32).contains(&compiler.lrm_self_width(index)) {
            return Err("index_width");
        }
        let signed = compiler.expr_signedness(index).ok_or("index_sign")?;
        let signal = match &index.kind {
            ExprKind::Ident(h) => {
                let name = Self::resolve_hier_name_static(h, &self.module);
                self.signal_name_to_id.get(name.as_str()).copied()
            }
            _ => None,
        };
        let index = match signal {
            Some(id) => SelectIndex::Signal(id),
            None => SelectIndex::Program(self.compile_sva_flat(index, &reads.cells)?),
        };
        reads.selects.push(SelectCheck {
            index,
            signed,
            labels,
        });
        Ok(())
    }

    /// The name a one-argument `SVA_SIG_MARKER` reads. Err: the marker
    /// stands for a local variable or a kept operand (more arguments), or
    /// its cell is a real or not a variable of the flat namespace.
    fn sva_leaf_marker(
        &self,
        args: &[Expression],
        reads: &mut Vec<(usize, usize)>,
    ) -> Result<Expression, &'static str> {
        // A local variable (two arguments, §16.10) or an operand kept for a
        // later tick (three).
        if args.len() != 1 {
            return Err("sequence_local");
        }
        let id = Self::sva_signal_marker_id(args).ok_or("marker")?;
        if id >= self.signal_table.len() {
            return Err("marker");
        }
        self.pure_sig_ok(id)?;
        let name: &str = self.id_to_name.get(id).ok_or("marker")?;
        if self.signal_name_to_id.get(name) != Some(&id) {
            return Err("marker");
        }
        reads.push((id, 1));
        Ok(super::vpi_model::ident_expr(name))
    }

    /// §26.3: the name that a program reads for the constant or enumeration
    /// label `pkg::NAME`. An imported name has this form too where several
    /// packages declare it. None for a real or a string, and for any other
    /// name.
    fn sva_package_constant(&self, h: &HierarchicalIdentifier) -> Option<String> {
        let key = self.package_constant_name(h)?;
        let string = self.string_signals.contains(h.path[1].name.name.as_str());
        let real = self.module.parameters.get(key.as_str())?.is_real;
        (!string && !real).then_some(key)
    }

    /// Whether `e` names a constant of a package with its package: a select of
    /// one stays with the interpreter.
    fn sva_leaf_is_package_constant(&self, e: &Expression) -> bool {
        matches!(&e.kind, ExprKind::Ident(h) if self.sva_package_constant(h).is_some())
    }

    /// Check the name `h`, and give the flat name to read instead when the
    /// assertion's scope resolves it elsewhere than the flat namespace does.
    fn sva_leaf_name(
        &self,
        h: &HierarchicalIdentifier,
        reads: &mut Vec<(usize, usize)>,
    ) -> Result<Option<Expression>, &'static str> {
        if h.root.is_some() {
            return Err("rooted_name");
        }
        // A constant select of a segment is part of the flat name; any
        // other select reads more names.
        let selects = h.path.iter().any(|seg| !seg.selects.is_empty());
        if h.path
            .iter()
            .any(|seg| seg.selects.iter().any(|x| Self::try_const_u64(x).is_none()))
        {
            return Err("name_select");
        }
        if let Some(key) = self.sva_package_constant(h) {
            return Ok(Some(super::vpi_model::ident_expr(&key)));
        }
        let name = self.resolve_hier_name(h);
        let name = name.as_ref();
        self.sva_leaf_path(h, name)?;
        if self.scope_is_lost(h, name) {
            return Err("scoped_name");
        }
        if self.string_signals.contains(name) {
            return Err("string");
        }
        if self.has_dynamic_array(name)
            || self.has_assoc_entry(name)
            || self.module.queue_vars.contains(name)
        {
            return Err("dynamic_array");
        }
        let cells = match self.signal_name_to_id.get(name) {
            Some(&id) => Some((id, 1)),
            None => self
                .array_first_id
                .get(name)
                .map(|&(id, lo, hi)| (id, (hi - lo + 1).max(1) as usize)),
        };
        let flat = Self::resolve_hier_name_static(h, &self.module);
        let (id, n) = match cells {
            Some(c) => c,
            None if self.module.parameters.contains_key(name)
                || self.pkg_enum_consts.contains_key(name) =>
            {
                return if flat == name {
                    Ok(None)
                } else {
                    Err("scoped_name")
                };
            }
            // A member of a packed structure variable (§7.2.1): the program
            // reads the variable and selects the member's bits.
            None => match self.packed_leaf_of_hier(name) {
                Some((base, ..)) if self.ref_alias_base_value(&base).is_none() => {
                    let id = *self
                        .signal_name_to_id
                        .get(base.as_str())
                        .ok_or("not_a_variable")?;
                    (id, 1)
                }
                _ => {
                    if pure_sites() {
                        eprintln!("[PURE] sva_leaf not_a_variable name={name} flat={flat}");
                    }
                    return Err("not_a_variable");
                }
            },
        };
        self.pure_sig_ok(id)?;
        reads.push((id, n));
        if flat == name {
            Ok(None)
        } else if selects || name.contains('\\') {
            if pure_sites() {
                eprintln!("[PURE] sva_leaf scoped_name name={name} flat={flat}");
            }
            Err("scoped_name")
        } else {
            Ok(Some(super::vpi_model::ident_expr(name)))
        }
    }

    /// Err when the interpreter does not read the name `h` from the variable
    /// `name`, which `resolve_hier_name` gives for it. That search drops the
    /// first parts of a name it does not find, so where the module has a
    /// variable `d` of its own, `cb.d`, `vif.d` and `S::d` come out as `d`;
    /// the interpreter tries those meanings before the search. Err
    /// `clocking_variable` when the first parts name a clocking block, whose
    /// last sample is read (§14.4). Err `other_name` when `name` is not the
    /// path that `h` writes, as the scopes around the assertion see it
    /// (§23.8). A package or the top module in front of a path, a modport in
    /// it (§25.5) and the instance an interface port stands for (§25.3) make
    /// no other variable of it. A signal behind a virtual interface (§25.9)
    /// is another variable even while the interface has the binding of its
    /// declaration, since an assignment can change that.
    fn sva_leaf_path(&self, h: &HierarchicalIdentifier, name: &str) -> Result<(), &'static str> {
        if h.path.len() < 2 {
            return Ok(());
        }
        if !self.clocking_meta.is_empty() {
            let scoped = self.clocking_scoped_read_segs(h);
            let segs = Self::clocking_segs(h, &scoped);
            if (1..segs.len()).any(|n| self.resolve_clocking_key(&segs[..n]).is_some()) {
                return Err("clocking_variable");
            }
        }
        let path = Self::resolve_hier_name_static(h, &self.module);
        if path == name {
            return Ok(());
        }
        let path = self.strip_modport_segments(&path).unwrap_or(path);
        let scope = self.activation_scope.borrow();
        let hint = self.name_resolve_hint.borrow();
        let scopes = [scope.as_deref(), hint.as_deref()];
        // `path` in one of the scopes around the assertion.
        let seen =
            name.strip_suffix(path.as_str())
                .is_some_and(|front| match front.strip_suffix('.') {
                    Some(outer) => scopes.iter().flatten().any(|s| {
                        s.strip_prefix(outer)
                            .is_some_and(|inner| inner.is_empty() || inner.starts_with('.'))
                    }),
                    None => front.is_empty(),
                });
        let port = |path: &str| {
            let aliases = &self.module.interface_port_aliases;
            resolve_interface_port(path, aliases, &self.module.name) == name
        };
        let same = seen
            || port(&path)
            || scopes
                .iter()
                .flatten()
                .any(|s| port(&format!("{s}.{path}")))
            || path.split_once('.').is_some_and(|(head, rest)| {
                (head == self.module.name && (name == rest || port(rest)))
                    || (self.module.packages.contains(head)
                        && (name == rest || name == format!("{head}::{rest}")))
            });
        same.then_some(()).ok_or("other_name")
    }

    /// Err when `insn` reads something the module comment keeps with the
    /// interpreter, a signal none of the boolean's names denote (`reads`),
    /// or is no instruction a pure expression needs.
    fn pure_insn_ok(&self, insn: &Insn, reads: &[(usize, usize)]) -> Result<(), &'static str> {
        use Insn as I;
        let named = |s: SigId| -> Result<(), &'static str> {
            let s = s as usize;
            self.pure_sig_ok(s)?;
            if reads
                .iter()
                .any(|&(first, n)| (first..first + n).contains(&s))
            {
                Ok(())
            } else {
                Err("unnamed_load")
            }
        };
        match insn {
            I::LoadConst(_, v) if v.is_real => Err("real"),
            I::LoadSignal(_, s)
            | I::LoadSignalSigned(_, s)
            | I::LoadSignalBit(_, s, _)
            | I::BranchIfSignalFalse(s, ..) => named(*s),
            I::LoadSignalRange(d) => named(d.signal_id),
            I::LoadSignalRangeDyn(d) => named(d.signal_id),
            // The array must be one the boolean's names denote, like a
            // scalar load: its first cell is the first of an entry of `reads`.
            I::LoadArrayElem(d) => {
                let first = match &*d.array {
                    super::bytecode::ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                    super::bytecode::ArrayOperand::Named(name) => {
                        self.array_first_id.get(name.as_str()).map(|t| t.0)
                    }
                };
                match first {
                    Some(f) if reads.iter().any(|&(r, _)| r == f) => Ok(()),
                    _ => Err("unnamed_load"),
                }
            }
            I::LoadConst(..)
            | I::Resize(..)
            | I::Add(..)
            | I::Sub(..)
            | I::Mul(..)
            | I::Div(..)
            | I::Mod(..)
            | I::Pow(..)
            | I::BitAnd(..)
            | I::BitOr(..)
            | I::BitXor(..)
            | I::BitXnor(..)
            | I::LogAnd(..)
            | I::LogOr(..)
            | I::Eq(..)
            | I::Neq(..)
            | I::CaseEq(..)
            | I::CasezEq(..)
            | I::CasexEq(..)
            | I::Lt(..)
            | I::Leq(..)
            | I::Gt(..)
            | I::Geq(..)
            | I::Shl(..)
            | I::Shr(..)
            | I::AShr(..)
            | I::BitNot(..)
            | I::LogNot(..)
            | I::Negate(..)
            | I::ReduceAnd(..)
            | I::ReduceOr(..)
            | I::ReduceXor(..)
            | I::BitSelect(..)
            | I::BitSelectConst(..)
            | I::RangeSelect(..)
            | I::RangeSelectW(..)
            | I::RangeSelectConst(..)
            | I::Concat(..)
            | I::Replicate(..)
            | I::Select(..)
            | I::Move(..)
            | I::MoveResize(..)
            | I::SetSigned(..)
            | I::ClearSigned(..)
            | I::DropXz(..)
            | I::BinOpConst(..)
            | I::BinOpConstAdd2(..)
            | I::BranchIfFalse(..)
            | I::BranchUnlessZero(..)
            | I::CmpBranch(..)
            | I::CmpBranchConst(..)
            | I::Jump(..)
            | I::Nop => Ok(()),
            I::LoadProcessLocal(..)
            | I::LoadStaticLocal(..)
            | I::LoadMethodStatic(..)
            | I::MethodStaticUnset(..) => Err("automatic_variable"),
            I::LoadClassMember(..)
            | I::LoadClassStatic(..)
            | I::CallMethod(..)
            | I::CallScopedMethod(..)
            | I::CallStaticScoped(..)
            | I::ConstructObject(..)
            | I::ShallowCopy(..) => Err("class_member"),
            I::LoadCollElem(..)
            | I::LoadDynElem(..)
            | I::CallCollMethod(..)
            | I::QueuePop(..)
            | I::ForeachKeys(..)
            | I::ForeachNext(..)
            | I::RetCollection(..) => Err("dynamic_array"),
            I::StrOp(..) | I::Format(..) => Err("string"),
            I::RealToInt(..) | I::RealMath(..) => Err("real"),
            I::CallFreeFunction(..) => Err("call"),
            I::StmtFallback(..) | I::EvalExprFallback(..) => Err("interpreted_part"),
            _ => Err("other_insn"),
        }
    }

    /// Ok when signal `s` is an integral cell of the signal table, the only
    /// cells a program reads. Err("real") for a real, Err("arena_array") for
    /// a cell of the packed memory arena, and Err("not_a_variable") for an
    /// id outside both.
    fn pure_sig_ok(&self, s: usize) -> Result<(), &'static str> {
        match self.signal_real.get(s) {
            Some(false) => Ok(()),
            Some(true) => Err("real"),
            None if super::packed_mem::is_packed_id(s) => Err("arena_array"),
            None => Err("not_a_variable"),
        }
    }

    /// The `[PROF] pure_exprs` and `[PROF] pure_refused` lines.
    pub(super) fn pure_stats_lines(&self) -> Vec<String> {
        let c = self.pure_stats.counts;
        let mut out = vec![format!(
            "[PROF] pure_exprs sva_leaf compiled={} refused={} evals_compiled={} evals_interpreted={} audit_off={}",
            c[0], c[1], c[2], c[3], c[4]
        )];
        // One line per reason met, by name: the booleans refused for it and
        // their evaluations (`folded` and `audit_off` count no refused
        // boolean).
        let mut met: Vec<&(&str, u64, u64)> = self
            .pure_stats
            .reasons
            .iter()
            .filter(|r| r.1 > 0 || r.2 > 0)
            .collect();
        met.sort_unstable_by_key(|r| r.0);
        for (why, n, evals) in met {
            out.push(format!(
                "[PROF] pure_refused sva_leaf {why}={n} evals={evals}"
            ));
        }
        out
    }
}
