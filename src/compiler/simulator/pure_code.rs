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
//! The operand and the `$past` gate of each sampled-value function
//! (§16.9.3) are evaluated at every tick of their clock to fill its history,
//! and are compiled under the same rules (kind `sampled_operand`, with
//! counts of its own; `sva_leaf` is the booleans). Their programs read the
//! Preponed samples the tick installs, in the clocking assertion's scope,
//! and the check against the interpreter compares the whole value (width,
//! sign and x and z bits), since the sample is kept. A sampled-value
//! function inside an operand (`$stable($past(x))`) is read off its own
//! watch's history, as in a boolean. A function whose clock
//! no concurrent assertion gives (a clocking argument, a procedure) stays
//! with the interpreter as `no_site`.
//!
//! A boolean compiles only when it writes nothing and reads only variables
//! of the design, constants and sampled-value functions (§16.9.3), whose
//! values are read off their watches' histories before the program runs
//! and handed to it as inputs. A sequence's local variable (§16.10), a
//! `$sampled` call or a `$past` whose number of ticks is not a number, an
//! automatic variable, a class member, a dynamic array, queue or
//! associative array, a string, a real, a call that does not inline, a
//! system function other than the pure ones below, an array of the packed
//! memory arena, a signed literal with a sign in front that `===` or `!==`
//! compares with a wider operand not known to be signed (the interpreter
//! extends it by its sign, the compiler with zeros), a fill literal that a cast, `$signed`,
//! `$unsigned` or a replication gives its own width (the compiler can still
//! fill the operand beside it), a select with a constant index out of the
//! range, with an index wider than 32 bits, of a variable whose declared
//! range is not on file, or one whose declared width or sign the compiler
//! does not find, a name that does not denote the same variable in the flat
//! namespace as in the assertion's scope, or a name of several parts that is
//! not the path of a variable (`cb.d` of a clocking block, `S::d` of a class,
//! `vif.d` of a virtual interface, an enum method, `sva_leaf_path`) leaves
//! the boolean to the interpreter (`[PROF] pure_refused` counts the booleans
//! and their evaluations by reason). The index of any other select is looked
//! at before each run (`SelectCheck`): when it has x or z bits or is out of
//! the range (§11.5.1), the interpreter evaluates the boolean at this tick,
//! which counts under `index_value`. So does a boolean, under `gate_changed`,
//! whose `$past` has another gate than its watch holds now: the uses of a
//! named property in one scope share a watch, and each evaluation of the call
//! gives it that use's gate. The watch's gate stays with the interpreter from
//! its first change on. A `$past` whose watch samples another use's operand
//! stays there altogether (`other_operand`). So does a boolean with a
//! function whose operand can have an effect when it is evaluated, such as a
//! call (`sampled_value`, `operand_has_effect`): the interpreter evaluates
//! that operand at some ticks, and a program at none. A program takes the
//! width and the sign of a `$past` from the text of its operand. Its value
//! has those of the sample; where they differ (`{cb.s.hi, 1'b1}`: the width
//! of `cb.s.hi` is not on file), the interpreter evaluates the boolean at
//! this tick, which counts under `sampled_type`. Where a function needs the
//! current value of an operand that is no plain variable and has no sample at
//! this tick (a clock of its own, a closed gate) or reads `triggered`
//! (§16.13.6), or the boolean is evaluated for another assertion than it was
//! compiled for, the interpreter evaluates it, which counts under
//! `no_sample`. The copy of a boolean that a
//! property with a future sampled-value function makes for one tick
//! (`sva_fold_edge`) is evaluated once, so it is not compiled; its
//! evaluations count under `folded`. The first `COND_AUDIT_EVALS` runs of a
//! program also run the interpreter. A disagreement leaves that boolean to
//! the interpreter for good, prints `[PURE-DIVERGE]` and counts in
//! `audit_off` of `[PROF] pure_exprs`, so a wrong program shows although the
//! run goes on with the interpreter's value.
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
use crate::elaborate::for_each_sub_expr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use xezim_core::elaborate::interface_ports::resolve as resolve_interface_port;

/// One compiled expression: its instructions, how many registers they use
/// and the register that holds the value.
pub(super) struct PureProg {
    pub(super) insns: Box<[Insn]>,
    pub(super) num_regs: u32,
    pub(super) reg: RegId,
    /// The sampled-value functions the expression reads, whose values are
    /// put in their registers before it runs.
    inputs: Box<[SampledInput]>,
    /// The concurrent assertion the inputs' watches belong to.
    input_site: Option<usize>,
    /// The selects whose index has to be looked at before each run, each
    /// after those that its own base and index hold.
    selects: Box<[SelectCheck]>,
}

