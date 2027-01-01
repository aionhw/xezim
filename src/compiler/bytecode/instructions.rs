//! Bytecode instructions, operands, and instruction stream relocation.
use super::*;

/// Class-member operand for `LoadClassMember` / `StoreClassMember`: carries
/// the field name plus an optional static `ClassLayout` slot hint (`u16::MAX`
/// when unknown) for O(1) indexed access into `ClassInstance::fields`.
///
/// `lexical_class` resolves a SHADOWED field against a fixed lexical (method
/// declaring) class at runtime: a bare `m` inside a `base` method reads the
/// copy `base` declares (`properties["base::m"]` when the object's leaf class
/// also declares `m`, else the bare `"m"`) — the `shadowed_prop_key_in` rule
/// the interpreter applies, which a compile-time-fixed key cannot express
/// because the object's runtime leaf class varies.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ClassMemberRef {
    pub field: Box<str>,
    pub slot_hint: u16,
    /// When set, resolve `field` as a possibly-shadowed member of a method
    /// declared in `lexical_class` at runtime before reading/writing, instead
    /// of reading/writing the exact `field` key. `None` keeps the old exact-
    /// key behaviour.
    pub lexical_class: Option<Box<str>>,
    /// When set, `field` names an UNPACKED-STRUCT instance-property member
    /// cell (`p.<member>`) of declared width `agg_width`. The runtime then
    /// reads/writes that unslotted cell with the aggregate member semantics
    /// (`get_unslotted_prop` / `fit_member_cell`) instead of the plain
    /// slotted class-property path, matching the interpreter's
    /// `ClassAggRef::Unpacked` read/write byte-for-byte. `None` keeps the
    /// existing class-property behaviour.
    pub agg_width: Option<u32>,
    /// The member's declared signedness (§6.11.3), stamped on the stored
    /// cell with `agg_width`: the right-hand side's own signedness must
    /// not leak into an unsigned member (`bit [3:0] a = -1` reads 15).
    pub agg_signed: bool,
}

impl ClassMemberRef {
    #[inline]
    pub fn new(field: impl Into<Box<str>>, slot_hint: u16) -> Self {
        Self {
            field: field.into(),
            slot_hint,
            lexical_class: None,
            agg_width: None,
            agg_signed: false,
        }
    }

    #[inline]
    pub fn lexical(
        field: impl Into<Box<str>>,
        slot_hint: u16,
        lexical_class: impl Into<Box<str>>,
    ) -> Self {
        Self {
            field: field.into(),
            slot_hint,
            lexical_class: Some(lexical_class.into()),
            agg_width: None,
            agg_signed: false,
        }
    }

    /// An unpacked-struct instance-property member cell (`<prop>.<member>`)
    /// of declared width `w` and signedness `signed`: the runtime reads and
    /// writes that unslotted cell with aggregate-member semantics
    /// (`agg_width = Some(w)`).
    #[inline]
    pub fn struct_cell(field: impl Into<Box<str>>, w: u32, signed: bool) -> Self {
        Self {
            field: field.into(),
            slot_hint: u16::MAX,
            lexical_class: None,
            agg_width: Some(w),
            agg_signed: signed,
        }
    }
}

/// Which binary operator an [`Insn::BinOpConst`] applies to its register
/// operand and its embedded constant.
///
/// Deliberately tiny and closed: one fused variant covering the three
/// constant-fed ALU ops the census actually shows (`Add`, `Eq`, `CaseEq`)
/// keeps the `Insn` enum — and the ~25 analysis sites that match on it — with
/// a single new case to reason about instead of three.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AddC2 {
    pub d1: RegId,
    pub s1: RegId,
    pub k1: Value,
    pub d2: RegId,
    pub s2: RegId,
    pub k2: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CmpKind {
    Eq,
    Neq,
    CaseEq,
    Lt,
    Leq,
    Gt,
    Geq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum BinOpConstKind {
    /// `dst = src + K` — same `Value` semantics as [`Insn::Add`].
    Add = 0,
    /// `dst = (src == K)` — same `Value` semantics as [`Insn::Eq`].
    Eq = 1,
    /// `dst = (src === K)` — same `Value` semantics as [`Insn::CaseEq`].
    CaseEq = 2,
    /// `dst = src ^ K` — same `Value` semantics as [`Insn::BitXor`].
    Xor = 3,
    /// `dst = src & K` — same `Value` semantics as [`Insn::BitAnd`].
    And = 4,
    /// `dst = src | K` — same `Value` semantics as [`Insn::BitOr`].
    Or = 5,
    /// `dst = src * K` — same `Value` semantics as [`Insn::Mul`].
    Mul = 6,
    /// `dst = src - K` — same `Value` semantics as [`Insn::Sub`].
    Sub = 7,
}

impl BinOpConstKind {
    /// Number of kinds; sizes the static fusion-count array.
    pub const COUNT: usize = 8;
}

/// Bytecode instruction set. Stack-free, register-based design.
/// Each instruction specifies source and destination registers explicitly,
/// enabling the VM to iterate a flat Vec<Insn> with predictable memory access.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CaseJumpData {
    /// Arm entry pc per selector value; holes hold `default`.
    pub table: Vec<u32>,
    /// Target when the selector has x/z bits or is outside the table.
    pub default: u32,
}

/// One parsed piece of a `$sformatf` template — literal text or a single
/// `%` conversion. Parsed ONCE at compile time; `Insn::Format` fills it from
/// register Values with the same value-level cores the AST formatter uses,
/// so the output is byte-identical for the supported specs.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum FmtSeg {
    Lit(String),
    /// `width`: None = spec's default width, Some(0) = minimal (`%0d`),
    /// Some(n) = explicit field width. `zero`: the width was written with
    /// a leading zero (`%06d`); for `%d` the padding is zeros only under
    /// `--relax-format-zero-pad` (§21.2.1.2/.3 space-pads by default),
    /// for `%s`/`%c` it is zeros either way.
    /// `str_valued` applies to `%s` only: render the packed bytes as text
    /// (string variable/literal) rather than the §21.2.1.3 packed-operand
    /// byte dump.
    Spec {
        scoped_clock: Option<(i32, u32)>,
        spec: char,
        width: Option<u32>,
        left: bool,
        zero: bool,
        str_valued: bool,
    },
    /// §21.2.1.2 `%e`/`%f`/`%g` (and their capitals, `spec` as written),
    /// with the `+` flag and a precision: the AST formatter's real arm.
    /// Admitted only where a template asks for real specs
    /// (`parse_format_template_with`).
    Real {
        spec: char,
        width: Option<u32>,
        left: bool,
        zero: bool,
        plus: bool,
        precision: Option<u32>,
    },
    /// §21.2.1.7: %m consumes no value and reads the executing scope.
    Scope,
}

/// Payload of `Insn::FormatWrite`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FormatWriteData {
    /// The file descriptor or multichannel descriptor operand.
    pub fd: Option<RegId>,
    /// The literal template, filled from the argument registers.
    pub fmt: FormatData,
    /// `$fdisplay` (a newline after the text) rather than `$fwrite`.
    pub newline: bool,
}