/// A select in a compiled boolean whose index is known at run time only.
/// Out of the range, or with x or z bits in the index, a program can read
/// another value than the interpreter: x where a 2-state variable gives 0,
/// one x bit for a whole row, or bits at an offset that wrapped in 32 bits.
/// So the program runs only when every index is in its range
/// (`run_in_range`), and else the interpreter evaluates the boolean.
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
struct LeafReads<'a> {
    /// The cells its names denote, as (first id, count).
    cells: Vec<(usize, usize)>,
    /// The sampled-value functions, by the number in their names.
    inputs: &'a [SampledInput],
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
            inputs: Box::default(),
            input_site: None,
            selects: Box::default(),
        }
    }
}

/// The name of the `k`th sampled-value function in a boolean rewritten for
/// the compiler (`sva_sampled_inputs`) is this prefix and `k`: a register
/// the program reads, not a signal.
const SAMPLED_INPUT: &str = "__xz_sv_in";

/// The name of `e` if it calls a sampled-value function that has a watch
/// (§16.9.3).
fn sampled_fn(e: &Expression) -> Option<&'static str> {
    const FNS: [&str; 5] = ["$past", "$rose", "$fell", "$stable", "$changed"];
    match &e.kind {
        ExprKind::SystemCall(call) => FNS.into_iter().find(|f| *f == call.name),
        _ => None,
    }
}

/// A sampled-value function that a compiled boolean reads (§16.9.3). Its
/// value comes from the history its watch keeps, as the interpreter
/// computes it (`sampled_fn_via_watch`), and is put in a register before
/// the program runs.
pub(super) struct SampledInput {
    /// `$past`, `$rose`, `$fell`, `$stable` or `$changed`.
    name: &'static str,
    widx: usize,
    /// The operand the watch's samples are read with.
    operand: Expression,
    /// `$past`'s number of ticks.
    n: usize,
    /// `$past`'s width as its operand's text gives it, and its value's
    /// before the history reaches back `n` ticks with no default kept.
    width: u32,
    /// Whether `$past` is signed (its operand's sign, §16.9.3), also as the
    /// text gives it. A sample can have another width or sign
    /// (`SAMPLED_TYPE`).
    signed: bool,
    /// The `$past` calls in the call, itself included: each one's watch and
    /// gate. The interpreter evaluates those in the operand too, at a tick
    /// where the watch has no sample (`sampled_cur_and_past`), and gives
    /// their watches these gates.
    gates: Vec<(usize, Option<Expression>)>,
}

impl SampledInput {
    /// Its value's width and sign (§16.9.3): `$past` has its operand's, the
    /// others give one unsigned bit.
    fn width_and_sign(&self) -> (u32, bool) {
        if self.name == "$past" {
            (self.width, self.signed)
        } else {
            (1, false)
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
/// interpreter, any reason met when the table is full, a select whose
/// index was unknown or out of the range (`SelectCheck`), a `$past` gate
/// that another use of the same `$past` changed (`set_past_gate`), a
/// `$past` whose value has another width or sign than the program was built
/// for, and a sampled-value function whose value is not on file
/// (`sampled_input_value`). All but `OTHER` count evaluations but no refused
/// boolean.
const FOLDED: u8 = 0;
const AUDIT_OFF: u8 = 1;
const OTHER: u8 = 2;
const INDEX_VALUE: u8 = 3;
const GATE_CHANGED: u8 = 4;
const SAMPLED_TYPE: u8 = 5;
const NO_SAMPLE: u8 = 6;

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

    /// The gate this is the code of has changed: if it was built, the
    /// interpreter evaluates the watch's gate from now on, and its
    /// evaluations count under `gate_changed`.
    pub(super) fn gate_changed(&mut self) {
        if self.prog.get().is_some() {
            self.prog = OnceLock::from(Err(GATE_CHANGED));
        }
    }
}

impl std::fmt::Debug for PureCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PureCode")
    }
}

/// The kinds of compiled expression, each with counts of its own: the
/// booleans of a concurrent assertion's sequences, and the operands and
/// `$past` gates of sampled-value functions (§16.9.3), evaluated at each
/// tick of their clock.
#[derive(Clone, Copy)]
pub(super) enum PureKind {
    SvaLeaf,
    SampledOperand,
}

impl PureKind {
    /// The kind's name in the `[PROF]` and `[PURE]` lines.
    fn label(self) -> &'static str {
        match self {
            PureKind::SvaLeaf => "sva_leaf",
            PureKind::SampledOperand => "sampled_operand",
        }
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
            reasons: [
                "folded",
                "audit_off",
                "other",
                "index_value",
                "gate_changed",
                "sampled_type",
                "no_sample",
            ]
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

    /// Run `prog` in a register window of its own, with `inputs` in the
    /// first registers, and return its value.
    /// The program writes nothing: it reads the signal table and its own
    /// registers. The table holds the Preponed samples the tick installed,
    /// but the inline mirror of the native code (`signal_inline_bits`, kept
    /// with `XEZIM_JIT` or `XEZIM_INLINE_BITS=1`) still holds the live
    /// values, so the VM's mirror reads are off while the program runs.
    fn run_pure_prog(&mut self, prog: &PureProg, inputs: &[Value]) -> Value {
        let frame = self.vm_regs.push_frame(prog.num_regs as usize);
        for (k, v) in inputs.iter().enumerate() {
            self.vm_regs[k] = v.clone();
        }
        let mirror = std::mem::take(&mut self.soa_read_ok);
        self.exec_insns(&prog.insns);
        self.soa_read_ok = mirror;
        let v = self.vm_regs[prog.reg as usize].clone();
        self.vm_regs.pop_frame(frame);
        v
    }

    /// The value of the sampled-value function `i` now, read off its
    /// watch's history as `sampled_fn_via_watch` and the interpreter's
    /// sampled-value functions read it, without evaluating anything. None
    /// when the current value of the operand is needed and not on file
    /// (`sampled_cur`), or for another assertion than `site`, whose watch may
    /// differ. `$past` of an earlier tick does not need the current value:
    /// the interpreter evaluates the operand for it at a tick with no sample,
    /// but an operand where that matters is not read here
    /// (`operand_has_effect`).
    fn sampled_input_value(&self, i: &SampledInput, site: Option<usize>) -> Option<Value> {
        if self.active_sva_site != site {
            return None;
        }
        if i.name == "$past" && i.n > 0 {
            return Some(self.sampled_past(i.widx, i.n).unwrap_or_else(|| {
                let mut x = Value::new(i.width);
                x.is_signed = i.signed;
                x
            }));
        }
        let cur = self.sampled_cur(i.widx, &i.operand)?;
        if i.name == "$past" {
            return Some(cur);
        }
        let prev = self.sampled_past(i.widx, 1);
        Some(if Self::sampled_change_fn(i.name, &cur, prev.as_ref()) {
            Value::ones(1)
        } else {
            Value::zero(1)
        })
    }

    /// Whether watch `widx` keeps the history of `operand`. The uses of a
    /// named property in one scope share a watch, which samples the first
    /// one's operand; its samples have that operand's width and sign, and the
    /// interpreter goes by those.
    fn watch_has_operand(&self, widx: usize, operand: &Expression) -> bool {
        let cells = self.whole_array_cells(operand);
        let operand = cells.as_ref().map_or(operand, |(e, _)| e);
        let kept = &self.sampled_watches[widx].expr;
        // The first comparison takes one operand for another of the same
        // text; the second knows every kind of expression.
        let bytes = |e: &Expression| {
            bincode::serde::encode_to_vec(e, xezim_core::xez_bincode_config()).ok()
        };
        Self::exprs_structurally_eq(kept, operand)
            || bytes(kept).is_some_and(|k| Some(k) == bytes(operand))
    }