/// Native string operation. Semantics mirror the AST interpreter's
/// implementations byte-for-byte (§6.16); each op reads its operands from
/// registers and writes a fresh Value to the destination — the two mutator
/// shapes (PutC, the *toa family) return the MODIFIED string and the
/// compiler emits the store-back separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StrOpKind {
    Len,      // [s]        -> 32-bit byte count
    GetC,     // [s, i]     -> 8-bit byte, 0 out of range
    Substr,   // [s, a, b]  -> inclusive byte slice, "" out of range
    ToUpper,  // [s]
    ToLower,  // [s]
    Compare,  // [a, b]     -> signed 32 strcmp difference
    ICompare, // [a, b]     -> case-folded strcmp
    AToI,     // [s]        -> longest radix-10 prefix
    AToHex,   // [s]
    AToOct,   // [s]
    AToBin,   // [s]
    Concat,   // [parts...] -> joined bytes (§11.4.12 string concat)
    PutC,     // [s, i, c]  -> s with byte i replaced (unchanged if OOB/NUL)
    IToA,     // [v]        -> signed decimal text
    HexToA,   // [v]
    OctToA,   // [v]
    BinToA,   // [v]
    /// Unsigned byte ordering for relational operators (§6.16 Table 6-9).
    Order,
    /// [v] -> the operand converted to a `string` value: its bytes with
    /// every NUL removed (§6.16 — `string'(24'hab0063)` is 2 characters,
    /// not 3). Appended last so cached bytecode keeps its variant indices.
    ToStr,
    /// [s, i] -> 8-bit signed byte at index `i`, 0 if `i` has X/Z or is out of range (§6.16.3).
    Index,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FormatData {
    pub segs: Vec<FmtSeg>,
    pub args: Vec<RegId>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CaseMaskJumpData {
    /// Contiguous selector bit window `[lo, lo+width)` in which every
    /// pattern is fully defined; the dispatch index is those bits.
    pub lo: u32,
    pub width: u32,
    /// Bucket-chain entry pc per window value (`1 << width` entries).
    pub table: Vec<u32>,
    /// Full sequential compare chain, taken when the selector's window has
    /// any x/z bit (a wildcard selector can match several buckets).
    pub xz_path: u32,
    /// When true (`unique`/`unique0`), take `xz_path` if ANY bit of the
    /// selector has x/z, not only the window bits, because a `z` outside the
    /// window could match multiple patterns in the same bucket.
    pub check_all_xz: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum QualKind {
    Unique,
    Unique0,
    Priority,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QualViolationData {
    pub qual: QualKind,
    pub is_case: bool,
    pub overlap: bool,
    pub span: crate::ast::Span,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QualCheckData {
    pub regs: Vec<RegId>,
    pub has_default: bool,
    pub is_case: bool,
    pub qual: QualKind,
    pub span: crate::ast::Span,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CaseLutData {
    pub dest: RegId,
    pub base: RegId,
    pub table: Vec<Value>,
    pub default: Value,
}
impl CaseLutData {
    #[inline]
    pub fn boxed(dest: RegId, base: RegId, table: Vec<Value>, default: Value) -> Box<Self> {
        Box::new(Self { dest, base, table, default })
    }
}

/// How a register-backed local is typed, for handing it to the AST
/// interpreter (`FbLocal`). Only shapes whose interpreter view is fully
/// described by the `Value` itself are listed: a plain integral vector with
/// a `[N-1:0]` range (or none), a real, a string. Anything else — structs,
/// enums, unresolved aliases, multi-dimensional or offset ranges — has metadata the
/// interpreter keeps by NAME, which a compiled local never registered, so a
/// fallback that names one is refused and the enclosing unit stays on the
/// interpreter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LocalKind {
    /// Integral, declared width and signedness (§6.11, §6.8), and whether
    /// the type is 2-state (§6.11.1: a write drops X/Z to 0).
    Int {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    Real,
    Str,
    /// A class handle (method mode only): carried as its value; the
    /// interpreter types it by name from the activation's recorded metadata.
    Handle,
}

/// One register-backed local an AST fallback reads or writes. The executor
/// binds `name` to the register's value in a fresh interpreter frame around
/// the fallback and copies the (re-typed) value back afterwards.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FbLocal {
    pub name: Arc<str>,
    pub reg: RegId,
    pub kind: LocalKind,
    /// A compiled method's output / inout / ref formal: the call bound the
    /// name to the caller's actual as well, so the executor sets that
    /// redirection aside while the carried frame holds the value (the
    /// method epilogue writes the register back).
    #[serde(default)]
    pub via_binding: bool,
    /// A class handle declared in a nested block: its declared class, which
    /// the carried frame records (the activation records only formals and
    /// top-level declarations).
    #[serde(default)]
    pub class: Option<Arc<str>>,
}

/// The locals a fallback carries; empty for the ordinary fallback, which
/// sees no register at all.
pub type FbLocals = Box<[FbLocal]>;

/// Payload of `Insn::AssertImm` (#1920): an immediate
/// `assert`/`assume`/`cover` whose predicate the compiler evaluated into a
/// register.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AssertImmData {
    /// The assertion statement itself: `$assertcontrol` reads its identity
    /// (§20.12) and the two-state bridge re-runs it on the interpreter.
    pub stmt: Arc<Statement>,
    /// Named blocks around the statement, outermost first (§21.2.1.7): the
    /// failure report prints its scope inside them, exactly the chain the
    /// interpreter's `%m` would name.
    pub scope: Box<[Box<str>]>,
    /// The site's label (§16.5): the statement's own, or the name of the
    /// named block whose sole real statement it is (§9.3.1).
    pub label: Option<Box<str>>,
    /// #1991 : the function/task-table key that won the inline of
    /// the callee body this assertion was compiled inside — always the
    /// WINNER of the two admission attempts (qualified name first, bare
    /// leaf second), read from `inlining_stack.last()` at the moment the
    /// `Assertion` arm ran. `None` when the assertion sits directly in a
    /// compiled block. The runtime resolves the key to the callee's
    /// DECLARING scope — the same chain the interpreter's
    /// `subroutine_m_entry` builds — so the report names
    /// `top.i0.f_bare` / `cpkg.pkg_fn`, not the caller-relative
    /// `top.f_bare`.
    #[serde(default)]
    pub callee: Option<Box<str>>,
    /// The predicate reads register-backed locals (see `FbLocal`): the
    /// two-state bridge cannot re-run the statement — the interpreter would
    /// not see those registers — so its block stays on the four-state VM,
    /// exactly as a locals-carrying `StmtFallback` gates today.
    pub reads_local_regs: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum ParameterRead {
    Scalar(Box<str>),
    // §8.25: a constant class-scope path with no executable subexpressions.
    Field(Box<crate::ast::expr::MemberAccessData>),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Insn {
    /// Load a constant value into a register. `Box<Value>` keeps the
    /// variant small (8 B instead of 32 B for the inline Value) — LoadConst
    /// isn't on the hot dispatch path so the extra indirection is cheap
    /// and the 24 B saving compounds with the u32 signal_id fields below
    /// to shrink `Insn` from 40 B to 32 B.
    LoadConst(RegId, Box<Value>),
    /// Load a signal from signal_table[signal_id] into a register.
    LoadSignal(RegId, SigId), // (dest_reg, signal_id)
    /// Load a signal and mark it as signed.
    LoadSignalSigned(RegId, SigId),
    /// Load a value from the active process's innermost local frame.
    LoadProcessLocal(Box<LoadProcessLocalData>),
    /// §6.21: load a process block's static variable from its cell, the
    /// storage the interpreter keeps under the same name; the declared
    /// default when there is no cell yet.
    LoadStaticLocal(RegId, Box<(Box<str>, Value)>),
    /// §6.21: write a register back to a process block's static variable.
    StoreStaticLocal(Box<StoreStaticLocalData>),
    /// §6.21: 1 when this call's subroutine has not yet initialized its
    /// static local of this name (the persistent cell is missing), else 0.
    /// Guards the declaration initializer of a class method's static local,
    /// which runs once.
    MethodStaticUnset(Box<LoadProcessLocalData>),
    /// §6.21: load a subroutine's static local from its persistent cell; the
    /// register is left alone when there is no cell yet.
    LoadMethodStatic(Box<LoadProcessLocalData>),
    /// §6.21: write a register to a subroutine's static local cell now, so a
    /// re-entrant call of the same subroutine sees the initialized value.
    StoreMethodStatic(Box<StoreStaticLocalData>),
    /// §9.7: Query the status of a process from its handle.
    LoadProcessStatus(RegId, RegId),
    /// Resize register to given width.
    Resize(RegId, u32),

    // Binary arithmetic/logic: dest = left op right
    Add(RegId, RegId, RegId),
    Sub(RegId, RegId, RegId),
    Mul(RegId, RegId, RegId),
    Div(RegId, RegId, RegId),
    Mod(RegId, RegId, RegId),
    BitAnd(RegId, RegId, RegId),
    BitOr(RegId, RegId, RegId),
    BitXor(RegId, RegId, RegId),
    BitXnor(RegId, RegId, RegId),
    LogAnd(RegId, RegId, RegId),
    LogOr(RegId, RegId, RegId),
    Eq(RegId, RegId, RegId),
    Neq(RegId, RegId, RegId),
    CaseEq(RegId, RegId, RegId),
    /// Constant-selector, constant-result `case` lowered to a table:
    /// `dst = table[src]`, `default` when `src` has x/z bits or is out of
    /// range. Built only for a plain `case` whose arms all assign constants
    /// to one variable — an S-box style decode ROM. Replaces a compare-and-
    /// branch chain of two insns per PATTERN per execution (~500 for AES's
    /// 256-entry S-box) with one.
    CaseLut(Box<CaseLutData>),
    /// Computed-goto `case`: constant, fully-defined patterns dispatch in one
    /// step instead of a compare-and-branch pair per arm. Bodies are ordinary
    /// statements (unlike `CaseLut`, which needs constant results), so this
    /// covers the CSR-read mux / decoder shape — dozens of arms evaluated
    /// every cycle, previously ~2 executed insns per SKIPPED arm.
    CaseJump(RegId, Box<CaseJumpData>),
    /// Two-level dispatch for dense `casez`/`casex` with constant wildcard
    /// patterns (the RISC-V tracer/decoder shape): jump-table on a window of
    /// always-defined bits, then a short residual compare chain per bucket.
    /// Replaces an average of half the arms' CasezEq+branch pairs per
    /// execution with one table hop plus ~1-3 compares.
    CaseMaskJump(RegId, Box<CaseMaskJumpData>),
    /// Fused compare + `BranchIfFalse`: branch to the target when the
    /// comparison is NOT true (X/Z compares are not-true, exactly like the
    /// unfused pair). `tmp` is the dead register the eliminated compare
    /// wrote — kept so the two-state lowering and the native backends can
    /// decompose to the already-validated unfused forms.
    CmpBranch(Box<CmpBranchData>), // (kind, l, r, tmp, target)
    /// Fused `Move` + `Resize` (either order, dead intermediate):
    /// `dst = resize(src, w)`.
    MoveResize(RegId, RegId, u32), // (dst, src, width)
    /// `$sformatf` with a literal format string and supported specs,
    /// template-parsed at compile time and filled natively. Removes the
    /// whole-call AST fallback that made every tracer decode helper cost
    /// ~24µs per retired instruction.
    Format(RegId, Box<FormatData>),
    /// dst = op(args) over string Values — see `StrOpKind`.
    StrOp(Box<StrOpData>),
    /// Store to a `string` signal (§6.16): the value keeps its own width —
    /// the table width is a placeholder, and `BlockingAssign`'s resize
    /// would truncate the FRONT of the text.
    BlockingAssignString(SigId, RegId),
    CasezEq(RegId, RegId, RegId),
    CasexEq(RegId, RegId, RegId),
    Lt(RegId, RegId, RegId),
    Leq(RegId, RegId, RegId),
    Gt(RegId, RegId, RegId),
    Geq(RegId, RegId, RegId),
    Shl(RegId, RegId, RegId),
    Shr(RegId, RegId, RegId),
    AShr(RegId, RegId, RegId),

    // Unary: dest = op src
    BitNot(RegId, RegId),
    LogNot(RegId, RegId),
    Negate(RegId, RegId),
    ReduceAnd(RegId, RegId),
    ReduceOr(RegId, RegId),
    ReduceXor(RegId, RegId),

    /// Bit select: dest = src[index]
    BitSelect(RegId, RegId, RegId), // (dest, base, index)
    /// Bit select with compile-time constant index.
    BitSelectConst(RegId, RegId, u32), // (dest, base, index)
    /// Range select: dest = src[left:right]
    RangeSelect(Box<RangeSelectData>), // (dest, base, left, right)
    /// Indexed part-select `base[idx +: w]` (up) / `base[idx -: w]` (down)
    /// with a constant width: the width survives an x/z index, which the
    /// two-register form loses (§11.5.1: unknown index → whole-x result of
    /// the select's width). (dest, base, idx, width, up)
    RangeSelectW(Box<RangeSelectWData>),
    /// Range select with compile-time constant bounds.
    RangeSelectConst(Box<RangeSelectConstData>), // (dest, base, left, right)
    /// Concatenation: dest = {parts...}, part register IDs stored in
    /// the boxed Vec. The `Box` keeps the variant at 16 B (Box ptr only)
    /// instead of inlining a 24 B Vec header — Concat is rare on the
    /// hot path so the extra indirection is cheap, and shrinking this
    /// variant helps keep the whole `Insn` enum within 16 B.
    Concat(RegId, Box<Vec<RegId>>),
    /// Replicate: dest = {count{src}}
    Replicate(RegId, RegId, u32),

    /// Conditional branch: if reg is false, jump to target instruction index.
    BranchIfFalse(RegId, u32), // (cond_reg, jump_target)
    /// 4-state select: dest = cond ? then_reg : else_reg, with per-bit X merge
    /// (IEEE 1800 §11.4.11 Table 11-21) when cond has unknown bits. Both
    /// branches are always evaluated (no short-circuit) — used for `?:` so
    /// X conditions don't silently fall through to the false branch.
    Select(Box<SelectData>), // (dest, cond, then, else)
    /// Unconditional jump.
    Jump(u32),

    /// Non-blocking assign: signal_table[id] <= reg (scheduled via NBA queue).
    NbaAssign(SigId, RegId, u32), // (signal_id, value_reg, width)
    /// Non-blocking partial assign: signal_table[id][hi:lo] <= reg.
    /// Read-modify-write at exec time using current signal value as base.
    NbaAssignRange(Box<NbaAssignRangeData>), // (signal_id, hi, lo, value_reg)
    /// NBA partial assign with dynamic hi/lo (mirrors `BlockingAssignRangeDyn`):
    /// signal_table[id][hi_reg:lo_reg] <= reg. Lets us compile NBAs with
    /// run-time bit ranges (e.g. `q[idx +: W]`, `q[j:j-W+1]`) instead of
    /// falling back to the AST interpreter — critical on CPUs like c910
    /// where these patterns fire millions of times per simulation.
    NbaAssignRangeDyn(Box<NbaAssignRangeDynData>), // (signal_id, hi_reg, lo_reg, value_reg)
    /// Non-blocking bit assign: signal_table[id][bit_idx_reg] <= reg.
    NbaAssignBitDyn(SigId, RegId, RegId), // (signal_id, idx_reg, value_reg)
    /// Blocking assign: signal_table[id] = reg.
    BlockingAssign(SigId, RegId, u32), // (signal_id, value_reg, width)
    /// Blocking range assign: signal_table[id][hi:lo] = reg (read-modify-write).
    BlockingAssignRange(Box<BlockingAssignRangeData>), // (signal_id, hi, lo, value_reg)
    /// Blocking range assign with dynamic hi/lo (for `[idx +: W]` / `[idx -: W]`).
    BlockingAssignRangeDyn(Box<BlockingAssignRangeDynData>), // (signal_id, hi_reg, lo_reg, value_reg)
    /// Blocking bit assign: signal_table[id][idx_reg] = reg[0] (read-modify-write).
    BlockingAssignBitDyn(SigId, RegId, RegId), // (signal_id, idx_reg, value_reg)

    /// Load array element: dest = signal_table[array_base + eval(index_reg)]
    /// Boxing the operand keeps the instruction compact.
    LoadArrayElem(Box<LoadArrayElemData>), // (dest, array, index_reg)
    /// NBA assign to array element.
    NbaAssignArray(Box<NbaAssignArrayData>), // (array, index_reg, value_reg, width)
    /// Blocking assign to array element.
    BlockingAssignArray(Box<BlockingAssignArrayData>), // (array, index_reg, value_reg, width)
    /// NBA range assign to array element.
    NbaAssignArrayRange(Box<NbaAssignArrayRangeData>), // (array, index_reg, hi_reg, lo_reg, value_reg)
    /// Blocking range assign to array element.
    BlockingAssignArrayRange(Box<BlockingAssignArrayRangeData>), // (array, index_reg, hi_reg, lo_reg, value_reg)

    /// Marks end of a compiled block (no-op, helps debugging).
    /// Copy src register to dest register.
    Move(RegId, RegId), // (dest, src)

    /// Fallback: invoke the AST interpreter on an untranslated statement.
    /// Used for rare constructs (e.g. $display, complex LHS) so an edge
    /// block containing one unsupported stmt can still run most of its
    /// body as fast bytecode instead of falling back wholesale to AST.
    /// Boxed payload keeps the variant at 8 B (Box ptr) instead of
    /// 24 B (Arc + fat-ptr str). StmtFallback is the AST-interpreter
    /// escape hatch — its dispatch cost dwarfs an extra deref.
    /// The third field lists the register-backed locals the statement
    /// names (see `FbLocal`); empty when none are live.
    StmtFallback(Box<(Arc<Statement>, Arc<str>, FbLocals)>),
    /// class-perf: a function-local QUEUE / unsized dynamic-array declaration
    /// with NO initializer (`chandle cached[$];`). The old emission routed
    /// this through `StmtFallback("VarDecl_local_coll")`, which tripped the
    /// fast-call admission gate (`has_forbidden`) and forced the WHOLE
    /// enclosing body onto the AST interpreter — e.g. `uvm_re_match` was
    /// never fast-called. This dedicated opcode declares the empty collection
    /// through `exec_stmt_var_decl` (the exact interpreter registration,
    /// guaranteed byte-identical) WITHOUT being classified as a fallback, so
    /// the enclosing block stays frame-free-eligible. The payload mirrors the
    /// StmtFallback shape: (synthetic VarDecl statement, reason, local regs).
    InitLocalColl(Box<(Arc<Statement>, Arc<str>)>),
    /// Immediate `assert`/`assume`/`cover (pred);` with no action blocks,
    /// lowered out of the AST fallback (#1920): the predicate was compiled
    /// into `pred` by ordinary register insns, and this insn keeps the
    /// site's §16.5 tally (`assertion_stats`) and, on failure, prints the
    /// default `$error` report inside the statement's named-block scope.
    /// Property (§16.5), deferred (§16.4) and action-block forms stay on
    /// `StmtFallback`. Not an interpreter escape — it reads no statement
    /// locals — so the fast-path admission gates do not treat it as a
    /// fallback (the `InitLocalColl` precedent).
    AssertImm(RegId, Box<AssertImmData>),
    /// §12.4.2 / §12.5.3: queue a deferred unique/unique0/priority violation
    /// report on `self.current_pid` when reached on a no-match path.
    QualViolation(Box<QualViolationData>),
    /// §12.4.2 / §12.5.3: count true/matched item registers and queue a
    /// deferred unique/unique0/priority violation report if >1 match (for
    /// unique/unique0) or 0 match without default/else (for unique/priority).
    QualCheck(Box<QualCheckData>),
    /// Expression-level AST escape hatch: interpret ONE sub-expression the
    /// compiler can't handle (unresolvable ident, member access, impure
    /// call, ...) into a register, keeping the REST of the statement
    /// compiled. (RegId dest, ctx width for §11.8.1 sizing.) The
    /// interpreter cannot see VM registers, so the register-backed locals
    /// the expression names travel in the payload (see `FbLocal`).
    EvalExprFallback(Box<EvalExprFallbackData>),

    SetSigned(RegId),
    /// §11.8.1: the enclosing expression is UNSIGNED (some operand is
    /// unsigned), so this operand must ZERO-extend at the coming Resize —
    /// clear the runtime signed flag the load stamped on it.
    ClearSigned(RegId),
    /// §6.11.1/§10.7: the register is a 2-state local just written — map
    /// its X/Z bits to 0. Emitted only after a store to a register-backed
    /// local of a 2-state type (see `emit_local_fit`).
    DropXz(RegId),
    /// §6.12.1/§6.24.1: a real in the register is rounded to a 64-bit
    /// integer (ties away from zero); any other value is left as it is.
    /// Emitted before the `Resize` that fits a value which may be real to
    /// a 64-bit integral type: real storage is 64 bits wide, so that
    /// `Resize` alone would keep the real and its IEEE 754 bits.
    RealToInt(RegId),
    /// §11.4.3 `**` with a non-constant base: left operand pre-resized to the
    /// operation width by the compiler; result width = left's width.
    Pow(RegId, RegId, RegId),
    /// Read a field of the object whose handle is in a register off the object
    /// heap: `dest = heap[handle].properties[field]`. Class methods (not the
    /// signal namespace) resolve `this.<field>` to this. `class-perf` tier-1
    /// opcode; always rendered as a bytecode op but only reachable from the
    /// (gated) method-body compile path.
    LoadClassMember(Box<ClassMemberData>), // (dest, this_handle_reg, ref)
    /// Write a field of the object whose handle is in a register: `heap[handle].fields[slot] = value`.
    StoreClassMember(Box<ClassMemberData>), // (this_handle_reg, value, ref)
    /// class-perf tier-2: call a method on the object whose handle is in
    /// `handle_reg`, passing the `n_args` actuals already computed into the
    /// contiguous registers `arg_start..arg_start+n_args`. Writes the scalar
    /// return into `dest`. At runtime the receiver + args are re-entered into
    /// the interpreter's `exec_method_call` dispatcher, so the callee keeps
    /// full AST semantics (virtual dispatch, defaults, output/ref/string);
    /// `class-perf` bridges a compiled caller's method call back to the
    /// battle-tested interpreter — correctness pilot, not the end-state.
    CallMethod(Box<CallMethodData>), // (dest, handle_reg, target, arg_start, n_args)

    /// class-perf Step 9f: STATIC class-method dispatch with the
    /// resolution-chain START CLASS baked at compile time. Two surfaces:
    /// `super.m(args)` / `super.new(args)` (§8.15 — start = the parent of
    /// the DEFINING class, non-virtual) and a BARE call `m(args)` to a
    /// NON-VIRTUAL method (§8.20 — start = the first class from the
    /// lexical chain defining `m`, mirroring the AST fallback's
    /// `nonvirtual_target_class`). The receiver is always `this`
    /// (`this_reg`); the executor re-enters
    /// `exec_method_in_class_hierarchy(handle, start_class, m, args)`, so
    /// ctor chaining, defaults, and everything callee-side stay
    /// interpreter-owned. (dest, this_reg, start_class, method, arg_start,
    /// n_args)
    CallScopedMethod(Box<CallScopedMethodData>),
    /// class-perf P2: call a FREE FUNCTION (module/package scope) from a
    /// compiled class method — dest = f(regs[a..a+n]). The body executes
    /// via the interpreter's `exec_function_call` (identical semantics to
    /// the AST path); only positional `input`-only formals are admitted.
    CallFreeFunction(Box<CallFreeFunctionData>),

    /// class-perf Step 9g: read a STATIC class property (§8.19) by its
    /// bare name — the resolution walk (and per-specialization keying)
    /// happens at runtime in `class_static_get`, exactly like the AST's
    /// unqualified-static fallback which starts at the LEXICAL class
    /// (`class_context_stack`). `class` is the defining class of the
    /// compiled method. (dest, class, prop)
    LoadClassStatic(RegId, Box<NamePair>),
    /// class-perf Step 9g: write a STATIC class property by bare name —
    /// `class_static_set` stores the Value UNRESIZED (the AST path never
    /// resizes a static store either). (class, prop, src_reg)
    StoreClassStatic(Box<NamePair>, RegId),
    /// class-perf Step 9g: `new(args)` / bare `new` as an EXPRESSION
    /// (§8.8) inside a method — constructs an instance of the DEFINING
    /// class of the compiled method and writes the fresh handle to `dest`.
    /// Allocation + the whole ctor chain stay interpreter-owned
    /// (`instantiate_class`). (dest, class, arg_start, n_args)
    ConstructObject(Box<ConstructObjectData>),
    /// Shallow copy of a class instance (`new src`, §8.12): clones scalar
    /// properties, collections, `rand_mode`/`constraint_mode`, and virtual
    /// interface bindings via `copy_construct` and nulls embedded covergroup
    /// handles. (dest, src_handle)
    ShallowCopy(RegId, RegId),
    /// class-perf Step 9h: a CLASS-SCOPE static call `Cls.m(args)` /
    /// `alias.m(args)` — the receiver names a class, a typedef alias, or a
    /// type parameter (admitted at the compile site). The RAW receiver name
    /// is baked here; the executor re-enters the interpreter's shared
    /// `exec_class_scope_static_call`, so specialization derivation and
    /// per-spec static seeding are runtime-owned and byte-identical to the
    /// AST path. (dest, recv_name, method, arg_start, n_args)
    CallStaticScoped(Box<CallStaticScopedData>),

    /// Compiled class-method builtin-collection call. The receiver is a
    /// class handle in `handle_reg`; `member` names a member collection
    /// (associative array or queue) declared in the receiver's class;
    /// `method` is a builtin with value-only args (`size`/`num`,
    /// `exists`, `delete`, `push_back`/`push_front`, `pop_front`/`pop_back`,
    /// `insert`). Args are pre-evaluated values in contiguous registers
    /// `arg_start..arg_start+n_args`; the scalar result (0/1 for `exists`,
    /// count for `size`/`num`, popped element for pops) lands in `dest`.
    /// Runtime resolution goes through `handle_collection_name` (or the
    /// static-collection fallback) and then re-enters the interpreter's own
    /// `eval_builtin_method`, so storage semantics are byte-for-byte those
    /// of the AST path. Null receiver => `dest = zero(32)` (LRM no-op).
    /// `bare != 0` marks a bare-receiver call (`q.size()` inside a method —
    /// the runtime receiver is `this`): resolution passes the bare member
    /// name to `eval_builtin_method`, which re-runs the interpreter's own
    /// §8.10 member rewrite (`instance_assoc_member`, covering member
    /// collections, type-param-bound collections and static-collection
    /// stores) and answers identically to the AST funnel. `bare == 0`
    /// marks a dotted receiver (`obj.member.exists(k)`): resolution goes
    /// through `handle_collection_name(handle, member)` and re-enters
    /// `eval_builtin_method` on the scoped `<handle>#member` store.
    CallCollMethod(Box<CallCollMethodData>), // (dest, handle_reg, (member, method), arg_start, n_args, bare)

    /// class-perf Step 9b-ii: ELEMENT read of a class member collection,
    /// `q[i]` / `aa[k]` / `obj.aa[k]` inside a compiled method body.
    /// (dest, handle_reg, member, index_reg). The exec arm mirrors the
    /// interpreter's own member-element read body (the `expr_assoc_name`
    /// arm of eval_expr's Index) DIRECTLY — `assoc_key_str` narrowing,
    /// `store[key]` lookup with the zero(32) missing-key default, no width
    /// fit (the compiler emits the context Resize). `handle_reg == 0`
    /// selects the bare route (`instance_assoc_member`, statics included);
    /// otherwise the register carries the base handle and the store is
    /// `handle_collection_name(handle, member)` — a zero handle reads
    /// `Value::zero(32)`, matching the funnel's unresolved-store path.
    LoadCollElem(Box<LoadCollElemData>),
    /// Element WRITE `q[i] = v` / `aa[k] = v` on the same receivers.
    /// (handle_reg, member, index_reg, value_reg). The exec arm mirrors the
    /// `expr_assoc_name` arm of `assign_value_index` directly — §7.10.1
    /// queue append, §10.7 width fit off the live store, exact changed-
    /// detect insert, touch_queue, waiter notify, settle — so storage and
    /// side effects match the AST path. No-op on a null receiver.
    StoreCollElem(Box<StoreCollElemData>),
    /// §10.4.2: compiled RHS, immutable class-member path with literal indices.
    NbaMember(RegId, Box<Expression>),

    /// class-perf Step 9c: `$cast(dest, src)` inside a compiled method body.
    /// (dest_route, src_reg, out_reg, dest_expr, stmt_form).
    ///
    /// The runtime compatibility check runs the interpreter's own
    /// `cast_type_ok` on the carried dest AST — the type overlays it reads
    /// (`local_type_stack`, `var_class_types`, `var_typedef_types`) are LIVE
    /// during compiled exec: formals and the return cell were recorded by
    /// the binding loop, and top-level body decls are pre-recorded at
    /// method entry. Assignment routes mirror the AST funnel: `Reg` = the
    /// frame arm's fit into the VM register (the interpreter frame is STALE
    /// during compiled exec, so a register-backed dest must NOT go through
    /// `assign_value`); `Member` = `StoreClassMember` semantics;
    /// `Scope` = `assign_value` on the carried AST (its name resolution
    /// reads live state). `stmt_form` selects the §8.16 task form, which —
    /// unlike the silent function form — prints a runtime error on failure.
    Cast(Box<CastData>),

    /// class-perf Step 9d: materialize the ITERATION KEYS of a class member
    /// collection for a compiled `foreach` — `foreach (this.m[k])` /
    /// `foreach (m[k])` / `foreach (obj.m[k])` — into a compile-time-
    /// indexed runtime slot. (slot, handle_reg, member). The exec arm
    /// mirrors the interpreter's single-loop-var foreach materialization on
    /// the resolved store — `array_iter_keys` (the `.size`-shadow dense
    /// range, the assoc first-key-seg scan with dedup, string vs numeric
    /// §7.9 ordering), `assoc_index_width_for` for the key width/signedness
    /// (§7.8.2), then the exact key→Value conversion of the sync foreach
    /// arm — so the iteration set and loop-var Values are byte-identical.
    /// `handle_reg == 0` selects the bare route (`instance_assoc_member`,
    /// statics included); otherwise the register carries the base handle
    /// and the store is `handle_collection_name(handle, member)` — an
    /// unresolved store materializes NO keys, which yields ZERO iterations
    /// for a null receiver, matching the interpreter's expr_assoc_name
    /// fall-through. The keys are SNAPSHOT at loop entry (the sync foreach
    /// materializes once too); the body cannot suspend in method mode
    /// (`allow_waits = false`), so no resume re-entry can reach them.
    ForeachKeys(Box<ForeachKeysData>),
    /// Advance a compiled foreach: pop the next key Value from slot `slot`
    /// into `var`; `ok` = 0 when the slot is exhausted (loop exit).
    /// (ok_dest, slot, var_dest). Pairs with ForeachKeys; the loop-var
    /// binding target is a VM register the compiler inserted into
    /// `local_var_regs` for the loop's duration.
    ForeachNext(RegId, u32, RegId),

    /// class-perf collection-return: materialize the method's `return '{…}`
    /// literal into the reserved interpreter snapshot store — element `i`
    /// from register `arg_start + i` — then hand it to the caller through
    /// `pending_ret_collection`. The result register is a dead passthrough
    /// (width 0), exactly like a class-handle return.
    RetCollection(u32, u32),

    /// class-perf collection-return store (§13.4): `q = f(..)` in a
    /// compiled body, `q` a bare LOCAL queue / dynamic array. `key` is the
    /// destination's `local_coll_key` (`\x01`-prefixed) and the register is
    /// the call's result. Emitted after the call whose result is that
    /// register; every call arm records the collection the callee handed
    /// back (`vm_ret_coll`), and this insn copies it whole into the local.
    /// With nothing handed back it assigns the scalar result, as the
    /// interpreter's blocking assign does.
    AssignPendingColl(Box<AssignPendingCollData>),

    Nop,

    /// Fused `LoadSignal` + `RangeSelectConst`: dest = signal_table[sig][left:right].
    /// Produced by the `finish()` peephole when the loaded register is dead
    /// after the select. Reads the slice straight out of the signal — decisive
    /// for wide (>64-bit) signals, where `LoadSignal` would copy the whole
    /// `Wide` storage (1 byte/bit) into a VM register only to slice a few
    /// bits out. Also removes one dispatch + one 32-byte register write.
    LoadSignalRange(Box<LoadSignalRangeData>), // (dest, signal_id, left, right)
    /// `dest = signal[lo +: width]` with a RUNTIME low bound, read straight
    /// out of the signal. The packed-element read this replaces loaded the
    /// WHOLE signal into a register and sliced that, so one read of a packed
    /// memory copied the entire memory and its cost grew with the memory's
    /// size (3x per read on a 16x deeper array).
    LoadSignalRangeDyn(Box<LoadSignalRangeDynData>), // (dest, signal_id, lo_reg, width)
    /// Fused `LoadSignal` + `BitSelectConst`: dest = signal_table[sig][index].
    LoadSignalBit(RegId, SigId, u32), // (dest, signal_id, index)

    /// Fused `LoadConst` + `NbaAssign`: signal_table[id] <= K. The dominant
    /// reset-value NBA shape (33M dynamic pairs on the c910 memcpy census) —
    /// skips one dispatch and one 32-byte register write per execution.
    NbaAssignConst(Box<NbaAssignConstData>), // (signal_id, const, width)
    /// Fused `LogNot` + `BranchIfFalse`: jump unless the register is
    /// DEFINITE zero (`is_nonzero() == Some(false)`) — the exact composition
    /// of `logic_not` (Some(true)→0, Some(false)→1, None→X) with
    /// `!is_true(..)`, so X conditions branch exactly as before.
    BranchUnlessZero(RegId, u32), // (cond_reg, jump_target)
    /// Fused `LoadSignal` + `BranchIfFalse`: jump unless
    /// signal_table[id].is_true() — no register copy of the signal.
    ///
    /// The third field is a BIT INDEX, or `u32::MAX` for "test the whole
    /// signal". The bit form additionally folds in a constant bit-select, so
    /// `LoadSignalBit(d,sig,i) ; BranchIfFalse(d,T)` collapses to a single
    /// instruction. That pair is the most frequent adjacent pair in the C906
    /// memcpy opcode census — 25.4 M occurrences, 4.8% of all executed
    /// instructions — because it is what every `if (vec[i])` in the RTL
    /// lowers to. It only becomes adjacent AFTER the
    /// `LoadSignal`+`BitSelectConst` fusion below runs, which is why it needs
    /// its own pass.
    BranchIfSignalFalse(SigId, u32, u32), // (signal_id, jump_target, bit | u32::MAX)

    /// Fused `LoadSignal` + `LoadArrayElem` + `NbaAssign` — an RTL memory
    /// read feeding a flop:
    ///
    ///   LoadSignal(r1, idx_sig)          ; r1 = the array index, from a signal
    ///   LoadArrayElem(r2, array, r1)     ; r2 = array[r1]
    ///   NbaAssign(dst_sig, r2, width)    ; dst_sig <= r2
    ///       → NbaAssignArrayRead(dst_sig, array, idx_sig, width)
    ///
    /// The dominant shape in a CPU's register file and caches. On the C906
    /// memcpy census the two constituent adjacent pairs each fire 16.5 M times
    /// with IDENTICAL counts (3.7% of the stream apiece) — one idiom, not two.
    /// Collapsing it removes two dispatches and two 32-byte VM register
    /// writes per execution.
    ///
    /// NOTE the field order: the DESTINATION signal comes first (so the
    /// `NbaAssign*` write-extraction alternations bind it in their usual first
    /// position) and the INDEX signal — which this instruction READS — is
    /// third. The array element read is dynamically addressed, so like
    /// `LoadArrayElem` this variant makes an edge block non-gateable in
    /// `build_event_measure_state`.
    NbaAssignArrayRead(Box<NbaAssignArrayReadData>), // (dst_sig, array, idx_sig, width)

    /// Fused `LoadConst` + a binary ALU op that consumes it as its RIGHT
    /// operand:
    ///
    ///   LoadConst(c, K)                    ; c = K
    ///   Add|Eq|CaseEq(d, l, c)             ; d = l <op> c
    ///       → BinOpConst(d, l, K, kind)
    ///
    /// `LoadConst` is the #2 opcode on the C906 memcpy census (49.7 M, 12.0%)
    /// and 32.5 M of those feed exactly these three operators — 7.9% of the
    /// whole executed stream. Each fusion removes one dispatch and one 32-byte
    /// VM register write.
    ///
    /// ONE variant, not three: the enum's known silent-failure mode is the
    /// ~25 analysis sites that match `Insn` with a catch-all `_ =>` to pull
    /// out SIGNAL IDs. This variant carries no signal id — only two register
    /// ids and a constant — so `_ =>` is the correct answer at every one of
    /// them, and there is one thing to audit rather than three.
    ///
    /// Field order is (dest, src, K, kind). The exec arms substitute `&**K`
    /// for what would have been `&vm_regs[c]` and are otherwise character-for-
    /// character the unfused arms, so the 4-state, signedness and §5.7.1
    /// `is_fill` rules cannot drift.
    BinOpConst(Box<BinOpConstData>),
    /// Superinstruction: TWO independent (or chained — executed in order)
    /// constant adds in ONE dispatch. The c906 opcode census measured
    /// `AddC -> AddC` as the hottest adjacent pair (415 M, 6.5% of the
    /// stream) and they are NOT dataflow-foldable (different registers), so
    /// the win is deleting one trip through the discriminant-load /
    /// jump-table / indirect-jump dispatch chain per pair. Formed only under
    /// `XEZIM_FUSE_ADDC2=1` (see `fuse_addc2`).
    BinOpConstAdd2(Box<AddC2>),

    /// Roadmap steps 11-12 (compiled process FSMs): suspend the executing
    /// PROCESS for the delay whose VALUE is in the register (converted to
    /// ticks at runtime with the process's module-precision diff). Emitted
    /// only for process bodies (`allow_waits`), never edge/comb blocks.
    WaitDelayReg(RegId),
    /// Suspend the process until the wait spec (index into the owning
    /// FSM's `wait_specs` table) fires. Process bodies only.
    WaitEdge(u32),
    /// Code coverage: count counter `n` (see `simulator::code_cov`). Reads
    /// and writes no register; only instrumented designs contain it.
    CovHit(u32),
    /// Fused constant equality + `BranchIfFalse` (§11.4.5, §12.4):
    /// compare the source against the embedded constant and branch when the
    /// result is not true. Only Eq/CaseEq kinds are emitted. `tmp` is the
    /// eliminated result register, retained as scratch for two-state lowering;
    /// the four-state VM does not write it because it is dead on both paths.
    /// Appended so existing serialized instruction discriminants stay stable.
    CmpBranchConst(Box<CmpBranchConstData>),
    /// §7.5 / §7.10 / §7.4.6: element read of a design-scope dynamic array or
    /// queue (dest, operand, index register). The exec arm reads the LIVE
    /// collection exactly as the interpreter's element read does: the element
    /// cell for an index inside both `size()` and the placeholder cell range,
    /// otherwise the interpreter's own element read (by-name storage past the
    /// cells, the element type's default past `size()` or for an x index). A
    /// dense `LoadArrayElem` over the placeholder cells read x from index 64
    /// on and a stale element past `size()`. Main executor only: every other
    /// executor and lowering treats it like `EvalExprFallback`.
    LoadDynElem(Box<LoadDynElemData>),
    /// Pop one value from a declared module queue (§7.10.2).
    QueuePop(RegId, Box<Name>, bool), // (dest, queue, from_front)
    /// §7.5, §7.10: blocking store of a whole element of a design-scope
    /// dynamic array or queue (operand, index register, value register).
    /// The exec arm hands the value to the interpreter's own store of
    /// `lvalue` with the index register as the index (§7.10.1 growth and
    /// ignored writes, §10.7 element fit, change notification), so only the
    /// index and the value are computed in compiled code. Main executor
    /// only: every other executor and lowering treats it like `StmtFallback`.
    StoreDynElem(Box<StoreDynElemData>),
    /// Delayed whole-signal write for a pure explicit-`#N` continuous
    /// assignment (`assign #N sig = expr;`, §10.3.3): the compiled RHS is
    /// scheduled through the runtime's delayed-update scheduler (inertial
    /// cancellation + transition selection) at exec time instead of
    /// committing immediately. Kept last so the persisted method-cache
    /// discriminants of every earlier variant stay stable. The RHS value's
    /// width is read from `signal_widths[id]` by `fit_value_to_signal`, so
    /// no explicit width operand is needed (keeps the enum ≤ 16 bytes).
    /// Rust store target only — every other executor/optimizer treats it
    /// as unsupported (falls back to the AST `ContAssign` path).
    BlockingAssignDelayed(Box<BlockingAssignDelayedData>), // (signal_id, value_reg, delay)
    /// `BlockingAssignDelayed` for a continuous assignment with one run-time
    /// delay (`assign #(d) sig = expr;`, §10.3.3): the delay is the value in
    /// the second register, converted to ticks when the store executes, as
    /// the interpreter converts it (§3.14.3: rounded to the module
    /// precision, `10^precision_diff` ticks; §9.4.1: x/z is zero). Kept last
    /// for the same reason. (signal_id, value_reg, delay_reg, precision_diff)
    BlockingAssignDelayedReg(Box<BlockingAssignDelayedRegData>),
    /// `BlockingAssignDelayedReg` for a constant bit- or part-select target
    /// of a plain vector (`assign #(d) v[3] = expr;`): the value register
    /// holds the select's bits, scheduled into bits `lo .. lo + width` of the
    /// signal by the delayed-slice scheduler. Kept last for the same reason.
    /// (signal_id, value_reg, delay_reg, lo, width, precision_diff)
    BlockingAssignDelayedSliceReg(Box<BlockingAssignDelayedSliceRegData>),
    /// §20.3: `$time`, `$stime` or `$realtime` with no arguments, read into
    /// `dest` in the time unit of the executing scope, exactly as the
    /// interpreter reads it (`rounded_time_in_current_unit` /
    /// `time_in_current_unit`). Kept last for the same reason. Only the
    /// four-state VM executes it; every other executor and optimizer treats
    /// it as unsupported, as it treated the expression fallback it replaces.
    TimeRead(RegId, TimeReadKind),
    /// §20.8.2: a real math function of one or two operands, `dest =
    /// op(a)` or `dest = op(a, b)` (`b` is ignored by the one-operand
    /// functions), each operand read as the interpreter reads its
    /// self-determined argument (`Value::to_f64`) and the result a real.
    /// Kept last for the same reason. Only the four-state VM executes it.
    RealMath(RegId, RegId, RegId, RealMathOp),
    /// §9.4.5, §10.4.2: `lhs <= #(d) rhs` to a whole module variable, with
    /// the delay evaluated on every execution: the value and delay registers
    /// are scheduled as the interpreter's nonblocking-assignment arm
    /// schedules them (the delay in the executing scope's precision, x/z
    /// read as zero; a zero delay in this time step's NBA region, any other
    /// in the region `d` ticks out). Kept last for the same reason. Only the
    /// four-state VM executes it.
    NbaAssignDelayedReg(Box<NbaAssignDelayedRegData>),
    /// §21.3.1, §21.2.1: `$fwrite(fd, "template", args...)` or `$fdisplay`
    /// with a literal template the native filler covers, its descriptor
    /// and arguments evaluated into registers in source order (as the
    /// interpreter evaluates them while formatting), the text written to
    /// the channels the descriptor selects (`write_channels`). Kept last
    /// for the same reason. Only the four-state VM executes it.
    FormatWrite(Box<FormatWriteData>),
    /// §25.9: select the signal through the owner's current interface binding.
    LoadVifSignal(Box<VifSignalRead>),
    AppendStruct(RegId, RegId, Box<Name>),
    NewSequence(RegId, RegId, Box<Name>),
    ClassParameter(RegId, Box<ParameterRead>),
    FlushChannels(Option<RegId>),
    Urandom(RegId),
    DynamicBits(RegId, Arc<Expression>),
    InsideEq(RegId, RegId, RegId),
    BitQuery(RegId, RegId, bool), // dest, source, isunknown (otherwise countones)
    /// §7.6, §7.10: copy a local sequence into an instance queue.
    CopyLocalQueue(Box<NamePair>), // destination property, source local
    /// §20.3: method read in the declaring scope's time unit.
    ScopedTime(RegId, TimeReadKind, i32),
    /// §15.5: bare instance event, resolved while this is live.
    TriggerMember(Box<Name>, bool),
    /// §10.10: a separate local destination and class-handle queue operands.
    ConcatMemberQueues(Box<(Name, Vec<Name>)>),
    /// §6.21, §7.4, §7.5, §13.5: an operation on an automatic unpacked array
    /// of a compiled function activation (a local, or an array formal the
    /// runtime copies in at entry and back out at return). The elements
    /// live in the activation's own frame-array slot, not in the
    /// interpreter's by-name storage. Main executor only: every other
    /// executor and lowering treats it as unsupported. Kept last for the
    /// same reason as the instructions above.
    FrameArray(Box<FrameArrayOp>),
}

/// One unpacked dimension of a frame array: fixed (`[lo:hi]`, `[n]`) with
/// `len` elements addressed from `lo`, or dynamic (`[]`) when `len` is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FrameArrayDim {
    pub lo: i64,
    pub len: u32,
}

impl FrameArrayDim {
    pub fn is_dynamic(&self) -> bool {
        self.len == 0
    }
}

/// The declared shape of a frame array: one or two unpacked dimensions,
/// and the value an element takes by default (§7.4.6, §7.5.1).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FrameArrayShape {
    /// Slot in the activation's frame arrays.
    pub slot: u16,
    pub outer: FrameArrayDim,
    pub inner: Option<FrameArrayDim>,
    pub default: Value,
    /// The declared name, for diagnostics.
    pub name: Box<str>,
}

/// Payload of `Insn::FrameArray`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum FrameArrayOp {
    /// Give the slot its declared initial value: fixed dimensions filled
    /// with defaults, dynamic ones empty.
    Init(FrameArrayShape),
    /// `dest = a[i]` or `dest = a[i][j]` (full depth only).
    Load {
        dest: RegId,
        i: RegId,
        j: Option<RegId>,
        shape: FrameArrayShape,
    },
    /// `a[i] = value` or `a[i][j] = value`; the value is already fitted to
    /// the element type.
    Store {
        i: RegId,
        j: Option<RegId>,
        value: RegId,
        shape: FrameArrayShape,
    },
    /// `a = new[size]`, or `a[row] = new[size]` for a dynamic inner
    /// dimension (§7.5.1).
    New {
        size: RegId,
        row: Option<RegId>,
        shape: FrameArrayShape,
    },
    /// `dest = a.size()` or `dest = a[row].size()` (§7.5.2).
    Size {
        dest: RegId,
        row: Option<RegId>,
        shape: FrameArrayShape,
    },
}

impl FrameArrayOp {
    pub fn shape(&self) -> &FrameArrayShape {
        match self {
            FrameArrayOp::Init(s) => s,
            FrameArrayOp::Load { shape, .. }
            | FrameArrayOp::Store { shape, .. }
            | FrameArrayOp::New { shape, .. }
            | FrameArrayOp::Size { shape, .. } => shape,
        }
    }

    /// The register this operation defines, if any.
    pub fn dest(&self) -> Option<RegId> {
        match self {
            FrameArrayOp::Load { dest, .. } | FrameArrayOp::Size { dest, .. } => Some(*dest),
            _ => None,
        }
    }

    /// Every register this operation reads.
    pub fn read_regs(&self, f: &mut impl FnMut(RegId)) {
        match self {
            FrameArrayOp::Init(_) => {}
            FrameArrayOp::Load { i, j, .. } => {
                f(*i);
                if let Some(j) = j {
                    f(*j);
                }
            }
            FrameArrayOp::Store { i, j, value, .. } => {
                f(*i);
                if let Some(j) = j {
                    f(*j);
                }
                f(*value);
            }
            FrameArrayOp::New { size, row, .. } => {
                f(*size);
                if let Some(r) = row {
                    f(*r);
                }
            }
            FrameArrayOp::Size { row, .. } => {
                if let Some(r) = row {
                    f(*r);
                }
            }
        }
    }

    /// Every register this operation reads, mutably (register renaming).
    pub fn read_regs_mut(&mut self, f: &mut impl FnMut(&mut RegId)) {
        match self {
            FrameArrayOp::Init(_) => {}
            FrameArrayOp::Load { i, j, .. } => {
                f(i);
                if let Some(j) = j {
                    f(j);
                }
            }
            FrameArrayOp::Store { i, j, value, .. } => {
                f(i);
                if let Some(j) = j {
                    f(j);
                }
                f(value);
            }
            FrameArrayOp::New { size, row, .. } => {
                f(size);
                if let Some(r) = row {
                    f(r);
                }
            }
            FrameArrayOp::Size { row, .. } => {
                if let Some(r) = row {
                    f(r);
                }
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum VifSource {
    Register(RegId),
    Instance,
    Static(String),
    Element(RegId),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum VifAccess {
    CopyTo {
        receiver: RegId,
        property: String,
        modport: Option<String>,
    },
    Token,
    Store(RegId, Option<(u32, u32)>),
    Signal,
    Packed(u32, u32),
    PackedElem(RegId, u32, (i64, i64)),
    Clocking(String),
    Memory(RegId),
    Function,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VifSignalRead {
    pub source: VifSource,
    pub access: VifAccess,
    pub dest: RegId,
    pub owner: RegId,
    pub property: String,
    pub leaf: String,
    // Remember the first binding at a site. A different instance always
    // resolves by its own path. Signal IDs must not cross design loads.
    #[serde(skip)]
    pub cached: std::sync::OnceLock<(String, usize)>,
    // Preserve the normal diagnostics for a null or unresolved binding.
    pub expr: Arc<Expression>,
    pub locals: FbLocals,
    pub width: u32,
}

/// The function an `Insn::RealMath` computes (§20.8.2, Table 20-4), each
/// the `f64` method the interpreter calls for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RealMathOp {
    Ln,
    Log10,
    Log2,
    Exp,
    Sqrt,
    Floor,
    Ceil,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
    /// Two operands.
    Pow,
    /// Two operands: `$atan2(y, x)`.
    Atan2,
    /// Two operands.
    Hypot,
    /// §20.5 `$bitstoreal`: the operand's 64-bit pattern read as a real
    /// (`Value::to_u64`, x/z or too wide reading as 0), as the
    /// interpreter's arm reads it. Not a `f64 -> f64` function, so the VM
    /// computes it itself and native code declines it.
    BitsToReal,
    /// §20.5 `$realtobits`: the operand read as a real (`Value::to_f64`),
    /// its IEEE 754 pattern as a 64-bit integer, not a real.
    RealToBits,
    /// §20.5 `$rtoi`: the operand read as a real, truncated toward zero,
    /// as a signed 32-bit `integer` (`Value::rtoi`: the low 32 bits of the
    /// 64-bit integer, 0 for NaN, the infinities and anything outside the
    /// 64-bit range). Not a real.
    Rtoi,
    /// §20.5 `$itor`: the operand converted to real (`Value::itor`): an
    /// integral operand exactly as `Value::to_f64` reads it, a real one
    /// rounded to an integer, a zero result positive.
    Itor,
    /// §20.5 `$shortrealtobits`: the operand read as a real, narrowed to
    /// `shortreal`, its IEEE 754 single pattern as a 32-bit integer.
    ShortRealToBits,
    /// §20.5 `$bitstoshortreal`: the operand's low 32 bits read as an IEEE
    /// 754 single (`Value::to_u64`), widened to a real.
    BitsToShortReal,
}

impl RealMathOp {
    /// The operation for a system function name, and its operand count.
    pub fn from_name(name: &str) -> Option<(Self, usize)> {
        use RealMathOp::*;
        Some(match name {
            "$ln" => (Ln, 1),
            "$log10" => (Log10, 1),
            "$log2" => (Log2, 1),
            "$exp" => (Exp, 1),
            "$sqrt" => (Sqrt, 1),
            "$floor" => (Floor, 1),
            "$ceil" => (Ceil, 1),
            "$sin" => (Sin, 1),
            "$cos" => (Cos, 1),
            "$tan" => (Tan, 1),
            "$asin" => (Asin, 1),
            "$acos" => (Acos, 1),
            "$atan" => (Atan, 1),
            "$sinh" => (Sinh, 1),
            "$cosh" => (Cosh, 1),
            "$tanh" => (Tanh, 1),
            "$asinh" => (Asinh, 1),
            "$acosh" => (Acosh, 1),
            "$atanh" => (Atanh, 1),
            "$pow" => (Pow, 2),
            "$atan2" => (Atan2, 2),
            "$hypot" => (Hypot, 2),
            "$bitstoreal" => (BitsToReal, 1),
            "$realtobits" => (RealToBits, 1),
            "$rtoi" => (Rtoi, 1),
            "$itor" => (Itor, 1),
            "$shortrealtobits" => (ShortRealToBits, 1),
            "$bitstoshortreal" => (BitsToShortReal, 1),
            _ => return None,
        })
    }

    /// Whether the result is a real: every operation but the conversions
    /// to an integral result.
    #[inline]
    pub fn result_is_real(self) -> bool {
        self.integral_result().is_none()
    }

    /// The width and signedness of an integral result (§20.5: `$rtoi` is an
    /// `integer`, the bit conversions unsigned vectors); None for a real.
    #[inline]
    pub fn integral_result(self) -> Option<(u32, bool)> {
        match self {
            RealMathOp::RealToBits => Some((64, false)),
            RealMathOp::Rtoi => Some((32, true)),
            RealMathOp::ShortRealToBits => Some((32, false)),
            _ => None,
        }
    }

    /// Whether the operand is read as a bit pattern (`Value::to_u64`)
    /// rather than as a real.
    #[inline]
    pub fn reads_bits(self) -> bool {
        matches!(self, RealMathOp::BitsToReal | RealMathOp::BitsToShortReal)
    }

    /// The result, as the interpreter's system-function arm computes it.
    /// The other §20.5 conversions are not functions of `f64` results; the
    /// VM computes them (`bit_cast`), and here they pass the operand
    /// through.
    #[inline]
    pub fn apply(self, a: f64, b: f64) -> f64 {
        use RealMathOp::*;
        match self {
            Ln => a.ln(),
            Log10 => a.log10(),
            Log2 => a.log2(),
            Exp => a.exp(),
            Sqrt => a.sqrt(),
            Floor => a.floor(),
            Ceil => a.ceil(),
            Sin => a.sin(),
            Cos => a.cos(),
            Tan => a.tan(),
            Asin => a.asin(),
            Acos => a.acos(),
            Atan => a.atan(),
            Sinh => a.sinh(),
            Cosh => a.cosh(),
            Tanh => a.tanh(),
            Asinh => a.asinh(),
            Acosh => a.acosh(),
            Atanh => a.atanh(),
            Pow => a.powf(b),
            Atan2 => a.atan2(b),
            Hypot => a.hypot(b),
            // `Value::itor` of an operand already read as a real: an
            // integral operand's `to_f64` is an integer, which rounding
            // keeps.
            Itor => {
                let i = a.round();
                if i == 0.0 { 0.0 } else { i }
            }
            BitsToReal | RealToBits | Rtoi | ShortRealToBits | BitsToShortReal => a,
        }
    }

    /// The result's register bits from the operands' register bits, as the
    /// two-state executors hold them: a real as its IEEE 754 pattern, an
    /// integral value zero-extended from its width. Computes what `apply`
    /// and `bit_cast` compute for the four-state VM.
    #[inline]
    pub fn apply_bits(self, a: u64, b: u64) -> u64 {
        use RealMathOp::*;
        match self {
            // The pattern passes through unchanged.
            BitsToReal | RealToBits => a,
            BitsToShortReal => (f32::from_bits(a as u32) as f64).to_bits(),
            ShortRealToBits => (f64::from_bits(a) as f32).to_bits() as u64,
            Rtoi => rtoi_bits(f64::from_bits(a)),
            _ => self.apply(f64::from_bits(a), f64::from_bits(b)).to_bits(),
        }
    }

    /// The §20.5 conversions of a register value, as the interpreter's
    /// arms compute them; None for every other operation.
    #[inline]
    pub fn bit_cast(self, v: &Value) -> Option<Value> {
        match self {
            RealMathOp::BitsToReal => {
                Some(Value::from_f64(f64::from_bits(v.to_u64().unwrap_or(0))))
            }
            RealMathOp::RealToBits => Some(Value::from_u64(v.to_f64().to_bits(), 64)),
            RealMathOp::Rtoi => Some(Value::rtoi(v.to_f64())),
            RealMathOp::Itor => Some(v.itor()),
            RealMathOp::ShortRealToBits => {
                Some(Value::from_u64((v.to_f64() as f32).to_bits() as u64, 32))
            }
            RealMathOp::BitsToShortReal => Some(Value::from_f64(f32::from_bits(
                v.to_u64().unwrap_or(0) as u32,
            ) as f64)),
            _ => None,
        }
    }
}

/// §20.5 `$rtoi` as register bits: `Value::rtoi`'s truncation toward zero,
/// 0 outside the 64-bit range (NaN and the infinities included), and the
/// low 32 bits of that integer.
#[inline]
fn rtoi_bits(f: f64) -> u64 {
    let t = f.trunc();
    let i = if (-9.223_372_036_854_775_808e18..9.223_372_036_854_775_808e18).contains(&t) {
        t as i64
    } else {
        0
    };
    i as u64 & 0xFFFF_FFFF
}

/// Payload of `Insn::NbaAssignDelayedReg`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignDelayedRegData {
    pub signal_id: SigId,
    pub value_reg: RegId,
    pub delay_reg: RegId,
    /// The target's assignment width (§10.7), as for `NbaAssign`.
    pub width: u32,
    /// Source span of the delay expression, for the interpreter's
    /// pathological-delay warning.
    pub delay_span: (u32, u32),
}
impl NbaAssignDelayedRegData {
    #[inline]
    pub fn boxed(
        signal_id: SigId,
        value_reg: RegId,
        delay_reg: RegId,
        width: u32,
        delay_span: (u32, u32),
    ) -> Box<Self> {
        Box::new(Self { signal_id, value_reg, delay_reg, width, delay_span })
    }
}

/// Which system function an `Insn::TimeRead` reads (§20.3.1–§20.3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TimeReadKind {
    /// `$time`: 64-bit integer, rounded to the scope's time unit.
    Time,
    /// `$stime`: the low 32 bits of `$time`.
    STime,
    /// `$realtime`: real, in the scope's time unit.
    RealTime,
}

/// The element a `StoreDynElem` writes.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DynStoreOp {
    /// `<collection>[$__xz_vm_index]`: the store's lvalue, whose index reads
    /// the instruction's index register (`Simulator::vm_store_index`).
    pub lvalue: Arc<Expression>,
    /// A store to a member of a packed-struct element (`q[i].m = v`).
    pub member: Option<Box<DynMemberStore>>,
}

/// `q[i].m = v` in a `StoreDynElem`: for an index inside the collection the
/// element is read, the member's bits replaced and the element stored, as
/// the interpreter writes a member of a packed element; any other index
/// takes the interpreter's own store of `lvalue`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DynMemberStore {
    /// `<collection>[$__xz_vm_index].<member>`.
    pub lvalue: Arc<Expression>,
    /// The element read (the collection, its size key and cells).
    pub elem: DynElemOp,
    /// The member's bit offset and width in the element.
    pub offset: u32,
    pub width: u32,
}

/// The collection a `LoadDynElem` reads.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DynElemOp {
    /// The collection, as its `arrays` key.
    pub name: Box<str>,
    /// `<name>.size`, the key its live size is kept under.
    pub size_key: Box<str>,
    /// The placeholder element cells `(first_id, lo, hi)`, if any.
    pub cells: Option<(usize, i64, i64)>,
    /// Context width of the read (the interpreter's x-index default).
    pub ctx_width: u32,
}

const _: () = assert!(std::mem::size_of::<Insn>() <= 16, "Insn grew past 16 bytes");

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadProcessLocalData {
    pub dest: RegId,
    pub name: Box<str>,
}
impl LoadProcessLocalData {
    #[inline]
    pub fn boxed(dest: RegId, name: Box<str>) -> Box<Self> {
        Box::new(Self { dest, name })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreStaticLocalData {
    pub name: Box<str>,
    pub src: RegId,
}
impl StoreStaticLocalData {
    #[inline]
    pub fn boxed(name: Box<str>, src: RegId) -> Box<Self> {
        Box::new(Self { name, src })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignArrayData {
    pub array: Box<ArrayOperand>,
    pub index_reg: RegId,
    pub value_reg: RegId,
    pub width: u32,
}
impl NbaAssignArrayData {
    #[inline]
    pub fn boxed(
        array: Box<ArrayOperand>,
        index_reg: RegId,
        value_reg: RegId,
        width: u32,
    ) -> Box<Self> {
        Box::new(Self {
            array,
            index_reg,
            value_reg,
            width,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignArrayData {
    pub array: Box<ArrayOperand>,
    pub index_reg: RegId,
    pub value_reg: RegId,
    pub width: u32,
}
impl BlockingAssignArrayData {
    #[inline]
    pub fn boxed(
        array: Box<ArrayOperand>,
        index_reg: RegId,
        value_reg: RegId,
        width: u32,
    ) -> Box<Self> {
        Box::new(Self {
            array,
            index_reg,
            value_reg,
            width,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignArrayRangeData {
    pub array: Box<ArrayOperand>,
    pub index_reg: RegId,
    pub hi_reg: RegId,
    pub lo_reg: RegId,
    pub value_reg: RegId,
}
impl NbaAssignArrayRangeData {
    #[inline]
    pub fn boxed(
        array: Box<ArrayOperand>,
        index_reg: RegId,
        hi_reg: RegId,
        lo_reg: RegId,
        value_reg: RegId,
    ) -> Box<Self> {
        Box::new(Self {
            array,
            index_reg,
            hi_reg,
            lo_reg,
            value_reg,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignArrayRangeData {
    pub array: Box<ArrayOperand>,
    pub index_reg: RegId,
    pub hi_reg: RegId,
    pub lo_reg: RegId,
    pub value_reg: RegId,
}
impl BlockingAssignArrayRangeData {
    #[inline]
    pub fn boxed(
        array: Box<ArrayOperand>,
        index_reg: RegId,
        hi_reg: RegId,
        lo_reg: RegId,
        value_reg: RegId,
    ) -> Box<Self> {
        Box::new(Self {
            array,
            index_reg,
            hi_reg,
            lo_reg,
            value_reg,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CallMethodData {
    pub dest: RegId,
    pub handle_reg: RegId,
    pub target: Box<MethodCallTarget>,
    pub arg_start: RegId,
    pub n_args: u32,
    /// §13.5.2: actuals bound BY NAME from the caller's activation frame,
    /// as (argument position, frame formal): a compiled method's formal
    /// stored member-wise there (an unpacked struct), whose register holds
    /// none of it. The call's binder reads the named variable exactly as
    /// an interpreted call would.
    #[serde(default)]
    pub frame_args: Option<Box<[(u32, Box<str>)]>>,
}
impl CallMethodData {
    #[inline]
    pub fn boxed(
        dest: RegId,
        handle_reg: RegId,
        target: Box<MethodCallTarget>,
        arg_start: RegId,
        n_args: u32,
    ) -> Box<Self> {
        Box::new(Self {
            dest,
            handle_reg,
            target,
            arg_start,
            n_args,
            frame_args: None,
        })
    }

    /// Set the actuals bound by name from the caller's frame (`frame_args`).
    #[inline]
    pub fn with_frame_args(mut self: Box<Self>, fa: Option<Box<[(u32, Box<str>)]>>) -> Box<Self> {
        self.frame_args = fa;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CallScopedMethodData {
    pub dest: RegId,
    pub this_reg: RegId,
    pub target: Box<NamePair>,
    pub arg_start: RegId,
    pub n_args: u32,
    /// §13.5.2: actuals bound BY NAME from the caller's activation frame,
    /// as (argument position, frame formal): a compiled method's formal
    /// stored member-wise there (an unpacked struct), whose register holds
    /// none of it. The call's binder reads the named variable exactly as
    /// an interpreted call would.
    #[serde(default)]
    pub frame_args: Option<Box<[(u32, Box<str>)]>>,
}
impl CallScopedMethodData {
    #[inline]
    pub fn boxed(
        dest: RegId,
        this_reg: RegId,
        target: Box<NamePair>,
        arg_start: RegId,
        n_args: u32,
    ) -> Box<Self> {
        Box::new(Self {
            dest,
            this_reg,
            target,
            arg_start,
            n_args,
            frame_args: None,
        })
    }

    /// Set the actuals bound by name from the caller's frame (`frame_args`).
    #[inline]
    pub fn with_frame_args(mut self: Box<Self>, fa: Option<Box<[(u32, Box<str>)]>>) -> Box<Self> {
        self.frame_args = fa;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CallFreeFunctionData {
    // §13.5.2: alias a caller's automatic collection rather than copying a value.
    pub ref_locals: Vec<(usize, String)>,
    pub dest: RegId,
    pub func: Box<Name>,
    pub arg_start: RegId,
    pub n_args: u32,
    /// §23.8, §20.3: for a hierarchical call (`u.f(...)`), the callee's
    /// instance scope, which names resolve in and whose timescale `$time`
    /// and delays use for the call, as the interpreter's scoped dispatch
    /// arranges. `None` for every other call.
    #[serde(default)]
    pub scope: Option<Box<str>>,
}
impl CallFreeFunctionData {
    #[inline]
    pub fn boxed(dest: RegId, func: Box<Name>, arg_start: RegId, n_args: u32) -> Box<Self> {
        Box::new(Self {
            ref_locals: Vec::new(),
            dest,
            func,
            arg_start,
            n_args,
            scope: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConstructObjectData {
    pub dest: RegId,
    pub class: Box<Name>,
    pub arg_start: RegId,
    pub n_args: u32,
}
impl ConstructObjectData {
    #[inline]
    pub fn boxed(dest: RegId, class: Box<Name>, arg_start: RegId, n_args: u32) -> Box<Self> {
        Box::new(Self {
            dest,
            class,
            arg_start,
            n_args,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StaticReceiver {
    Plain,
    MemberTypedef(Box<str>),
    Specialized(Box<str>),
    /// Specialization text and caller properties passed as live lvalues.
    SpecializedMembers(Box<str>, Box<[Name]>),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CallStaticScopedData {
    pub receiver: StaticReceiver,
    pub dest: RegId,
    pub target: Box<NamePair>,
    pub arg_start: RegId,
    pub n_args: u32,
}
impl CallStaticScopedData {
    #[inline]
    pub fn boxed(dest: RegId, target: Box<NamePair>, arg_start: RegId, n_args: u32) -> Box<Self> {
        Box::new(Self {
            receiver: StaticReceiver::Plain,
            dest,
            target,
            arg_start,
            n_args,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CallCollMethodData {
    pub row_push: Option<bool>,
    pub dest: RegId,
    pub handle_reg: RegId,
    pub target: Box<NamePair>,
    pub arg_start: RegId,
    pub n_args: u32,
    pub bare: u8,
}
impl CallCollMethodData {
    #[inline]
    pub fn boxed(
        dest: RegId,
        handle_reg: RegId,
        target: Box<NamePair>,
        arg_start: RegId,
        n_args: u32,
        bare: u8,
    ) -> Box<Self> {
        Box::new(Self {
            dest,
            handle_reg,
            target,
            arg_start,
            n_args,
            row_push: None,
            bare,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadCollElemData {
    pub fixed_prefix: Option<Box<[RegId]>>,
    pub row: Option<RegId>,
    pub projection: Option<(Box<str>, bool)>,
    pub dest: RegId,
    pub handle_reg: RegId,
    pub member: Box<str>,
    pub index_reg: RegId,
}
impl LoadCollElemData {
    #[inline]
    pub fn boxed(
        dest: RegId,
        handle_reg: RegId,
        member: Box<str>,
        index_reg: RegId,
    ) -> Box<Self> {
        Box::new(Self {
            fixed_prefix: None,
            row: None,
            projection: None,
            dest,
            handle_reg,
            member,
            index_reg,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PackedElemUpdate {
    pub original: RegId,
    pub select: RegId,
    pub left: i64,
    pub right: i64,
    pub stride: u32,
    pub count: u32,
    pub down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreCollElemData {
    pub fixed_prefix: Option<Box<[RegId]>>,
    pub packed: Option<PackedElemUpdate>,
    pub handle_reg: RegId,
    pub member: Box<str>,
    pub index_reg: RegId,
    pub value_reg: RegId,
}
impl StoreCollElemData {
    #[inline]
    pub fn boxed(
        handle_reg: RegId,
        member: Box<str>,
        index_reg: RegId,
        value_reg: RegId,
    ) -> Box<Self> {
        Box::new(Self {
            fixed_prefix: None,
            handle_reg,
            member,
            index_reg,
            value_reg,
            packed: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ForeachKeysData {
    pub row: Option<RegId>,
    pub slot: u32,
    pub handle_reg: RegId,
    pub member: Box<str>,
}
impl ForeachKeysData {
    #[inline]
    pub fn boxed(slot: u32, handle_reg: RegId, member: Box<str>) -> Box<Self> {
        Box::new(Self {
            row: None,
            slot,
            handle_reg,
            member,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AssignPendingCollData {
    pub key: Box<str>,
    pub src: RegId,
}
impl AssignPendingCollData {
    #[inline]
    pub fn boxed(key: Box<str>, src: RegId) -> Box<Self> {
        Box::new(Self { key, src })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignConstData {
    pub signal_id: SigId,
    pub val: Box<Value>,
    pub width: u32,
}
impl NbaAssignConstData {
    #[inline]
    pub fn boxed(signal_id: SigId, val: Box<Value>, width: u32) -> Box<Self> {
        Box::new(Self {
            signal_id,
            val,
            width,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignArrayReadData {
    pub dst_sig: SigId,
    pub array: Box<ArrayOperand>,
    pub idx_sig: SigId,
    pub width: u32,
}
impl NbaAssignArrayReadData {
    #[inline]
    pub fn boxed(
        dst_sig: SigId,
        array: Box<ArrayOperand>,
        idx_sig: SigId,
        width: u32,
    ) -> Box<Self> {
        Box::new(Self {
            dst_sig,
            array,
            idx_sig,
            width,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CmpBranchConstData {
    pub kind: BinOpConstKind,
    pub src: RegId,
    pub val: Box<Value>,
    pub tmp: RegId,
    pub target: u32,
}
impl CmpBranchConstData {
    #[inline]
    pub fn boxed(
        kind: BinOpConstKind,
        src: RegId,
        val: Box<Value>,
        tmp: RegId,
        target: u32,
    ) -> Box<Self> {
        Box::new(Self {
            kind,
            src,
            val,
            tmp,
            target,
        })
    }
}

/// Payload of `Insn::CmpBranch`: fused compare + branch.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CmpBranchData {
    pub kind: CmpKind,
    pub l: RegId,
    pub r: RegId,
    pub r#tmp: RegId,
    pub target: u32,
}
impl CmpBranchData {
    #[inline]
    pub fn boxed(kind: CmpKind, l: RegId, r: RegId, r#tmp: RegId, target: u32) -> Box<Self> {
        Box::new(Self { kind, l, r, r#tmp, target })
    }
}

/// Payload of `Insn::StrOp`: native string op over register operands.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StrOpData {
    pub dest: RegId,
    pub kind: StrOpKind,
    pub args: Box<Vec<RegId>>,
}
impl StrOpData {
    #[inline]
    pub fn boxed(dest: RegId, kind: StrOpKind, args: Box<Vec<RegId>>) -> Box<Self> {
        Box::new(Self { dest, kind, args })
    }
}

/// Payload of `Insn::RangeSelect`: dest = base[left:right].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RangeSelectData {
    pub dest: RegId,
    pub base: RegId,
    pub left: RegId,
    pub right: RegId,
    /// Declared width of the selected element; 0 when the bounds are the
    /// only width information available at compile time.
    #[serde(default)]
    pub width: u32,
}
impl RangeSelectData {
    #[inline]
    pub fn boxed(dest: RegId, base: RegId, left: RegId, right: RegId, width: u32) -> Box<Self> {
        Box::new(Self { dest, base, left, right, width })
    }
}

/// Payload of `Insn::RangeSelectW`: indexed part-select with constant width.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RangeSelectWData {
    pub dest: RegId,
    pub base: RegId,
    pub idx: RegId,
    pub width: u32,
    pub up: bool,
}
impl RangeSelectWData {
    #[inline]
    pub fn boxed(dest: RegId, base: RegId, idx: RegId, width: u32, up: bool) -> Box<Self> {
        Box::new(Self { dest, base, idx, width, up })
    }
}

/// Payload of `Insn::RangeSelectConst`: dest = base[left:right] const bounds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RangeSelectConstData {
    pub dest: RegId,
    pub base: RegId,
    pub left: u32,
    pub right: u32,
}
impl RangeSelectConstData {
    #[inline]
    pub fn boxed(dest: RegId, base: RegId, left: u32, right: u32) -> Box<Self> {
        Box::new(Self { dest, base, left, right })
    }
}

/// Result semantics for an unknown conditional (§11.4.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SelectKind {
    Bits,
    String,
    ClassHandle,
}

impl SelectKind {
    #[inline]
    pub fn merge_unknown(self, then_value: &Value, else_value: &Value) -> Value {
        match self {
            Self::Bits => then_value.merge_unknown(else_value),
            Self::String => then_value.merge_unknown_string(else_value),
            Self::ClassHandle => then_value.merge_unknown_class_handle(else_value),
        }
    }
}

/// Payload of `Insn::Select`: dest = cond ? then : else (4-state).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelectData {
    pub dest: RegId,
    pub cond: RegId,
    pub r#then: RegId,
    pub r#else: RegId,
    pub kind: SelectKind,
}
impl SelectData {
    #[inline]
    pub fn boxed(dest: RegId, cond: RegId, r#then: RegId, r#else: RegId) -> Box<Self> {
        Box::new(Self {
            dest,
            cond,
            r#then,
            r#else,
            kind: SelectKind::Bits,
        })
    }
}

/// Payload of `Insn::NbaAssignRange`: signal_table[id][hi:lo] <= reg.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignRangeData {
    pub signal_id: SigId,
    pub hi: u32,
    pub lo: u32,
    pub value_reg: RegId,
}
impl NbaAssignRangeData {
    #[inline]
    pub fn boxed(signal_id: SigId, hi: u32, lo: u32, value_reg: RegId) -> Box<Self> {
        Box::new(Self { signal_id, hi, lo, value_reg })
    }
}

/// Payload of `Insn::NbaAssignRangeDyn`: signal_table[id][hi_reg:lo_reg] <= reg.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NbaAssignRangeDynData {
    pub signal_id: SigId,
    pub hi_reg: RegId,
    pub lo_reg: RegId,
    pub value_reg: RegId,
}
impl NbaAssignRangeDynData {
    #[inline]
    pub fn boxed(signal_id: SigId, hi_reg: RegId, lo_reg: RegId, value_reg: RegId) -> Box<Self> {
        Box::new(Self { signal_id, hi_reg, lo_reg, value_reg })
    }
}

/// Payload of `Insn::BlockingAssignRange`: signal_table[id][hi:lo] = reg.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignRangeData {
    pub signal_id: SigId,
    pub hi: u32,
    pub lo: u32,
    pub value_reg: RegId,
}
impl BlockingAssignRangeData {
    #[inline]
    pub fn boxed(signal_id: SigId, hi: u32, lo: u32, value_reg: RegId) -> Box<Self> {
        Box::new(Self { signal_id, hi, lo, value_reg })
    }
}

/// Payload of `Insn::BlockingAssignRangeDyn`: signal_table[id][hi_reg:lo_reg] = reg.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignRangeDynData {
    pub signal_id: SigId,
    pub hi_reg: RegId,
    pub lo_reg: RegId,
    pub value_reg: RegId,
}
impl BlockingAssignRangeDynData {
    #[inline]
    pub fn boxed(signal_id: SigId, hi_reg: RegId, lo_reg: RegId, value_reg: RegId) -> Box<Self> {
        Box::new(Self { signal_id, hi_reg, lo_reg, value_reg })
    }
}

/// Payload of `Insn::LoadArrayElem`: dest = array[index_reg].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadArrayElemData {
    pub dest: RegId,
    pub array: Box<ArrayOperand>,
    pub index_reg: RegId,
}
impl LoadArrayElemData {
    #[inline]
    pub fn boxed(dest: RegId, array: Box<ArrayOperand>, index_reg: RegId) -> Box<Self> {
        Box::new(Self { dest, array, index_reg })
    }
}

/// Payload of `Insn::EvalExprFallback`: interpret one AST expression.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EvalExprFallbackData {
    pub fallback: Box<(Arc<Expression>, Arc<str>, FbLocals)>,
    pub dest: RegId,
    pub width: u32,
}
impl EvalExprFallbackData {
    #[inline]
    pub fn boxed(
        fallback: Box<(Arc<Expression>, Arc<str>, FbLocals)>,
        dest: RegId,
        width: u32,
    ) -> Box<Self> {
        Box::new(Self { fallback, dest, width })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CellStorage {
    Assoc,
    StaticCollection,
    FixedNd(usize),
    IndexedField,
    ScalarField(bool),
    Object,
    Fixed,
    Sequence,
    Static(String),
    StaticFixed(String),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StructShape {
    pub storage: CellStorage,
    pub fields: Vec<(String, u32, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StructCell {
    pub storage: CellStorage,
    pub member: String,
    pub index: Option<RegId>,
}

/// Class-member field/slot operand for `LoadClassMember`/`StoreClassMember`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClassMemberData {
    pub cell: Option<Box<StructCell>>,
    /// Positional `reg0`: destination for `LoadClassMember`, handle for
    /// `StoreClassMember`. Positional `reg1`: handle for `LoadClassMember`,
    /// value for `StoreClassMember`. Names are shared between the two
    /// variants, so read per-variant at the match site.
    pub reg0: RegId,
    pub reg1: RegId,
    pub r#ref: ClassMemberRef,
}
impl ClassMemberData {
    #[inline]
    pub fn boxed(reg0: RegId, reg1: RegId, r#ref: ClassMemberRef) -> Box<Self> {
        Box::new(Self {
            reg0,
            reg1,
            r#ref,
            cell: None,
        })
    }
}

/// Payload of `Insn::Cast`. `src` is the register holding the value being
/// cast; `dest` is the register the cast result is written to.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CastData {
    pub insn: Box<CastInsn>,
    pub src: RegId,
    pub dest: RegId,
}
impl CastData {
    #[inline]
    pub fn boxed(insn: Box<CastInsn>, src: RegId, dest: RegId) -> Box<Self> {
        Box::new(Self { insn, src, dest })
    }
}

/// Payload of `Insn::LoadSignalRange`: dest = signal_table[sig][left:right].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadSignalRangeData {
    pub dest: RegId,
    pub signal_id: SigId,
    pub left: u32,
    pub right: u32,
}
impl LoadSignalRangeData {
    #[inline]
    pub fn boxed(dest: RegId, signal_id: SigId, left: u32, right: u32) -> Box<Self> {
        Box::new(Self { dest, signal_id, left, right })
    }
}

/// Payload of `Insn::LoadSignalRangeDyn`: dest = signal_table[sig][lo_reg +: width].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadSignalRangeDynData {
    pub dest: RegId,
    pub signal_id: SigId,
    pub lo_reg: RegId,
    pub width: u32,
}
impl LoadSignalRangeDynData {
    #[inline]
    pub fn boxed(dest: RegId, signal_id: SigId, lo_reg: RegId, width: u32) -> Box<Self> {
        Box::new(Self { dest, signal_id, lo_reg, width })
    }
}

/// Payload of `Insn::BinOpConst`: dst = src OP const.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BinOpConstData {
    pub dest: RegId,
    pub src: RegId,
    pub val: Box<Value>,
    pub kind: BinOpConstKind,
}
impl BinOpConstData {
    #[inline]
    pub fn boxed(dest: RegId, src: RegId, val: Box<Value>, kind: BinOpConstKind) -> Box<Self> {
        Box::new(Self { dest, src, val, kind })
    }
}

/// Payload of `Insn::LoadDynElem`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LoadDynElemData {
    pub dest: RegId,
    pub op: Box<DynElemOp>,
    pub index_reg: RegId,
}
impl LoadDynElemData {
    #[inline]
    pub fn boxed(dest: RegId, op: Box<DynElemOp>, index_reg: RegId) -> Box<Self> {
        Box::new(Self { dest, op, index_reg })
    }
}

/// Payload of `Insn::StoreDynElem`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StoreDynElemData {
    pub op: Box<DynStoreOp>,
    pub index_reg: RegId,
    pub value_reg: RegId,
}
impl StoreDynElemData {
    #[inline]
    pub fn boxed(op: Box<DynStoreOp>, index_reg: RegId, value_reg: RegId) -> Box<Self> {
        Box::new(Self { op, index_reg, value_reg })
    }
}

/// Payload of `Insn::BlockingAssignDelayed`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignDelayedData {
    pub signal_id: SigId,
    pub value_reg: RegId,
    pub delay: u64,
}
impl BlockingAssignDelayedData {
    /// `delay` of the store of a net that a run-time `$sdf_annotate` delayed
    /// after the store was compiled (§32.9): the store looks the annotated
    /// delay up each time it executes.
    pub const ANNOTATED: u64 = u64::MAX;

    #[inline]
    pub fn boxed(signal_id: SigId, value_reg: RegId, delay: u64) -> Box<Self> {
        Box::new(Self { signal_id, value_reg, delay })
    }
}

/// Payload of `Insn::BlockingAssignDelayedReg`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignDelayedRegData {
    pub signal_id: SigId,
    pub value_reg: RegId,
    pub delay_reg: RegId,
    pub precision_diff: i32,
}
impl BlockingAssignDelayedRegData {
    #[inline]
    pub fn boxed(
        signal_id: SigId,
        value_reg: RegId,
        delay_reg: RegId,
        precision_diff: i32,
    ) -> Box<Self> {
        Box::new(Self { signal_id, value_reg, delay_reg, precision_diff })
    }
}

/// Payload of `Insn::BlockingAssignDelayedSliceReg`: bits `lo .. lo + width`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockingAssignDelayedSliceRegData {
    pub signal_id: SigId,
    pub value_reg: RegId,
    pub delay_reg: RegId,
    pub lo: u16,
    pub width: u16,
    pub precision_diff: i32,
}
impl BlockingAssignDelayedSliceRegData {
    /// `precision_diff` of a store whose delay is the net's annotated one, as
    /// for `BlockingAssignDelayedData::ANNOTATED`; `delay_reg` is not used.
    pub const ANNOTATED: i32 = i32::MIN;

    #[inline]
    pub fn boxed(
        signal_id: SigId,
        value_reg: RegId,
        delay_reg: RegId,
        lo: u16,
        width: u16,
        precision_diff: i32,
    ) -> Box<Self> {
        Box::new(Self { signal_id, value_reg, delay_reg, lo, width, precision_diff })
    }
}

/// Pre-resolved unpacked-array addressing embedded in bytecode. The name is
/// retained for diagnostics and the rare unresolved fallback, while normal
/// execution uses only the dense base/range fields.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ArrayOperand {
    Dense {
        name: String,
        first_id: usize,
        lo: i64,
        hi: i64,
        #[serde(default)]
        elem_w: u32,
        #[serde(default)]
        elem_signed: bool,
        #[serde(default)]
        elem_two_state: bool,
        /// §7.4.6, Table 7-1: the element type reads `null` at an invalid
        /// index (a class handle or chandle), not `'X`.
        #[serde(default)]
        elem_null_default: bool,
    },
    Named(String),
}

impl ArrayOperand {
    pub fn name(&self) -> &str {
        match self {
            Self::Dense { name, .. } | Self::Named(name) => name,
        }
    }

    #[inline(always)]
    pub fn elem_two_state(&self) -> bool {
        match self {
            Self::Dense { elem_two_state, .. } => *elem_two_state,
            Self::Named(_) => false,
        }
    }

    /// §7.4.6, Table 7-1: whether an invalid-index element read is the
    /// all-zero value — a 2-state element's `'0` or a handle element's
    /// `null` — rather than `'X`.
    #[inline(always)]
    pub fn elem_miss_is_zero(&self) -> bool {
        match self {
            Self::Dense {
                elem_two_state,
                elem_null_default,
                ..
            } => *elem_two_state || *elem_null_default,
            Self::Named(_) => false,
        }
    }
}

/// class-perf Step 9c: the assignment route for a `$cast` destination.
/// Selects how the exec arm stores the (type-checked) source value so the
/// write lands where the AST path's `assign_value` would put it.
/// One boxed name — a thin (8 B) handle to a heap string, for variants
/// whose payload would otherwise blow the 24 B `Insn` footprint (a bare
/// `Box<str>` is a 16 B fat pointer).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Name(pub Box<str>);

/// Target metadata for `Insn::CallMethod` — carries the method name plus the
/// optional compile-time declared receiver class so virtual calls with omitted
/// default arguments resolve defaults from the static handle type (§8.20).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MethodCallTarget {
    pub method: Box<str>,
    pub static_class: Option<Box<str>>,
    /// Cached dense method-name slot index (`0` = uncached, `slot + 1` = cached).
    #[serde(skip)]
    pub vslot_plus1: std::cell::Cell<u16>,
    /// Cached constant default-argument table resolved from `static_class` (§8.20).
    #[serde(skip)]
    pub static_const_defaults:
        std::cell::RefCell<Option<Option<std::rc::Rc<[Option<Value>]>>>>,
}

/// One boxed `(name, name)` pair — the 2-string payloads of the class
/// call/static insns. Grouping them keeps `Insn` within 16 B: two separate
/// `Box<str>` fat pointers cost 32 B of inline payload.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NamePair(pub Box<str>, pub Box<str>);

/// Boxed payload of `Insn::Cast` — keeps the `Insn` enum inside its
/// 24-byte footprint (`CastDest::Member` carries a fat `Box<str>`, so an
/// unboxed `CastDest + Box<Expression> + bool` payload would grow every
/// instruction in every block to 48 B).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CastInsn {
    pub dest: CastDest,
    pub expr: Box<Expression>,
    pub stmt_form: bool,
    /// class-perf P2: the dest local's DECLARED class, threaded through
    /// for nested-block handle locals the runtime overlay never typed
    /// (`begin my_comp tmp; ... $cast(tmp, parent)`). The executor uses
    /// it as the cast's destination type instead of the overlay lookup.
    pub decl_class: Option<Box<str>>,
    /// Source expression of `$cast(dest, src)` so null-valued variables
    /// of incompatible class types can be distinguished from literal `null`
    /// (§8.16).
    pub src_expr: Box<Expression>,
    /// Declared class of `src` when it is a simple local handle whose type
    /// is known at compile time without `#` specialization.
    pub src_decl_class: Option<Box<str>>,
    /// Cached `ClassMetaId + 1` (`0` = uncached, `u32::MAX` = slow path) for O(1) `$cast`.
    #[serde(skip)]
    pub cached_dest_meta: std::cell::Cell<u32>,
    /// `type_tables_gen` at which `cached_dest_meta` was populated.
    #[serde(skip)]
    pub cached_gen: std::cell::Cell<u64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum CastDest {
    /// Register-backed formal / top-level local: assign into this VM
    /// register with the frame arm's fit (resize against the slot's
    /// current width / realness — the interpreter frame itself is stale
    /// during compiled exec and must not be written).
    Reg(RegId),
    /// Class member: (handle_reg, field) — `fit_class_prop` + heap insert,
    /// byte-identical to `StoreClassMember`.
    Member(RegId, Box<str>),
    /// Any other bare dest (module-scope variable, `this`-member, static
    /// cell): the carried dest AST is handed to `assign_value`, whose name
    /// resolution reads LIVE state during compiled exec. Admitted only for
    /// bare names — a dotted dest whose base is a register-backed local
    /// would make `assign_value` evaluate the stale frame.
    Scope,
}

impl CompiledBlock {
    /// True when any instruction embeds a `SigId`. Signal ids are stable
    /// only within one elaboration of one design, so a method block that
    /// carries them is NEVER written to the persistent method cache (a hit
    /// from another design would read a different signal). The match is
    /// exhaustive over `Insn`: a new signal-carrying variant must be listed
    /// here or the write guard silently stops covering it.
    pub fn carries_sig_id(&self) -> bool {
        self.instructions.iter().any(|i| i.carries_sig_id())
    }
}

impl Insn {
    pub fn carries_sig_id(&self) -> bool {
        use Insn::*;
        matches!(
            self,
            LoadSignal(..)
                | LoadSignalSigned(..)
                | BlockingAssignString(..)
                | NbaAssign(..)
                | NbaAssignRange(..)
                | NbaAssignRangeDyn(..)
                | NbaAssignBitDyn(..)
                | BlockingAssign(..)
                | BlockingAssignDelayed(..)
                | BlockingAssignDelayedReg(..)
                | BlockingAssignDelayedSliceReg(..)
                | BlockingAssignRange(..)
                | BlockingAssignRangeDyn(..)
                | BlockingAssignBitDyn(..)
                | LoadSignalRange(..)
                | LoadSignalRangeDyn(..)
                | LoadSignalBit(..)
                | NbaAssignConst(..)
                | BranchIfSignalFalse(..)
                | NbaAssignArrayRead(..)
                | NbaAssignDelayedReg(..)
        )
    }

    /// Whether this instruction transfers control to a block-relative
    /// instruction index: the plain and fused branch forms and the jump
    /// tables. A pass that appends one block's instructions after another's
    /// must relocate every such target or keep the block out.
    pub fn is_branch(&self) -> bool {
        use Insn::*;
        matches!(
            self,
            Jump(..)
                | BranchIfFalse(..)
                | BranchUnlessZero(..)
                | BranchIfSignalFalse(..)
                | CmpBranch(..)
                | CmpBranchConst(..)
                | CaseJump(..)
                | CaseMaskJump(..)
        )
    }

    /// Shift every branch target of this instruction by `ib` (the index at
    /// which its block now starts in a concatenated stream), leaving the
    /// registers alone. Covers every form `is_branch` names.
    pub fn offset_branch_targets(&mut self, ib: u32) {
        use Insn::*;
        match self {
            Jump(t)
            | BranchIfFalse(_, t)
            | BranchUnlessZero(_, t)
            | BranchIfSignalFalse(_, t, _) => *t += ib,
            CmpBranch(d) => d.target += ib,
            CmpBranchConst(d) => d.target += ib,
            CaseJump(_, jump) => {
                for t in &mut jump.table {
                    *t += ib;
                }
                jump.default += ib;
            }
            CaseMaskJump(_, jump) => {
                for t in &mut jump.table {
                    *t += ib;
                }
                jump.xz_path += ib;
            }
            _ => {}
        }
    }
}

impl Insn {
    /// Region fusion (`build_comb_entries`): shift every register operand by
    /// `rb` and every branch target by `ib` so one member block can be
    /// appended after another WITHOUT register collisions — the two-state
    /// lowering tracks one static width per register, so reusing a slot at a
    /// different width would knock the whole fused block off the fast path.
    /// Returns false for variants fusion must not carry (interpreter escapes,
    /// masked jump tables, process-local reads). Callers also apply their own
    /// side-effect and scheduling admission guards.
    pub fn offset_regs_and_targets(&mut self, rb: RegId, ib: u32) -> bool {
        use Insn::*;
        match self {
            Nop | CovHit(_) => {}
            BinOpConstAdd2(a) => {
                a.d1 += rb;
                a.s1 += rb;
                a.d2 += rb;
                a.s2 += rb;
            }
            Jump(t) => *t += ib,
            BranchIfSignalFalse(_, t, _) => *t += ib,
            BranchIfFalse(a, t) | BranchUnlessZero(a, t) => {
                *a += rb;
                *t += ib;
            }
            CmpBranch(d) => {
                d.l += rb;
                d.r += rb;
                d.r#tmp += rb;
                d.target += ib;
            }
            CmpBranchConst(d) => {
                d.src += rb;
                d.tmp += rb;
                d.target += ib;
            }
            // §12.5: arm entries, holes and the no-match/unknown path all
            // refer to this block's local instruction coordinates. Relocate
            // every target, including an exit that becomes the next member's
            // entry, so dense cases retain NBA-only edge-block merging.
            CaseJump(selector, jump) => {
                *selector += rb;
                for target in &mut jump.table {
                    *target += ib;
                }
                jump.default += ib;
            }
            LoadConst(a, _)
            | Resize(a, _)
            | SetSigned(a)
            | ClearSigned(a)
            | DropXz(a)
            | RealToInt(a)
            | LoadSignal(a, _)
            | LoadSignalSigned(a, _)
            | LoadSignalBit(a, _, _)
            | BlockingAssign(_, a, _)
            | BlockingAssignString(_, a) => *a += rb,
            BlockingAssignDelayedReg(d) => {
                d.value_reg += rb;
                d.delay_reg += rb;
            }
            BlockingAssignDelayedSliceReg(d) => {
                d.value_reg += rb;
                d.delay_reg += rb;
            }
            LoadSignalRange(d) => {
                d.dest += rb;
            }
            LoadSignalRangeDyn(d) => {
                d.dest += rb;
                d.lo_reg += rb;
            }
            Move(a, b)
            | MoveResize(a, b, _)
            | BitNot(a, b)
            | LogNot(a, b)
            | Negate(a, b)
            | ReduceAnd(a, b)
            | ReduceOr(a, b)
            | ReduceXor(a, b)
            | Replicate(a, b, _)
            | BitSelectConst(a, b, _)
            | BlockingAssignBitDyn(_, a, b) => {
                *a += rb;
                *b += rb;
            }
            RangeSelectConst(d) => {
                d.dest += rb;
                d.base += rb;
            }
            CaseLut(d) => {
                d.dest += rb;
                d.base += rb;
            }
            BinOpConst(d) => {
                d.dest += rb;
                d.src += rb;
            }
            LoadArrayElem(d) => {
                d.dest += rb;
                d.index_reg += rb;
            }
            LoadDynElem(d) => {
                d.dest += rb;
                d.index_reg += rb;
            }
            NewSequence(..) | AppendStruct(..) | DynamicBits(..) | Urandom(..) | FlushChannels(..)
            | ClassParameter(..) => return false,
            BitQuery(d, s, _) => {
                *d += rb;
                *s += rb;
            }
            LoadClassMember(d) => {
                if let Some(idx) = d.cell.as_mut().and_then(|c| c.index.as_mut()) {
                    *idx += rb;
                }
                d.reg0 += rb;
                d.reg1 += rb;
            }
            StoreClassMember(d) => {
                if let Some(idx) = d.cell.as_mut().and_then(|c| c.index.as_mut()) {
                    *idx += rb;
                }
                d.reg0 += rb;
                d.reg1 += rb;
            }
            BlockingAssignRange(d) => {
                d.value_reg += rb;
            }
            BlockingAssignDelayed(d) => {
                d.value_reg += rb;
            }
            BlockingAssignArray(d) => {
                d.index_reg += rb;
                d.value_reg += rb;
            }
            Add(a, b, c)
            | Sub(a, b, c)
            | Mul(a, b, c)
            | Div(a, b, c)
            | Mod(a, b, c)
            | Pow(a, b, c)
            | BitAnd(a, b, c)
            | BitOr(a, b, c)
            | BitXor(a, b, c)
            | BitXnor(a, b, c)
            | LogAnd(a, b, c)
            | LogOr(a, b, c)
            | Eq(a, b, c)
            | Neq(a, b, c)
            | CaseEq(a, b, c)
            | CasezEq(a, b, c)
            | CasexEq(a, b, c)
            | Lt(a, b, c)
            | Leq(a, b, c)
            | Gt(a, b, c)
            | InsideEq(a, b, c)
            | Geq(a, b, c)
            | Shl(a, b, c)
            | Shr(a, b, c)
            | AShr(a, b, c)
            | BitSelect(a, b, c) => {
                *a += rb;
                *b += rb;
                *c += rb;
            }
            BlockingAssignRangeDyn(d) => {
                d.hi_reg += rb;
                d.lo_reg += rb;
                d.value_reg += rb;
            }
            // `$cast`: rebase the result register, the source register and
            // whichever register the route targets (dest slot or handle).
            Cast(d) => {
                match &mut d.insn.dest {
                    CastDest::Reg(dr) => *dr += rb,
                    CastDest::Member(h, _) => *h += rb,
                    CastDest::Scope => {}
                }
                d.dest += rb;
                d.src += rb;
            }
            Select(d) => {
                d.dest += rb;
                d.cond += rb;
                d.r#then += rb;
                d.r#else += rb;
            }
            RangeSelect(d) => {
                d.dest += rb;
                d.base += rb;
                d.left += rb;
                d.right += rb;
            }
            BlockingAssignArrayRange(d) => {
                d.index_reg += rb;
                d.hi_reg += rb;
                d.lo_reg += rb;
                d.value_reg += rb;
            }
            // Compiled foreach: the key slot is an ARENA index, not a
            // register — only the var register rebases. No branch targets.
            ForeachKeys(d) => {
                if d.handle_reg != 0 {
                    d.handle_reg += rb;
                }
                if let Some(r) = &mut d.row {
                    *r += rb;
                }
            }
            ForeachNext(o, _, v) => {
                *o += rb;
                *v += rb;
            }
            // The collection-return hand-off reads a contiguous arg range
            // (no rebasing needed beyond the range itself — the base is an
            // absolute slot like CallFreeFunction's).
            RetCollection(_, _) | CopyLocalQueue(_) => {}
            RangeSelectW(d) => {
                d.dest += rb;
                d.base += rb;
                d.idx += rb;
            }
            Concat(a, v) => {
                *a += rb;
                for r in v.iter_mut() {
                    *r += rb;
                }
            }
            StrOp(d) => {
                d.dest += rb;
                for r in d.args.iter_mut() {
                    *r += rb;
                }
            }
            // NBA stores carry registers but never branch targets, so they
            // rebase like any other operand. (Comb-region fusion refuses NBA
            // members through its own `insn_ok` gate, so admitting them here
            // does not loosen that pass; edge-block merging needs them —
            // a flop body is NBAs and nothing else.)
            NbaAssign(_, a, _) => *a += rb,
            NbaAssignConst(..) => {}
            NbaAssignRange(d) => d.value_reg += rb,
            NbaAssignRangeDyn(d) => {
                d.hi_reg += rb;
                d.lo_reg += rb;
                d.value_reg += rb;
            }
            NbaAssignBitDyn(_, a, b) => {
                *a += rb;
                *b += rb;
            }
            NbaAssignArray(d) => {
                d.index_reg += rb;
                d.value_reg += rb;
            }
            NbaAssignArrayRange(d) => {
                d.index_reg += rb;
                d.hi_reg += rb;
                d.lo_reg += rb;
                d.value_reg += rb;
            }
            // Signal-to-signal fused array read: no registers at all.
            NbaAssignArrayRead(..) => {}
            // Step 9g: a static-property READ has exactly one register (its
            // destination); a static STORE / object construction is
            // non-offsettable (side effects / interpreter re-entry).
            LoadClassStatic(a, _) => *a += rb,
            LoadProcessLocal(..)
            | LoadStaticLocal(..)
            | StoreStaticLocal(..)
            | MethodStaticUnset(..)
            | LoadMethodStatic(..)
            | StoreMethodStatic(..)
            | LoadProcessStatus(..)
            | Format(..)
            | CaseMaskJump(..)
            | StmtFallback(..)
            | InitLocalColl(..)
            | WaitDelayReg(..)
            | WaitEdge(..)
            | CallMethod(..)
            | CallCollMethod(..)
            | LoadCollElem(..)
            | NbaMember(..)
            | StoreCollElem(..)
            | CallScopedMethod(..)
            | StoreClassStatic(..)
            | ConstructObject(..)
            | ShallowCopy(..)
            | CallStaticScoped(..)
            | CallFreeFunction(..)
            | QueuePop(..)
            | StoreDynElem(..)
            | AssignPendingColl(..)
            | AssertImm(..)
            | QualViolation(..)
            | QualCheck(..)
            | EvalExprFallback(..)
            | ScopedTime(..)
            | ConcatMemberQueues(..)
            | TriggerMember(..)
            | TimeRead(..)
            | RealMath(..)
            | NbaAssignDelayedReg(..)
            | LoadVifSignal(..)
            | FormatWrite(..)
            | FrameArray(..) => return false,
        }
        true
    }
}

/// Opcode name only (no operands) — used by the settle profiler to aggregate
/// continuous-assignment RHS shapes across entries. Operands differ per
/// instance; the SHAPE is what a fused fast path would have to match.
pub fn insn_opcode_name(i: &Insn) -> &'static str {
    match i {
        Insn::LoadConst(..) => "Const",
        Insn::AssertImm(..) => "AssertImm",
        Insn::QualViolation(..) => "QualViolation",
        Insn::QualCheck(..) => "QualCheck",
        Insn::LoadSignal(..) => "Load",
        Insn::LoadSignalSigned(..) => "LoadS",
        Insn::LoadProcessLocal(..) => "LoadLocal",
        Insn::LoadProcessStatus(..) => "ProcStatus",
        Insn::Resize(..) => "Resize",
        Insn::Add(..) => "Add",
        Insn::Sub(..) => "Sub",
        Insn::Mul(..) => "Mul",
        Insn::Div(..) => "Div",
        Insn::Mod(..) => "Mod",
        Insn::BitAnd(..) => "And",
        Insn::BitOr(..) => "Or",
        Insn::BitXor(..) => "Xor",
        Insn::BitXnor(..) => "Xnor",
        Insn::LogAnd(..) => "LAnd",
        Insn::LogOr(..) => "LOr",
        Insn::Eq(..) => "Eq",
        Insn::Neq(..) => "Neq",
        Insn::CaseEq(..) => "CaseEq",
        Insn::CaseLut(..) => "CaseLut",
        Insn::CaseJump(..) => "CaseJump",
        Insn::CaseMaskJump(..) => "CaseMaskJump",
        Insn::Format(..) => "Format",
        Insn::StrOp(..) => "StrOp",
        Insn::BlockingAssignString(..) => "BlockingAssignString",
        Insn::CasezEq(..) => "CasezEq",
        Insn::CasexEq(..) => "CasexEq",
        Insn::Lt(..) => "Lt",
        Insn::Leq(..) => "Leq",
        Insn::Gt(..) => "Gt",
        Insn::Geq(..) => "Geq",
        Insn::Shl(..) => "Shl",
        Insn::Shr(..) => "Shr",
        Insn::AShr(..) => "AShr",
        Insn::BitNot(..) => "Not",
        Insn::LogNot(..) => "LNot",
        Insn::Negate(..) => "Neg",
        Insn::ReduceAnd(..) => "RedAnd",
        Insn::ReduceOr(..) => "RedOr",
        Insn::ReduceXor(..) => "RedXor",
        Insn::BitSelect(..) => "BitSel",
        Insn::BitSelectConst(..) => "BitSelC",
        Insn::RangeSelect(..) => "RngSel",
        Insn::RangeSelectW(..) => "RngSelW",
        Insn::RangeSelectConst(..) => "RngSelC",
        Insn::Concat(..) => "Concat",
        Insn::Replicate(..) => "Repl",
        Insn::Select(..) => "Select",
        Insn::Move(..) => "Move",
        Insn::SetSigned(..) => "SetSigned",
        Insn::DropXz(..) => "DropXz",
        Insn::RealToInt(..) => "RealToInt",
        Insn::ClearSigned(..) => "ClearSigned",
        Insn::Pow(..) => "Pow",
        Insn::LoadClassMember(..) => "LoadCls",
        Insn::StoreClassMember(..) => "StoreCls",
        Insn::CallMethod(..) => "CallM,",
        Insn::CallScopedMethod(..) => "CallScp,",
        Insn::CallFreeFunction(..) => "CallFre,",
        Insn::LoadClassStatic(..) => "LoadSta,",
        Insn::LoadStaticLocal(..) => "LoadStLoc,",
        Insn::StoreStaticLocal(..) => "StorStLoc,",
        Insn::MethodStaticUnset(..) => "MStUnset,",
        Insn::LoadMethodStatic(..) => "LoadMSt,",
        Insn::StoreMethodStatic(..) => "StorMSt,",
        Insn::StoreClassStatic(..) => "StorSta,",
        Insn::ConstructObject(..) => "NewObj,",
        Insn::ShallowCopy(..) => "ShallowCopy,",
        Insn::CallStaticScoped(..) => "CallStatScp,",
        Insn::CallCollMethod(..) => "CallColl,",
        Insn::LoadCollElem(..) => "CollElemR,",
        Insn::NbaMember(..) => "NbaMember",
        Insn::StoreCollElem(..) => "CollElemW,",
        Insn::Cast(..) => "Cast",
        Insn::ForeachKeys(..) => "FeKeys",
        Insn::ForeachNext(..) => "FeNext",
        Insn::RetCollection(..) => "RetColl",
        Insn::CopyLocalQueue(..) => "CopyQueue",
        Insn::AssignPendingColl(..) => "AssignPC",
        Insn::QueuePop(..) => "QueuePop",
        Insn::StoreDynElem(..) => "StoreDynElem",
        Insn::Nop => "Nop",
        Insn::Jump(..) => "Jump",
        Insn::BranchIfFalse(..) => "Br",
        Insn::CmpBranch(..) => "CmpBr",
        Insn::CmpBranchConst(..) => "CmpBranchConst",
        Insn::MoveResize(..) => "MovRz",
        Insn::BranchIfSignalFalse(..) => "BrSig",
        Insn::BranchUnlessZero(..) => "BrNz",
        Insn::LoadSignalBit(..) => "LoadBit",
        Insn::LoadSignalRange(..) => "LoadRng",
        Insn::LoadSignalRangeDyn(..) => "LoadRngDyn",
        Insn::LoadArrayElem(..) => "LoadArr",
        Insn::LoadDynElem(..) => "LoadDynElem",
        Insn::BlockingAssign(..) => "Assign",
        Insn::BlockingAssignDelayed(..) => "AssignDly",
        Insn::BlockingAssignDelayedReg(..) => "AssignDlyReg",
        Insn::BlockingAssignDelayedSliceReg(..) => "AssignDlySliceReg",
        Insn::BlockingAssignRange(..) => "AssignRng",
        Insn::BlockingAssignRangeDyn(..) => "AssignRngDyn",
        Insn::BlockingAssignBitDyn(..) => "AssignBitDyn",
        Insn::BlockingAssignArray(..) => "AssignArr",
        Insn::BlockingAssignArrayRange(..) => "AssignArrRng",
        Insn::NbaAssign(..) => "Nba",
        Insn::NbaAssignConst(..) => "NbaC",
        Insn::NbaAssignRange(..) => "NbaRng",
        Insn::NbaAssignRangeDyn(..) => "NbaRngDyn",
        Insn::NbaAssignBitDyn(..) => "NbaBitDyn",
        Insn::NbaAssignArray(..) => "NbaArr",
        Insn::NbaAssignArrayRange(..) => "NbaArrRng",
        Insn::NbaAssignArrayRead(..) => "NbaArrRd",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::Add => "AddC",
        Insn::BinOpConstAdd2(..) => "AddC2",
        Insn::WaitDelayReg(..) => "WaitDly",
        Insn::WaitEdge(..) => "WaitEdge",
        Insn::CovHit(..) => "CovHit",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::Eq => "EqC",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::CaseEq => "CaseEqC",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::Xor => "XorC",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::And => "AndC",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::Or => "OrC",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::Mul => "MulC",
        Insn::BinOpConst(d) if d.kind == BinOpConstKind::Sub => "SubC",
        Insn::BinOpConst(_) => "BinOpConst",
        Insn::StmtFallback(..) => "Fallback",
        Insn::InitLocalColl(..) => "InitColl",
        Insn::EvalExprFallback(..) => "EvalExpr",
        Insn::ScopedTime(..) => "ScopedTime",
        Insn::ConcatMemberQueues(..) => "ConcatMemberQueues",
        Insn::TriggerMember(..) => "TriggerMember",
        Insn::TimeRead(..) => "TimeRead",
        Insn::RealMath(..) => "RealMath",
        Insn::NbaAssignDelayedReg(..) => "NbaDlyReg",
        Insn::AppendStruct(..) => "AppendStruct",
        Insn::NewSequence(..) => "NewSequence",
        Insn::ClassParameter(..) => "ClassParameter",
        Insn::FlushChannels(..) => "FlushChannels",
        Insn::Urandom(..) => "Urandom",
        Insn::DynamicBits(..) => "DynamicBits",
        Insn::InsideEq(..) => "InsideEq",
        Insn::BitQuery(..) => "BitQuery",
        Insn::LoadVifSignal(..) => "LoadVifSignal",
        Insn::FormatWrite(..) => "FormatWrite",
        Insn::FrameArray(..) => "FrameArray",
    }
}