    /// Whether evaluating the operand of a sampled-value function can do more
    /// than give its value, so that it matters where the interpreter does it:
    /// at a tick with no sample, to find the operand's width (`$past(x) + 1`),
    /// or the first time, when it makes the watch of a function in a `with`
    /// clause or in a subroutine's body, whose history starts there. A call,
    /// an increment, an assignment, a name that is not known to read data
    /// (`reads_data`) and every kind of expression not listed here count. An
    /// operand that compiles has none, as a program writes nothing.
    fn operand_has_effect(&mut self, operand: &Expression) -> bool {
        let mut effect = false;
        // The parts of the names, which are judged as a whole: `u[1].cb` and
        // `u[1]` of `u[1].cb.d`.
        let mut parts: Vec<*const Expression> = Vec::new();
        for_each_sub_expr(operand, &mut |x| {
            let part = parts.contains(&std::ptr::from_ref(x));
            match &x.kind {
                ExprKind::MemberAccess(m) => parts.push(&*m.expr),
                ExprKind::Index { expr, .. } if part => parts.push(&**expr),
                _ => {}
            }
            effect |= match &x.kind {
                ExprKind::Ident(_) | ExprKind::MemberAccess(_) if part => false,
                ExprKind::Number(_)
                | ExprKind::StringLiteral(_)
                | ExprKind::TypeLiteral(_)
                | ExprKind::Null
                | ExprKind::Empty
                | ExprKind::Paren(_)
                | ExprKind::Conditional { .. }
                | ExprKind::Concatenation(_)
                | ExprKind::Replication(_)
                | ExprKind::Inside(_)
                | ExprKind::Index { .. }
                | ExprKind::RangeSelect(_)
                | ExprKind::Range(..) => false,
                ExprKind::Unary { op, .. } => matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PreDecr | UnaryOp::PostIncr | UnaryOp::PostDecr
                ),
                ExprKind::Binary { op, .. } => *op == BinaryOp::Assign,
                ExprKind::Ident(_) | ExprKind::MemberAccess(_) => !self.reads_data(x),
                ExprKind::SystemCall(c) => {
                    sampled_fn(x).is_none()
                        && !matches!(
                            c.name.as_str(),
                            SVA_SIG_MARKER
                                | SEQ_ENDPOINT_MARKER
                                | "$isunknown"
                                | "$countbits"
                                | "$countones"
                                | "$onehot"
                                | "$onehot0"
                                | "$bits"
                                | "$clog2"
                                | "$signed"
                                | "$unsigned"
                                | "$__xz_size_cast"
                                | "$__xz_named_cast"
                                | "$__xz_type_cast"
                        )
                }
                _ => true,
            };
        });
        effect && self.compile_sva_leaf_sampled(operand).is_err()
    }

    /// Whether the name or member access `e` reads data and nothing else: a
    /// variable, a net, a constant, a clocking block's variable, a class's
    /// static property (§8.9), or what `type_has_data` finds in one. Any other name can call a function or a
    /// method without parentheses (§13.5.5), or read a property through a null
    /// handle, which ends the simulation.
    fn reads_data(&self, e: &Expression) -> bool {
        /// The path of `e`, whose names keep their selects.
        fn path_of(e: &Expression) -> Option<HierarchicalIdentifier> {
            match &e.kind {
                ExprKind::Ident(h) => Some((**h).clone()),
                ExprKind::MemberAccess(m) => {
                    let mut h = path_of(&m.expr)?;
                    h.path.push(HierPathSegment {
                        name: m.member.clone(),
                        selects: Vec::new(),
                        scoped: m.scoped,
                    });
                    Some(h)
                }
                ExprKind::Index { expr, index } => {
                    let mut h = path_of(expr)?;
                    h.path.last_mut()?.selects.push((**index).clone());
                    Some(h)
                }
                _ => None,
            }
        }
        if let ExprKind::Ident(h) = &e.kind {
            // Registration does not look for functions in a name's selects.
            let mut sampled = false;
            for s in h.path.iter().flat_map(|seg| &seg.selects) {
                for_each_sub_expr(s, &mut |x| sampled |= sampled_fn(x).is_some());
            }
            if sampled {
                return false;
            }
            match self.sva_leaf_name(h, &mut Vec::new()) {
                Err("name_select" | "rooted_name" | "other_name" | "not_a_variable") => {}
                _ => return true,
            }
        }
        let Some(mut h) = path_of(e) else {
            return false;
        };
        let names: Vec<String> = h.path.iter().map(|s| s.name.name.clone()).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        if let [class, prop, rest @ ..] = &names[..]
            && self.module.classes.contains_key(*class)
            && let Some((_, cd)) = self.prop_owners(class).get(*prop)
            && cd.static_properties.contains(*prop)
        {
            let dt = cd.property_types.get(*prop);
            return rest.is_empty() || dt.is_some_and(|dt| self.type_has_data(dt, rest));
        }
        while !h.path.is_empty() {
            // A clocking block's variable is its last sample (§14.4).
            if self.sva_leaf_path(&h, "") == Err("clocking_variable") {
                return true;
            }
            h.path.last_mut().unwrap().selects.clear();
            h.cached_resolved_name = crate::ast::cache::NameCache::new();
            let name = self.resolve_hier_name(&h);
            // A name through an interface port (§25.3) has a root as well.
            if (h.root.is_none() || h.path.len() > 1)
                && self.sva_leaf_path(&h, &name).is_ok()
                && let Some(dt) = self.module.var_decl_types.get(name.as_ref())
            {
                return self.type_has_data(dt, &names[h.path.len()..]);
            }
            h.path.pop();
        }
        false
    }

    /// Whether the names `path` lead from a variable of type `dt` to data
    /// alone: through members of structures and, behind a virtual interface,
    /// to a variable that every instance of the interface has (§25.9). A
    /// handle's members are not followed.
    fn type_has_data(&self, dt: &DataType, path: &[&str]) -> bool {
        let Some((first, rest)) = path.split_first() else {
            return true;
        };
        if let DataType::Interface { name: iface, .. } = self.typedef_chain_scoped(dt) {
            let instances = self.module.instances.iter();
            let mut instances = instances.filter(|i| i.def_name == iface.name).peekable();
            return instances.peek().is_some()
                && instances.all(|i| {
                    let full = format!("{}.{}", i.path, path.join("."));
                    let full = self.strip_modport_segments(&full).unwrap_or(full);
                    self.signal_name_to_id.contains_key(&full)
                        || self.module.var_decl_types.contains_key(&full)
                        || self.packed_leaf_of_hier(&full).is_some()
                });
        }
        let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
            return false;
        };
        su.members
            .iter()
            .find(|m| m.declarators.iter().any(|d| d.name.name == **first))
            .is_some_and(|m| self.type_has_data(&m.data_type, rest))
    }

    /// The `$past` calls in the sampled-value call `call`, itself included,
    /// as `SampledInput::gates` keeps them.
    fn past_gates(&mut self, call: &Expression) -> Vec<(usize, Option<Expression>)> {
        let mut calls = Vec::new();
        Self::walk_operands(call, &mut |e| {
            if let ExprKind::SystemCall(c) = &e.kind
                && c.name == "$past"
            {
                calls.push((e.clone(), c.args.clone()));
            }
        });
        calls
            .iter()
            .filter_map(|(e, args)| {
                let (widx, _) = self.sampled_watch_index(e, args, 1)?;
                Some((widx, Self::past_gate(args).cloned()))
            })
            .collect()
    }

    /// Replace each sampled-value function in the boolean `e` by the name
    /// of an input (`SAMPLED_INPUT`), in `$signed` or `$unsigned` for
    /// `$past` as its operand's sign gives, and add it to `out`. Its watch
    /// is looked up as the interpreter looks it up at each evaluation. Err:
    /// a `$past` of a fill literal, whose number of ticks is not a number or
    /// whose history is another operand's, or a function with no clock to
    /// sample on or whose operand can have an effect when it is evaluated
    /// (`operand_has_effect`).
    fn sva_sampled_inputs(
        &mut self,
        e: &mut Expression,
        out: &mut Vec<SampledInput>,
    ) -> Result<(), &'static str> {
        if let Some(name) = sampled_fn(e) {
            let call = e.clone();
            let ExprKind::SystemCall(c) = &call.kind else {
                return Err("sampled_value");
            };
            let args = c.args.clone();
            // `$past` of a fill keeps the fill (§5.7.1).
            if name == "$past" && args.first().is_some_and(Self::sva_leaf_is_fill) {
                return Err("fill_literal");
            }
            let n = match args
                .get(1)
                .filter(|a| name == "$past" && !matches!(a.kind, ExprKind::Null | ExprKind::Empty))
            {
                None => 1,
                Some(a) if matches!(a.kind, ExprKind::Number(_)) => {
                    self.eval_expr(a).to_u64().unwrap_or(1) as usize
                }
                Some(_) => return Err("sampled_value"),
            };
            let (widx, operand) = self
                .sampled_watch_index(&call, &args, n)
                .ok_or("sampled_value")?;
            if name == "$past" && !self.watch_has_operand(widx, &args[0]) {
                return Err("other_operand");
            }
            if self.sampled_watches[widx].sig_id.is_none()
                && args.first().is_some_and(|a| self.operand_has_effect(a))
            {
                return Err("sampled_value");
            }
            let gates = self.past_gates(&call);
            let width = args
                .first()
                .map(|a| self.infer_width(a))
                .unwrap_or(1)
                .max(1);
            let signed = name == "$past" && self.expression_signed_hint(&call) == Some(true);
            let mut input = super::vpi_model::ident_expr(&format!("{SAMPLED_INPUT}{}", out.len()));
            if name == "$past" {
                input = Expression::new(
                    ExprKind::SystemCall(Box::new(SystemCallData {
                        name: if signed { "$signed" } else { "$unsigned" }.to_string(),
                        args: vec![input],
                    })),
                    e.span,
                );
            }
            input.span = e.span;
            out.push(SampledInput {
                name,
                widx,
                operand,
                n,
                width,
                signed,
                gates,
            });
            *e = input;
            return Ok(());
        }
        match &mut e.kind {
            ExprKind::Paren(x) => self.sva_sampled_inputs(x, out)?,
            ExprKind::Unary { operand, .. } => self.sva_sampled_inputs(operand, out)?,
            ExprKind::Binary { left, right, .. } => {
                self.sva_sampled_inputs(left, out)?;
                self.sva_sampled_inputs(right, out)?;
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_sampled_inputs(condition, out)?;
                self.sva_sampled_inputs(then_expr, out)?;
                self.sva_sampled_inputs(else_expr, out)?;
            }
            ExprKind::Concatenation(xs) => {
                for x in xs.iter_mut() {
                    self.sva_sampled_inputs(x, out)?;
                }
            }
            ExprKind::Replication(r) => {
                self.sva_sampled_inputs(&mut r.count, out)?;
                for x in r.exprs.iter_mut() {
                    self.sva_sampled_inputs(x, out)?;
                }
            }
            ExprKind::Index { expr, index } => {
                self.sva_sampled_inputs(expr, out)?;
                self.sva_sampled_inputs(index, out)?;
            }
            ExprKind::RangeSelect(r) => {
                self.sva_sampled_inputs(&mut r.expr, out)?;
                self.sva_sampled_inputs(&mut r.left, out)?;
                self.sva_sampled_inputs(&mut r.right, out)?;
            }
            ExprKind::MemberAccess(m) => self.sva_sampled_inputs(&mut m.expr, out)?,
            ExprKind::SystemCall(call) => {
                for a in call.args.iter_mut() {
                    self.sva_sampled_inputs(a, out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Compile the boolean `e` (`compile_sva_leaf`) with its sampled-value
    /// functions read as inputs (`sva_sampled_inputs`).
    fn compile_sva_leaf_sampled(&mut self, e: &Expression) -> Result<PureProg, &'static str> {
        let mut flat = e.clone();
        let mut inputs = Vec::new();
        self.sva_sampled_inputs(&mut flat, &mut inputs)?;
        let mut prog = self.compile_sva_leaf(&flat, &inputs)?;
        if !inputs.is_empty() {
            prog.inputs = inputs.into_boxed_slice();
            prog.input_site = self.active_sva_site;
        }
        Ok(prog)
    }

    /// The value of `prog` now, or why the interpreter has to evaluate the
    /// expression (an index in `PureStats::reasons`): a select's index has x
    /// or z bits or is out of the range (`SelectCheck`), a `$past` has a
    /// value of another width or sign than its register, a sampled-value
    /// function needs its operand evaluated (`sampled_input_value`), or the
    /// watch of a `$past`, one inside another's operand included, has the
    /// gate of another use of the property it is written in.
    /// The interpreter then gives the watch this `$past`'s gate, but only if
    /// it gets to the call (`a && $past(b, 1, g)`). The first such select
    /// ends the look, so an index's own program meets no select out of its
    /// range.
    fn run_in_range(&mut self, prog: &PureProg) -> Result<Value, u8> {
        for (w, gate) in prog.inputs.iter().flat_map(|i| &i.gates) {
            if !Self::same_past_gate(self.sampled_watches[*w].gate.as_ref(), gate.as_ref()) {
                return Err(GATE_CHANGED);
            }
        }
        let inputs = prog.inputs.iter();
        let inputs = inputs.map(|i| self.sampled_input_value(i, prog.input_site));
        let Some(inputs) = inputs.collect::<Option<Vec<Value>>>() else {
            return Err(NO_SAMPLE);
        };
        let mut past = prog.inputs.iter().zip(&inputs);
        if past.any(|(i, v)| i.name == "$past" && (v.width, v.is_signed) != (i.width, i.signed)) {
            return Err(SAMPLED_TYPE);
        }
        let in_range = prog.selects.iter().all(|s| {
            let mut index = match &s.index {
                SelectIndex::Signal(id) => self.signal_table[*id].clone(),
                SelectIndex::Program(p) => self.run_pure_prog(p, &inputs),
            };
            index.is_signed = s.signed;
            index
                .to_index()
                .is_some_and(|i| (s.labels.0..=s.labels.1).contains(&i))
        });
        if !in_range {
            return Err(INDEX_VALUE);
        }
        Ok(self.run_pure_prog(prog, &inputs))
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
        let v = match built {
            Ok(_) if code.off.load(Relaxed) => Err(AUDIT_OFF),
            Ok(p) => self.run_in_range(p),
            Err(why) => Err(*why),
        };
        let v = match v {
            Ok(v) => v,
            Err(why) => {
                self.pure_stats.counts[3] += 1;
                if let Some(r) = self.pure_stats.reasons.get_mut(why as usize) {
                    r.2 += 1;
                }
                return self.sva_eval_env(e, env).is_true();
            }
        };
        self.pure_stats.counts[2] += 1;
        let mut held = v.is_true();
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
        self.build_pure(PureKind::SvaLeaf, e, None)
    }

    /// The counts of `kind`.
    fn pure_stats_of(&mut self, kind: PureKind) -> &mut PureStats {
        match kind {
            PureKind::SvaLeaf => &mut self.pure_stats,
            PureKind::SampledOperand => &mut self.pure_stats_op,
        }
    }

    /// The program for `e`, an expression of `kind`, or why it stays with
    /// the interpreter (an index in the kind's `PureStats::reasons`):
    /// `refuse` when the caller has a reason, `disabled` with
    /// `XEZIM_PURE_EXPRS=0`, else a reason of `compile_sva_leaf`.
    fn build_pure(
        &mut self,
        kind: PureKind,
        e: &Expression,
        refuse: Option<&'static str>,
    ) -> Result<PureProg, u8> {
        let built = match refuse {
            Some(why) => Err(why),
            None if !pure_on() => Err("disabled"),
            None => self.compile_sva_leaf_sampled(e),
        };
        match built {
            Ok(prog) => {
                self.pure_stats_of(kind).counts[0] += 1;
                Ok(prog)
            }
            Err(why) => {
                let stats = self.pure_stats_of(kind);
                stats.counts[1] += 1;
                let i = stats.reason(why);
                if let Some(r) = stats.reasons.get_mut(i as usize) {
                    r.1 += 1;
                }
                if pure_sites() {
                    eprintln!(
                        "[PURE] {} refused={why} site={:?} bytes={}..{} `{}`",
                        kind.label(),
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

    /// §16.9.3: the value at this tick of the operand (`gate` false) or of
    /// the `$past` gate (`gate` true) of sampled watch `i`, which
    /// `tick_sampled_watches` evaluates with the Preponed samples in the
    /// signal table and the clocking assertion's scope active. Through the
    /// watch's program when it has one, built at the first tick, else
    /// through the interpreter. A watch whose clock no concurrent assertion
    /// gives (a clocking argument, a sampled-value call in a procedure)
    /// stays with the interpreter: its names are not resolved in an
    /// assertion's scope.
    pub(super) fn watch_sample(&mut self, i: usize, gate: bool) -> Value {
        let code = {
            let w = &mut self.sampled_watches[i];
            if gate {
                std::mem::take(&mut w.gate_code)
            } else {
                std::mem::take(&mut w.op_code)
            }
        };
        let v = self.watch_sample_with(i, gate, &code);
        let w = &mut self.sampled_watches[i];
        if gate {
            w.gate_code = code;
        } else {
            w.op_code = code;
        }
        v
    }

    /// The operand or the gate of sampled watch `i`.
    fn watch_expr(&self, i: usize, gate: bool) -> Expression {
        let w = &self.sampled_watches[i];
        match &w.gate {
            Some(g) if gate => g.clone(),
            _ => w.expr.clone(),
        }
    }

    /// The value now of the operand of sampled watch `i`, or of its `$past`
    /// gate with `gate`, through its program in `code`, which is built at the
    /// first call. The interpreter evaluates the expression instead when it
    /// was refused (`no_site` for a watch no concurrent assertion clocks), when
    /// a check turned its program off, and at a tick whose values the program
    /// can't take (`run_in_range`); each such evaluation counts under its
    /// reason. The first runs of a program, or all with
    /// `XEZIM_PURE_VERIFY=1`, are checked against the interpreter: a gate by
    /// its truth, an operand by its whole value. A difference prints
    /// `[PURE-DIVERGE]`, turns the program off and gives the interpreter's
    /// value.
    fn watch_sample_with(&mut self, i: usize, gate: bool, code: &PureCode) -> Value {
        let built = match code.prog.get() {
            Some(b) => b,
            None => {
                let e = self.watch_expr(i, gate);
                let refuse = self.sampled_watches[i].site.is_none().then_some("no_site");
                let b = self.build_pure(PureKind::SampledOperand, &e, refuse);
                code.audits.store(COND_AUDIT_EVALS, Relaxed);
                code.prog.get_or_init(|| b)
            }
        };
        let v = match built {
            Ok(_) if code.off.load(Relaxed) => Err(AUDIT_OFF),
            Ok(p) => self.run_in_range(p),
            Err(why) => Err(*why),
        };
        let mut v = match v {
            Ok(v) => v,
            Err(why) => {
                self.pure_stats_op.counts[3] += 1;
                if let Some(r) = self.pure_stats_op.reasons.get_mut(why as usize) {
                    r.2 += 1;
                }
                let e = self.watch_expr(i, gate);
                return self.eval_expr(&e);
            }
        };
        self.pure_stats_op.counts[2] += 1;
        let audits = code.audits.load(Relaxed);
        if audits > 0 || pure_verify() {
            code.audits.store(audits.saturating_sub(1), Relaxed);
            let e = self.watch_expr(i, gate);
            let want = self.eval_expr(&e);
            // A gate counts by its truth; an operand's sample is kept, so
            // its width, sign and x/z bits must agree too.
            let same = if gate {
                want.is_true() == v.is_true()
            } else {
                want == v
            };
            if !same {
                self.pure_stats_op.counts[4] += 1;
                eprintln!(
                    "[PURE-DIVERGE] sampled_operand watch={i} gate={gate} bytes={}..{} compiled={v:?} interpreted={want:?}",
                    e.span.start, e.span.end
                );
                code.off.store(true, Relaxed);
                v = want;
            }
        }
        v
    }

    /// Compile `e`, a boolean of a concurrent assertion, under the rules in
    /// the module comment, with `inputs`, whose names `e` reads, bound to
    /// registers of their own. Err: why it stays with the interpreter.
    fn compile_sva_leaf(
        &mut self,
        e: &Expression,
        inputs: &[SampledInput],
    ) -> Result<PureProg, &'static str> {
        let mut flat = e.clone();
        let mut reads = LeafReads {
            cells: Vec::new(),
            inputs,
            selects: Vec::new(),
            fills: 0,
        };
        self.sva_leaf_flat(&mut flat, &mut reads)?;
        let mut prog = self.compile_sva_flat(&flat, &reads.cells, inputs)?;
        prog.selects = reads.selects.into_boxed_slice();
        Ok(prog)
    }

    /// Bind the `inputs`, each with its own width and sign, to the first
    /// registers of `compiler`: input `k` is register `k` of every program.
    /// A compiler that is only asked about an expression needs them too, or
    /// it takes an input for one bit.
    fn bind_sampled_inputs(compiler: &mut BytecodeCompiler<'_>, inputs: &[SampledInput]) {
        for (k, i) in inputs.iter().enumerate() {
            let (width, signed) = i.width_and_sign();
            let reg = compiler.bind_input(&format!("{SAMPLED_INPUT}{k}"), width, signed);
            debug_assert_eq!(reg as usize, k);
        }
    }

    /// Compile `flat`, which `sva_leaf_flat` rewrote and whose names denote
    /// the cells `reads` and the `inputs`. Err: why it stays with the
    /// interpreter.
    fn compile_sva_flat(
        &self,
        flat: &Expression,
        reads: &[(usize, usize)],
        inputs: &[SampledInput],
    ) -> Result<PureProg, &'static str> {
        let mut compiler = self.pure_compiler();
        Self::bind_sampled_inputs(&mut compiler, inputs);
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
        reads: &mut LeafReads<'_>,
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
            // A sampled-value function's value (`sva_sampled_inputs`).
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && h.path[0].name.name.starts_with(SAMPLED_INPUT) =>
            {
                None
            }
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
        reads: &mut LeafReads<'_>,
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
    fn sva_leaf_select(
        &self,
        e: &Expression,
        reads: &mut LeafReads<'_>,
    ) -> Result<(), &'static str> {
        let index = match &e.kind {
            ExprKind::Index { index, .. } => index,
            ExprKind::RangeSelect(r) => &r.left,
            _ => return Ok(()),
        };
        let mut compiler = self.pure_compiler();
        Self::bind_sampled_inputs(&mut compiler, reads.inputs);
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
            None => {
                SelectIndex::Program(self.compile_sva_flat(index, &reads.cells, reads.inputs)?)
            }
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

    /// Whether the first part of `h` is a function of the assertion's scope or
    /// of one around it that is nearer than the variable `name`, which
    /// `resolve_hier_name` gives for `h` (§23.9). That search does not look
    /// for functions, and a call may have no parentheses (§13.5.5).
    fn names_function(&self, h: &HierarchicalIdentifier, name: &str) -> bool {
        let first = h.path[0].name.name.as_str();
        let (active, hint) = (
            self.activation_scope.borrow(),
            self.name_resolve_hint.borrow(),
        );
        let mut scope = active.as_deref().or(hint.as_deref()).unwrap_or("");
        loop {
            let flat = match scope {
                "" => first.to_string(),
                _ => format!("{scope}.{first}"),
            };
            if name
                .strip_prefix(&flat)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
            {
                return false;
            }
            if self.module.functions.contains_key(&flat) {
                return true;
            }
            if scope.is_empty() {
                return false;
            }
            scope = scope.rsplit_once('.').map_or("", |(outer, _)| outer);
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
        if self.names_function(h, name) {
            return Err("other_name");
        }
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
        let mut out = Vec::new();
        for (kind, stats) in [
            (PureKind::SvaLeaf, &self.pure_stats),
            (PureKind::SampledOperand, &self.pure_stats_op),
        ] {
            let label = kind.label();
            let c = stats.counts;
            out.push(format!(
                "[PROF] pure_exprs {label} compiled={} refused={} evals_compiled={} evals_interpreted={} audit_off={}",
                c[0], c[1], c[2], c[3], c[4]
            ));
            // One line per reason met, by name: the expressions refused for
            // it and their evaluations (`folded` and `audit_off` count no
            // refused expression).
            let mut met: Vec<&(&str, u64, u64)> = stats
                .reasons
                .iter()
                .filter(|r| r.1 > 0 || r.2 > 0)
                .collect();
            met.sort_unstable_by_key(|r| r.0);
            for (why, n, evals) in met {
                out.push(format!(
                    "[PROF] pure_refused {label} {why}={n} evals={evals}"
                ));
            }
        }
        out
    }
}
