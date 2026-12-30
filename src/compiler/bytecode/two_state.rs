//! Two-state instruction representation and lowering from four-state bytecode.

use super::*;

// ---------------------------------------------------------------------------
// Two-state lowering (P5). A comb block whose reads are all X-free at eval
// time can run on plain u64 words: no 4-state masks, no `Value` clones, no
// storage dispatch. `lower_two_state` translates a compiled block's insn
// stream 1:1 into `TsInsn`s with STATICALLY-known widths and masks, bailing
// (returning None) on anything whose 2-state semantics are not proven here:
//
// - signed loads/consts (2-state Resize only zero-extends; every lowered reg
//   is unsigned by construction, so a Resize that widens is a no-op),
// - out-of-STATIC-range selects (4-state reads produce X bits there),
// - fill/real/wide(>64)/X-carrying constants,
// - width-changing or real/wide writebacks,
// - any opcode outside the proven set (branches, fallbacks, arrays, …).
//
// The eval site must additionally check, per evaluation: every signal in
// `read_sigs` currently holds an X-free value (width ≤ 64 was proven at
// lower time, so storage is Inline and `raw_bits` is exact), no forces are
// active, and `warn_x` is off (the 2-state path skips its bookkeeping).
// On any miss it falls back to the 4-state stream, which is always correct.
// ---------------------------------------------------------------------------

/// Payload of the dynamic array-element ops, boxed to keep `TsInsn` at 24
/// bytes (the `i64` bounds pair alone would push every instruction to 40
/// bytes and cost measurable dispatch bandwidth on long comb streams).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TsElemStoreFromSig {
    pub sig: u32,
    pub dl: u16,
    pub op: TsElemOp,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TsElemOp {
    pub first: usize,
    pub lo: i64,
    pub hi: i64,
    pub idx: u16,
    pub s: u16,
    pub w: u32,
    pub mask: u64,
    #[serde(default)]
    pub two_state: bool,
    /// A store that first saves the element it overwrites (the array's
    /// read-after-write hazard is journaled, see `ts_raw_hazard`), so a bail
    /// can put it back.
    #[serde(default)]
    pub journal: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TsNbaFromElem {
    pub dst: u32,
    pub first: usize,
    pub lo: i64,
    pub hi: i64,
    pub idx_sig: u32,
    pub w: u32,
    #[serde(default)]
    pub two_state: bool,
}

/// One two-state instruction. Register file is `u64`; every value is kept
/// masked to its static width by construction. Branch targets are indices
/// into the LOWERED stream (remapped from the 4-state stream's indices).
/// Variant name of a two-state instruction (census / diagnostics only).
#[cfg(feature = "opcode-census")]
pub fn ts_insn_name(i: &TsInsn) -> &'static str {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static NAMES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
    let dbg = format!("{:?}", i);
    let key: String = dbg
        .split(|c: char| c == ' ' || c == '{' || c == '(')
        .next()
        .unwrap_or("?")
        .to_string();
    let mut g = NAMES.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(s) = m.get(&key) {
        return s;
    }
    let leaked: &'static str = Box::leak(key.clone().into_boxed_str());
    m.insert(key, leaked);
    leaked
}

/// Boxed payload of `RangeStoreX`/`RangeStoreXW` (rare: folded x-constant
/// range stores), kept off the hot enum size.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TsRangeStoreX {
    pub sig: u32,
    pub hi: u32,
    pub lo: u32,
    pub v: u64,
    pub x: u64,
}

/// Boxed payload of `CaseMaskJmp`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TsCaseMaskJmp {
    pub mask: u64,
    pub lo: u32,
    pub wmask: u64,
    pub mj: Box<CaseMaskJumpData>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum TsInsn {
    /// regs[d] = signal_table[sig] (raw value bits; proven X-free by the
    /// eval-site prefilter).
    LoadSig {
        d: u16,
        sig: u32,
    },
    Const {
        d: u16,
        v: u64,
    },
    /// regs[d] = bit `bit` of a ≤64-bit signal (inline raw_bits path).
    SigBit {
        d: u16,
        sig: u32,
        bit: u16,
    },
    /// regs[d] = (signal >> lo) & mask, ≤64-bit signal.
    SigRange {
        d: u16,
        sig: u32,
        lo: u16,
        mask: u64,
    },
    /// Wide-signal (>64) variants — read the addressed slice only.
    SigBitW {
        d: u16,
        sig: u32,
        bit: u16,
    },
    SigRangeW {
        d: u16,
        sig: u32,
        lo: u16,
        w: u16,
        mask: u64,
    },
    /// regs[d] = bit `bit` of regs[s].
    Bit {
        d: u16,
        s: u16,
        bit: u8,
    },
    /// regs[d] = (regs[s] >> lo) & mask.
    Range {
        d: u16,
        s: u16,
        lo: u8,
        mask: u64,
    },
    Xor {
        d: u16,
        a: u16,
        b: u16,
    },
    And {
        d: u16,
        a: u16,
        b: u16,
    },
    Or {
        d: u16,
        a: u16,
        b: u16,
    },
    /// regs[d] = if regs[c] != 0 { regs[a] } else { regs[b] } — §11.4.11
    /// conditional. Two-state values are X-free by the eval-site prefilter,
    /// so the 4-state arm's unknown-condition bit-merge cannot arise and the
    /// selector reduces to plain SV truthiness (non-zero).
    /// `m`: the result width mask, used only by the x-plane executor's
    /// merge of the two arms under an x selector.
    Sel {
        d: u16,
        c: u16,
        a: u16,
        b: u16,
        m: u64,
    },
    /// regs[d] = !regs[s] & mask (mask = source width).
    Not {
        d: u16,
        s: u16,
        mask: u64,
    },
    XorC {
        d: u16,
        s: u16,
        k: u64,
    },
    /// regs[d] = (regs[s] == k) — 4-state Eq/CaseEq agree on clean values.
    EqC {
        d: u16,
        s: u16,
        k: u64,
    },
    /// Wrapping two's-complement at max operand width (`mask`); operands are
    /// zero-extended (all lowered registers are unsigned).
    Add {
        d: u16,
        a: u16,
        b: u16,
        mask: u64,
    },
    Sub {
        d: u16,
        a: u16,
        b: u16,
        mask: u64,
    },
    /// 1-bit comparison results; unsigned compare per §5.5.1 (either operand
    /// unsigned ⇒ unsigned, and every lowered register is unsigned).
    Eq {
        d: u16,
        a: u16,
        b: u16,
    },
    /// regs[d] = ((regs[s] & mask) == v) — a `casez`/`casex` compare against
    /// a constant pattern: `mask` clears the pattern's wildcard bits (z, or
    /// x too for casex) and the bits above the compare width; `v` is the
    /// pattern value under that mask. The selector is X-free on this path.
    MaskEq {
        d: u16,
        s: u16,
        mask: u64,
        v: u64,
    },
    Neq {
        d: u16,
        a: u16,
        b: u16,
    },
    /// Fused adjacent pairs (see `fuse_ts_pairs`). Each one is exactly its
    /// two component instructions run back to back — same register writes,
    /// same order — minus one dispatch through the executor's jump table.
    LoadSigNot {
        dl: u16,
        d: u16,
        sig: u32,
    },
    /// `lo`/`w` (width) instead of `lo`/`mask`: keeps the payload ≤ 22 bytes
    /// so `TsInsn` is 24 bytes (was 32); the executor rebuilds the mask.
    SigRangeEqC {
        dr: u16,
        d: u16,
        sig: u32,
        lo: u8,
        w: u8,
        k: u64,
    },
    LoadSigLogAnd {
        dl: u16,
        sig: u32,
        d: u16,
        a: u16,
        b: u16,
    },
    LogNotAnd {
        dn: u16,
        s: u16,
        d: u16,
        a: u16,
        b: u16,
    },
    LogNotLogAnd {
        dn: u16,
        s: u16,
        d: u16,
        a: u16,
        b: u16,
    },
    LogAndStore {
        d: u16,
        a: u16,
        b: u16,
        sig: u32,
        mask: u64,
    },
    AndRangeStore {
        d: u16,
        a: u16,
        b: u16,
        sig: u32,
        hi: u32,
        lo: u32,
    },
    SigBitNot {
        db: u16,
        d: u16,
        sig: u32,
        bit: u16,
    },
    /// Second fusion batch (same rules).
    LoadSig2 {
        d1: u16,
        sig1: u32,
        d2: u16,
        sig2: u32,
    },
    SigBit2 {
        d1: u16,
        sig1: u32,
        bit1: u16,
        d2: u16,
        sig2: u32,
        bit2: u16,
    },
    LoadSigBrNz {
        dl: u16,
        sig: u32,
        t: u32,
    },
    BrFalseLoadSig {
        s: u16,
        t: u32,
        dl: u16,
        sig: u32,
    },
    EqBrFalse {
        d: u16,
        a: u16,
        b: u16,
        t: u32,
    },
    /// Constant equality followed by a false branch. The comparison still
    /// writes `d`, including when it aliases `s` or the branch is taken.
    EqCBrFalse {
        d: u16,
        s: u16,
        k: u64,
        t: u32,
    },
    LoadSigLogOr {
        dl: u16,
        sig: u32,
        d: u16,
        a: u16,
        b: u16,
    },
    LoadSigAnd {
        dl: u16,
        sig: u32,
        d: u16,
        a: u16,
        b: u16,
    },
    LoadSigRepl {
        dl: u16,
        sig: u32,
        d: u16,
        w: u8,
        count: u8,
    },
    LoadSigSigRange {
        dl: u16,
        sig: u32,
        d: u16,
        sig2: u32,
        lo: u16,
        mask: u64,
    },
    SigRangeAnd {
        dr: u16,
        sig: u32,
        lo: u16,
        mask: u64,
        d: u16,
        a: u16,
        b: u16,
    },
    SigRangeEq {
        dr: u16,
        sig: u32,
        lo: u16,
        mask: u64,
        d: u16,
        a: u16,
        b: u16,
    },
    ConstEq {
        dc: u16,
        v: u64,
        d: u16,
        a: u16,
        b: u16,
    },
    LogOrStore {
        d: u16,
        a: u16,
        b: u16,
        sig: u32,
        mask: u64,
    },
    AndOr {
        d1: u16,
        a1: u16,
        b1: u16,
        d: u16,
        a: u16,
        b: u16,
    },
    OrRangeStore {
        d: u16,
        a: u16,
        b: u16,
        sig: u32,
        hi: u32,
        lo: u32,
    },
    Lt {
        d: u16,
        a: u16,
        b: u16,
    },
    /// Signed relational compare (§11.8.1: both operands signed). `sa`/`sb`
    /// are the shifts that sign-extend each operand from its static width;
    /// `kind`: 0 `<`, 1 `<=`, 2 `>`, 3 `>=`.
    CmpS {
        d: u16,
        a: u16,
        b: u16,
        kind: u8,
        sa: u8,
        sb: u8,
    },
    /// `sig[regs[i]] <= regs[s]` (§11.5.1: an out-of-range index writes
    /// nothing); merges into the pending entry like `RangeStoreNba`.
    BitStoreNbaDyn {
        sig: u32,
        i: u16,
        s: u16,
        w: u32,
    },
    /// `d = regs[s][regs[i]]` on a narrow register. An out-of-range index
    /// reads x in four-state (§11.5.1), which the executor cannot produce:
    /// it ABORTS and the four-state re-run supplies the x.
    BitDyn {
        d: u16,
        s: u16,
        i: u16,
        w: u32,
    },
    /// Dynamic-indexed part-select `base[idx +: w]` (up) / `base[idx -: w]`
    /// (down) of a ≤64-bit operand: `regs[d] = (regs[s] >> lo) & mask` with
    /// `lo = idx` / `lo = idx - (w-1)` (clamped to 0). The base is X-free, so
    /// an out-of-range index just truncates to the in-range bits (the
    /// four-state all-X fill cannot arise).
    RangeSelW {
        d: u16,
        s: u16,
        i: u16,
        w: u32,
        down: bool,
        mask: u64,
    },
    Leq {
        d: u16,
        a: u16,
        b: u16,
    },
    Gt {
        d: u16,
        a: u16,
        b: u16,
    },
    Geq {
        d: u16,
        a: u16,
        b: u16,
    },
    LogNot {
        d: u16,
        s: u16,
    },
    LogAnd {
        d: u16,
        a: u16,
        b: u16,
    },
    LogOr {
        d: u16,
        a: u16,
        b: u16,
    },
    /// MSB-first parts, mirroring `Value::concat_refs`.
    Concat {
        d: u16,
        parts: Box<[(u16, u8)]>,
    },
    /// Two- and three-part `Concat` with the operands in the instruction
    /// itself: `d = (a << wb) | b` and `d = ((a << wb | b) << wc) | c`.
    /// The boxed-parts form chases a heap pointer per evaluation; on the
    /// C910 `Concat` was 8% of executor time and most concats have two or
    /// three parts.
    Concat2 {
        d: u16,
        a: u16,
        wa: u8,
        b: u16,
        wb: u8,
    },
    Concat3 {
        d: u16,
        a: u16,
        wa: u8,
        b: u16,
        wb: u8,
        c: u16,
        wc: u8,
    },
    /// In-place truncation (a `Resize` that narrows; widening is free).
    Mask {
        d: u16,
        mask: u64,
    },
    /// Jump to `t` when the signal (or its `bit`, when != u32::MAX) is zero.
    /// The prefilter proved the signal X-free, so `!is_true` = `== 0`.
    BrSigFalse {
        sig: u32,
        bit: u32,
        t: u32,
    },
    /// Jump to `t` when regs[s] == 0 (4-state `BranchIfFalse` on a clean reg).
    BrFalse {
        s: u16,
        t: u32,
    },
    /// Jump to `t` unless regs[s] is a definite 0 (4-state `BranchUnlessZero`:
    /// an x condition jumps).
    BrNz {
        s: u16,
        t: u32,
    },
    Jmp {
        t: u32,
    },
    /// A backward `Jmp` (a loop back-edge; rewritten once the stream is
    /// final): Ctrl-C bails the block to the four-state VM, whose back-edge
    /// poll stops the run. A long loop inside one time slot never reaches the
    /// event loop's own poll. A separate instruction rather than a test in
    /// `Jmp`, so forward jumps pay nothing.
    JmpPoll {
        t: u32,
    },
    /// Ahead of a do-while back-edge (`BrNz`), same purpose as `JmpPoll`.
    LoopPoll,
    /// Jump-table dispatch (§12.5 `case`). Two-state registers are X-free by
    /// the eval-site prefilter, so the 4-state arm's "any x/z bit matches no
    /// pattern -> default" branch cannot arise and this reduces to a bounds-
    /// checked table index. Targets are LOWERED indices (remapped in the same
    /// fixup pass as the other branches).
    CaseJmp {
        s: u16,
        cj: Box<CaseJumpData>,
    },
    /// Bucket-window jump table (§12.5 `case` with wildcard-free windows).
    /// X-free registers make the 4-state `xz_path` (wildcard selector can
    /// match several buckets) unreachable, leaving a plain window index.
    CaseMaskJmp {
        s: u16,
        mj: Box<TsCaseMaskJmp>,
    },
    QualViolation(Box<QualViolationData>),
    QualCheck(Box<QualCheckData>),
    /// regs[d] = (regs[s] != 0) — §11.4.9 reduction OR on an X-free operand.
    RedOr {
        d: u16,
        s: u16,
    },
    /// Wide (65..512-bit) reduction OR: reads the WIDE register file. The
    /// narrow `RedOr` on a wide source read `regs[s]` — a slot the wide load
    /// never wrote, i.e. whatever the PREVIOUS block's evaluation left there.
    WRedOr {
        d: u16,
        s: u16,
    },
    /// Wide reduction AND: value == all-ones over its width `w`.
    WRedAnd {
        d: u16,
        s: u16,
        w: u16,
    },
    /// regs[d] = (regs[s] == mask) — §11.4.9 reduction AND; `mask` is the
    /// source width, so "all ones" is an equality against it.
    RedAnd {
        d: u16,
        s: u16,
        mask: u64,
    },
    /// `sig[regs[i]] = regs[s] & 1` (§11.5.1 dynamic bit-select target).
    /// Out-of-range indices are dropped, matching `Value::set_bit`. Splices
    /// through the same plane-level merge as `RangeStore`, so X elsewhere in
    /// the destination survives. `w > 64` (wide destination) sets the bit in
    /// the wide planes directly.
    BitStoreDyn {
        sig: u32,
        i: u16,
        s: u16,
        w: u32,
    },
    /// `d = sig[i +: w]` at a run-time offset, on a narrow or a wide
    /// signal; a slice running past the signal aborts (the four-state read
    /// yields x there), an x inside it bails like any signal read.
    SigRangeDyn {
        d: u16,
        sig: u32,
        i: u16,
        w: u16,
        sw: u32,
        mask: u64,
    },
    /// `sig[i +: w] = s` at a run-time offset; a slice past the signal
    /// aborts to the four-state re-run. `iw` is the width of a signed offset
    /// and 0 for an unsigned one: the x-plane executor, which can't abort,
    /// writes the bits inside the signal.
    RangeStoreDyn {
        sig: u32,
        i: u16,
        s: u16,
        iw: u8,
        w: u16,
        sw: u32,
        mask: u64,
    },
    /// `sig[i +: w] <= s` at a run-time offset.
    RangeStoreNbaDyn {
        sig: u32,
        i: u16,
        s: u16,
        iw: u8,
        w: u16,
        sw: u32,
        mask: u64,
    },
    /// Save a WIDE (65..=512-bit) signal the block reads before writing,
    /// so a later bail can restore it; the narrow form is `SaveSig`.
    SaveSigW {
        sig: u32,
    },
    /// Wide mux: `d = c ? a : b` on the wide register file (`c` narrow).
    WSel {
        d: u16,
        c: u16,
        a: u16,
        b: u16,
    },
    /// `sig[hi:lo] = {N{bit}}` where the bit is x or z: fill both planes
    /// (`v` is the value bit, x is always set). A reset default of `'x` on
    /// a wide bus takes this form.
    RangeFillXW {
        sig: u32,
        hi: u32,
        lo: u32,
        v: u8,
    },
    /// Non-blocking twin of `RangeFillXW` (e.g. `q <= {W{1'bx}}` in SRAM models).
    RangeFillNbaXW {
        sig: u32,
        hi: u32,
        lo: u32,
        v: u8,
    },
    /// Blocking store of a folded 4-state constant (`y = 'x;`). `v`/`x` are
    /// the raw value/xz planes, already masked to the assigned width.
    ConstStoreX {
        sig: u32,
        v: u64,
        x: u64,
    },
    /// Non-blocking store of a folded 4-state constant (`q <= 32'bx;`).
    ConstStoreNbaX(Box<TsRangeStoreX>),
    /// Reduction XOR on a narrow register (`^x`, 1-bit parity).
    RedXor {
        d: u16,
        s: u16,
    },
    /// Unsigned modulo on narrow registers (`a % b`); bails on `b == 0`
    /// (4-state yields all-X).
    Mod {
        d: u16,
        a: u16,
        b: u16,
        mask: u64,
    },
    /// Partial-range counterpart (`y[hi:lo] = 'x;`).
    RangeStoreX(Box<TsRangeStoreX>),
    /// Write back `regs[s] & mask` to `sig` with change-detect + dirty
    /// marking (the eval site mirrors the 4-state fast-path bookkeeping).
    Store {
        sig: u32,
        s: u16,
        mask: u64,
    },
    /// Nonblocking write: queue `regs[s] & mask` (width `w`) with §10.4.2
    /// last-write-wins and the eval-time elision, exactly as `NbaAssign`.
    StoreNba {
        sig: u32,
        s: u16,
        w: u32,
        mask: u64,
    },
    /// NBA of a compile-time CONSTANT (`q <= 8'h3f;`) — the single largest
    /// two-state bail on c906 (1,189 edge blocks). Non-abortable: the value
    /// was validated 2-state at lowering.
    ConstStoreNba {
        sig: u32,
        v: u64,
        w: u32,
    },
    /// Partial-bit NBA (`q[hi:lo] <= v`). Mirrors the 4-state executor's
    /// `compose_inline_range_bits` merge against the pending-or-current
    /// value — the composition works on raw bit PLANES, so an X base flows
    /// through instead of aborting; only the SOURCE must be 2-state, and it
    /// is (it lives in a ts register). Non-abortable.
    RangeStoreNba {
        sig: u32,
        hi: u32,
        lo: u32,
        s: u16,
        mask: u64,
    },
    /// Blocking counterpart of `RangeStoreNba`: splice regs[s] into
    /// signal[hi:lo] immediately (§10.4.1), preserving the bits outside the
    /// window. The TS bail census measured `BlockingAssignRange` gating
    /// 133.2M interpreter evaluations on the C906 SoC — 42.9% of them, the
    /// single largest reason two-state lowering gave up.
    RangeStore {
        sig: u32,
        hi: u32,
        lo: u32,
        s: u16,
        mask: u64,
    },
    /// `RangeStore` into a >64-bit destination: the ≤64-bit slice regs[s]
    /// replaces bits [hi:lo] of the wide planes; everything else (X
    /// included) is preserved. Routed through the same splice the JIT bridge
    /// uses for wide destinations.
    RangeStoreW {
        sig: u32,
        hi: u32,
        lo: u32,
        s: u16,
        mask: u64,
    },
    /// `RangeStoreNba` for a destination wider than 64 bits: the window is
    /// spliced into the pending NBA value (seeded from the signal).
    RangeStoreNbaW {
        sig: u32,
        hi: u32,
        lo: u32,
        s: u16,
        mask: u64,
    },
    /// `sig[hi:lo] = {N{bit}}` for any width (the `bus = {265{1'b0}}` default
    /// assignment that opens most c906 decode blocks): a constant fill of
    /// the window, blocking and non-blocking.
    RangeFillW {
        sig: u32,
        hi: u32,
        lo: u32,
        bit: u8,
    },
    RangeFillNbaW {
        sig: u32,
        hi: u32,
        lo: u32,
        bit: u8,
    },
    /// `RangeStoreX` into a >64-bit destination (folded 4-state constant).
    RangeStoreXW(Box<TsRangeStoreX>),
    /// Dynamic array-element read: eid = first + (regs[idx] - lo). ABORTS
    /// the two-state run (caller re-runs 4-state) when the index is out of
    /// range or the element holds X — both produce X in 4-state. Lowering
    /// only admits this before any side-effecting op, so an abort is clean.
    ElemLoad(Box<TsElemOp>),
    /// `ElemLoad` into the wide bank: elements wider than 64 bits (a
    /// vector unit's register file, a cache line array). Out-of-range
    /// aborts like `ElemLoad`; an element holding X is an x-read bail, so a
    /// persistently undefined memory sleeps like any other x source.
    WElemLoad(Box<TsElemOp>),
    /// Dynamic array-element NBA (`mem[waddr] <= v`): out-of-range DROPS
    /// silently (4-state behavior); otherwise mirrors the NbaAssignArray
    /// arm (elide-if-equal, then index+push).
    ElemStoreNba(Box<TsElemOp>),
    /// `LoadSig { d } ; ElemStoreNba { s: d }` fused: the data comes straight
    /// from the source signal's planes, and x/z bits are QUEUED as a 4-state
    /// value instead of bailing the block (a RAM written with x data — the
    /// image-load phase, uninitialised words — fired that bail on every
    /// clock edge: c906 1.7M x-read bails per 100 iterations from the
    /// `if (we) mem[a] <= d` blocks). `d` is still written for later readers.
    ElemStoreNbaFromSig(Box<TsElemStoreFromSig>),
    /// Dynamic array-element blocking write; out-of-range drops silently.
    ElemStore(Box<TsElemOp>),
    /// Fused array-read-to-NBA (`q <= mem[raddr]`, NbaAssignArrayRead):
    /// index comes from a SIGNAL; aborts on out-of-range or X element
    /// (4-state queues an X value there).
    NbaFromElem(Box<TsNbaFromElem>),
    /// `NbaFromElem` for elements wider than 64 bits: the element Value is
    /// queued whole (the NBA queue holds Values), so it needs no wide
    /// register and runs in every executor through the out-of-line arm.
    WNbaFromElem(Box<TsNbaFromElem>),
    // ---- WIDE (65..=512-bit) bank: little-endian [u64; N] registers, N
    // = 2 or 8 words per block (`TwoStateBlock::wide_words`); widths give
    // the executor the top word and its mask. ----
    /// wregs[d] = signal words; bails when the signal holds X/Z.
    WLoadSig {
        d: u16,
        sig: u32,
    },
    /// Little-endian words of the constant (≤ N of them).
    WConst {
        d: u16,
        v: Box<[u64]>,
    },
    WXor {
        d: u16,
        a: u16,
        b: u16,
    },
    WAnd {
        d: u16,
        a: u16,
        b: u16,
    },
    WOr {
        d: u16,
        a: u16,
        b: u16,
    },
    /// wregs[d] = !wregs[s] masked to width `w`.
    WNot {
        d: u16,
        s: u16,
        w: u16,
    },
    /// Wide→wide slice: wregs[d] = (wregs[s] >> lo) & mask(w), w in 65..=512.
    WRange {
        d: u16,
        s: u16,
        lo: u16,
        w: u16,
    },
    /// Wide (65..=512) arithmetic shift-right in the wide bank. `amt` is a
    /// NARROW register. Result width = `w` = the source width: the MSB is the
    /// sign bit (bytecode emits AShr only in a signed context), the vacated
    /// high bits are sign-filled, and an amount ≥ w yields all-sign-bits (not
    /// 0, unlike a logical shift).
    WAShr {
        d: u16,
        s: u16,
        amt: u16,
        w: u32,
    },
    /// Narrow (≤64) slice of a wide register.
    RangeFromW {
        d: u16,
        s: u16,
        lo: u16,
        mask: u64,
    },
    BitFromW {
        d: u16,
        s: u16,
        bit: u16,
    },
    /// MSB-first concat into a wide register; parts (reg, width, is_wide)
    /// may be narrow or wide.
    WConcat {
        d: u16,
        parts: Box<[(u16, u16, bool)]>,
    },
    /// Resize truncation within the wide bank to width `w`.
    WMask {
        d: u16,
        w: u16,
    },
    /// Bank moves for Resize crossings (same register index).
    WFromN {
        r: u16,
    },
    NFromW {
        r: u16,
        mask: u64,
    },
    /// Wide writeback with change-detect + dirty hooks (the register is
    /// masked to its width by construction; stored via Value::set_words).
    WStore {
        sig: u32,
        s: u16,
    },
    WStoreNba {
        sig: u32,
        s: u16,
        w: u32,
    },
    /// `sig[lo+w-1:lo] = wregs[s]` / `<=`: a whole wide (65..=512-bit)
    /// register written into a window of a wider destination (the
    /// `bus[127:0] = data` arms of the c906 load/store arbiters).
    WRangeStore {
        sig: u32,
        lo: u32,
        s: u16,
        w: u32,
    },
    WRangeStoreNba {
        sig: u32,
        lo: u32,
        s: u16,
        w: u32,
    },
    /// Wrapping multiply at max operand width (both operands unsigned).
    Mul {
        d: u16,
        a: u16,
        b: u16,
        mask: u64,
    },
    /// Unsigned divide at max operand width (both operands unsigned); bails
    /// on `b == 0`, matching the 4-state all-X result. `mask` keeps the
    /// quotient masked to the static width.
    Div {
        d: u16,
        a: u16,
        b: u16,
        mask: u64,
    },
    /// Two's-complement negation at the operand width, masked (`-src`). The
    /// 4-state form yields all-X only when an operand bit is unknown; the
    /// two-state pipeline runs X-free, so negation is just `!src + 1`.
    Negate {
        d: u16,
        s: u16,
        mask: u64,
    },
    /// Arithmetic shift-right of an UNSIGNED bit pattern, sign-filling from
    /// its MSB (the bytecode emits this only for a signed context; the MSB
    /// bit is runtime data, so the executor re-derives it). `w` is the
    /// operand width.
    AShr {
        d: u16,
        s: u16,
        amt: u16,
        w: u32,
    },
    /// Wide (65..=512-bit) slice of a SIGNAL into the wide bank; bails
    /// when any bit of the slice holds X/Z.
    WSigRange {
        d: u16,
        sig: u32,
        lo: u16,
        w: u16,
    },
    /// Logical shifts. `w` is the LEFT operand's width, which is also the
    /// result width (`Value::shift_left`/`shift_right` keep `self.width`);
    /// an amount ≥ w yields 0, matching those helpers exactly. The amount
    /// register is X-free by construction, so the 4-state all-X result for
    /// an X amount cannot arise here.
    /// regs[d] = (regs[s] + k) & mask — the fused constant add. Counters
    /// and address increments make this the most common shape in clocked
    /// bodies, which the islands cover since the edge hook landed.
    AddC {
        d: u16,
        s: u16,
        k: u64,
        mask: u64,
    },
    Shl {
        d: u16,
        a: u16,
        b: u16,
        w: u32,
        mask: u64,
    },
    Shr {
        d: u16,
        a: u16,
        b: u16,
        w: u32,
    },
    /// Narrow replicate: dst = {count{src}} with count*w ≤ 64.
    Repl {
        d: u16,
        s: u16,
        w: u8,
        count: u8,
    },
    /// Wide replicate (result 65..=512 bits) of a NARROW part.
    WRepl {
        d: u16,
        s: u16,
        w: u8,
        count: u16,
    },
    /// One statement the bytecode compiler could not compile (a `$display`
    /// in a check's failing branch, typically), run by the AST interpreter
    /// in place. Before this, any such statement kept the WHOLE block on the
    /// four-state VM at ~150 host instructions per bytecode instruction,
    /// even when the fallback sat on a branch that never executes.
    Fallback(Arc<Statement>),
    /// Save the signal's current bits; the executor restores every saved
    /// signal when the block bails, so the four-state re-run is exact for
    /// a block that reads a signal it later overwrites.
    SaveSig {
        sig: u32,
    },
    /// Process-FSM wait points (only in FSM streams, run by the control
    /// executor from a start index). `resume` is the four-state pc after
    /// the wait, which the runner keeps as the process's pc; `vm_to_ts`
    /// maps it back to a stream index on the next resume.
    WaitEdge {
        ix: u32,
        resume: u32,
    },
    /// A folded constant delay: `raw` is the f64 bit pattern of the tick
    /// count before quantization (`fsm_delay_ticks` applies it at run time).
    WaitDelayRaw {
        raw: u64,
        resume: u32,
    },
    /// An integral delay held in register `r` (`#5`, `#(n)`): the tick
    /// count `fsm_delay_ticks` quantizes, as `Insn::WaitDelayReg` passes
    /// it. The lowering admits only a register known non-negative.
    WaitDelayInt {
        r: u16,
        resume: u32,
    },
    /// `Insn::CovHit`; undone on a bail like a hazard save.
    CovHit(u32),
    /// `Insn::DropXz(r)` for the x-plane executor (`v &= !x; x = 0`).
    /// No-op in the pure two-state executors.
    DropXz {
        r: u16,
    },
    /// Wide (65..=512-bit) dynamic array-element blocking write.
    WElemStore(Box<TsElemOp>),
    /// Wide (65..=512-bit) dynamic array-element non-blocking write.
    WElemStoreNba(Box<TsElemOp>),
    // ---- REAL (§6.12) registers: a real lives in the u64 file as its IEEE
    // 754 bit pattern, exactly the inline bits a four-state real `Value`
    // holds. The lowering tracks which registers hold a real; the four-state
    // VM decides the same thing per value at run time (`Value::is_real`),
    // and every operation below is the `f64` expression its `Value` method
    // evaluates, operands in the same order. ----
    /// regs[d] = regs[a] + regs[b] (`Value::add` on reals).
    FAdd {
        d: u16,
        a: u16,
        b: u16,
    },
    FSub {
        d: u16,
        a: u16,
        b: u16,
    },
    FMul {
        d: u16,
        a: u16,
        b: u16,
    },
    FDiv {
        d: u16,
        a: u16,
        b: u16,
    },
    /// regs[d] = regs[s] op k, `k` the constant's f64 bits (`BinOpConst`
    /// keeps the source on the left).
    FAddC {
        d: u16,
        s: u16,
        k: u64,
    },
    FSubC {
        d: u16,
        s: u16,
        k: u64,
    },
    FMulC {
        d: u16,
        s: u16,
        k: u64,
    },
    /// 1-bit IEEE compare (§11.4.4, §11.4.5): `kind` 0 `<`, 1 `<=`, 2 `>`,
    /// 3 `>=`, 4 `==`, 5 `!=`. `!=` is `!(a == b)` (`Value::is_not_equal`),
    /// so a NaN operand makes `!=` 1 and every other compare 0.
    FCmp {
        d: u16,
        a: u16,
        b: u16,
        kind: u8,
    },
    /// regs[d] = -regs[s] (§11.4.3: the sign flips, zero included).
    FNeg {
        d: u16,
        s: u16,
    },
    /// regs[d] = (regs[s] != 0.0) — a real's truth value (§12.4): NaN is
    /// true, either zero false.
    FNz {
        d: u16,
        s: u16,
    },
    /// Integral to real (`Value::to_f64`, §6.12.2): a `signed` operand
    /// sign-extends from its width (`sh` = 64 - width) first.
    IToF {
        d: u16,
        s: u16,
        sh: u8,
        signed: bool,
    },
    /// Real to integral (`Value::from_real_wrapped`, §6.12.2): nearest
    /// integer, ties away from zero, wrapped to the width `mask` covers;
    /// NaN and infinities give 0.
    FToI {
        d: u16,
        s: u16,
        mask: u64,
    },
    /// §20.8.2 real math function (`b` is ignored by one-operand ones).
    FMath {
        d: u16,
        a: u16,
        b: u16,
        op: RealMathOp,
    },
    /// §20.3.3 `$realtime` in the executing scope's unit (the VM's
    /// `TimeRead(RealTime)`).
    RealTime {
        d: u16,
    },
    /// §20.3.1/§20.3.2 `$time` (`mask` all ones) or `$stime` (32 bits).
    TimeInt {
        d: u16,
        mask: u64,
    },
    /// Blocking store of a real register into a real variable, with the
    /// write path's change detection (bitwise, so +0.0 to -0.0 is a change)
    /// and shortreal rounding.
    FStore {
        sig: u32,
        s: u16,
    },
    /// Non-blocking store of a real register into a real variable.
    FStoreNba {
        sig: u32,
        s: u16,
    },
    /// Signed `/` (`rem` false) or `%` (`rem` true) when both operands are
    /// signed (§11.4.2, §11.6.1): each operand sign-extends from its width
    /// (`sa`/`sb` = 64 - width), the quotient truncates toward zero, the
    /// remainder takes the dividend's sign; a zero divisor aborts (the
    /// result is x).
    DivS {
        d: u16,
        a: u16,
        b: u16,
        sa: u8,
        sb: u8,
        rem: bool,
        mask: u64,
    },
    /// `arr[regs[idx]] = regs[s]` into an array of reals: `FStore` on the
    /// element (§7.4.6: an out-of-range index writes nothing).
    FElemStore(Box<TsElemOp>),
    /// `lhs <= #(d) rhs` (`Insn::NbaAssignDelayedReg`, §9.4.5): the value
    /// and delay are read here and scheduled, by the VM's own call, when
    /// the run completes (`ts_finish_dnba`); a bail drops it.
    DelayNba(Box<TsDelayNba>),
    /// Give the run back to the four-state VM. Lowered where an x or z
    /// constant reaches an operation the two-state registers cannot carry,
    /// on a path a branch can skip and before any side effect, so the VM
    /// re-run computes the x (§5.7.1, §11.4.11) and nothing needs undoing.
    /// Also lowered for a statement only the interpreter runs with the
    /// block's register-backed locals, on a path (an error report) the
    /// executors do not take; such a block stays off the x-plane executor
    /// (`report_abort`), since stores may precede it.
    Abort,
}

/// Payload of `TsInsn::DelayNba`: the four-state instruction's data plus
/// the static shape of the value and delay registers, from which the
/// executor rebuilds the `Value`s the VM would hold in them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TsDelayNba {
    pub data: NbaAssignDelayedRegData,
    /// (register, width, signed, real) of the value and the delay.
    pub val: (u16, u32, bool, bool),
    pub delay: (u16, u32, bool, bool),
    /// A later NBA of the same run can follow this one: the run aborts
    /// when the delay is zero, since a zero-delay NBA joins this time
    /// step's queue and its order there matters. Any other delay goes to
    /// the delayed-NBA map, whose order a plain NBA does not touch.
    #[serde(default)]
    pub strict: bool,
}

/// The low 64 bits of `Value::from_real_wrapped(f, w)` for any `w <= 64`
/// (mask the result to `w`): the nearest integer, ties away from zero, as
/// two's complement modulo 2^64; NaN and infinities are 0 (§6.12.2).
#[inline]
pub fn ts_real_to_bits(f: f64) -> u64 {
    if !f.is_finite() {
        return 0;
    }
    let r = f.round();
    if r.abs() < 9.223_372_036_854_775_808e18 {
        return r as i64 as u64;
    }
    // |r| >= 2^63: an integer mant * 2^exp with exp >= 11; only the bits
    // below 2^64 survive the wrap.
    let bits = r.abs().to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64 - 1075;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let w = if exp < 64 { mant << exp } else { 0 };
    if r < 0.0 { w.wrapping_neg() } else { w }
}

#[derive(serde::Serialize, serde::Deserialize)]

pub struct TwoStateBlock {
    pub insns: Vec<TsInsn>,
    pub num_regs: u32,
    /// Deduped ≤64-bit signals read WHOLE — checked X-free with one
    /// raw_bits call each.
    pub reads_whole: Box<[u32]>,
    /// Deduped (signal, lo, width) slices of WIDE signals — checked via
    /// raw_bits_slice, so unrelated X bits don't force a bail.
    pub reads_slice: Box<[(u32, u16, u16)]>,
    /// Any branch/jump present. Straight-line blocks (the overwhelmingly
    /// common comb shape) run a compact loop without the pc bookkeeping.
    pub has_ctrl: bool,
    /// Any wide (65..=512-bit) op present — routed to the wide executor so
    /// the narrow hot loops keep their code size.
    pub has_wide: bool,
    /// Words per wide register for this block: 0 (none), 2 (widths up to
    /// 128) or 8 (up to 512); selects the wide executor's monomorph.
    pub wide_words: u8,
    /// Process-FSM streams only: the stream holds wait opcodes; `vm_to_ts`
    /// maps each four-state pc to its stream index; `wait_regs` lists, per
    /// resume pc, the registers the stream defines there as (reg, width,
    /// signed) — the set a VM re-run converts from and to.
    pub has_wait: bool,
    /// Every instruction has an x-plane form and the stream needs no
    /// wide bank: the x-plane executor can run it after an x-read bail.
    pub tsx: bool,
    pub vm_to_ts: Box<[u32]>,
    pub wait_regs: Box<[(u32, Box<[(u16, u32, bool)]>)]>,
    /// Wide (>64-bit) signals read WHOLE — X-checked via words_if_clean.
    pub reads_wide: Box<[u32]>,
    /// Signals this block WRITES (sorted, deduped). §9.3.1 force filtering
    /// is per DESTINATION — `write_sig!` drops writes to forced signals and
    /// the two-state stores bypass that check — so an active force only
    /// makes a block unsafe when the block writes a forced signal. Reads of
    /// a forced signal are exact (the forced value lives in the table).
    pub writes: Box<[u32]>,
    /// Array element-store spans `(first_id, count)`: a dynamic element
    /// write can land on any id in the span, so a forced id inside one
    /// disqualifies the block.
    pub writes_span: Box<[(usize, u32)]>,
}

/// Can the x-plane executor run this instruction? Everything except the
/// wide bank, process waits and AST fallbacks.
pub fn tsx_insn_ok(i: &TsInsn) -> bool {
    !matches!(
        i,
        TsInsn::Fallback(..)
        | TsInsn::QualViolation(..)
        | TsInsn::QualCheck(..)
        | TsInsn::DivS { .. }
            | TsInsn::WaitEdge { .. }
            | TsInsn::WaitDelayRaw { .. }
            | TsInsn::WaitDelayInt { .. }
            | TsInsn::WRedOr { .. }
            | TsInsn::WRedAnd { .. }
            | TsInsn::WSel { .. }
            | TsInsn::WLoadSig { .. }
            | TsInsn::WConst { .. }
            | TsInsn::WXor { .. }
            | TsInsn::WAnd { .. }
            | TsInsn::WOr { .. }
            | TsInsn::WNot { .. }
            | TsInsn::WRange { .. }
            | TsInsn::WAShr { .. }
            | TsInsn::RangeFromW { .. }
            | TsInsn::BitFromW { .. }
            | TsInsn::WConcat { .. }
            | TsInsn::WMask { .. }
            | TsInsn::WFromN { .. }
            | TsInsn::NFromW { .. }
            | TsInsn::WStore { .. }
            | TsInsn::WStoreNba { .. }
            | TsInsn::WRangeStore { .. }
            | TsInsn::WRangeStoreNba { .. }
            | TsInsn::WSigRange { .. }
            | TsInsn::WRepl { .. }
            | TsInsn::WElemLoad(..)
            | TsInsn::WElemStore(..)
            | TsInsn::WElemStoreNba(..)
            | TsInsn::FAdd { .. }
            | TsInsn::FSub { .. }
            | TsInsn::FMul { .. }
            | TsInsn::FDiv { .. }
            | TsInsn::FAddC { .. }
            | TsInsn::FSubC { .. }
            | TsInsn::FMulC { .. }
            | TsInsn::FCmp { .. }
            | TsInsn::FNeg { .. }
            | TsInsn::FNz { .. }
            | TsInsn::IToF { .. }
            | TsInsn::FToI { .. }
            | TsInsn::FMath { .. }
            | TsInsn::RealTime { .. }
            | TsInsn::TimeInt { .. }
            | TsInsn::FStore { .. }
            | TsInsn::FStoreNba { .. }
            | TsInsn::FElemStore(..)
            | TsInsn::DelayNba(..)
    )
}

/// Does `i` touch the NBA queue, or may it (an AST fallback)? A delayed
/// NBA is made when its two-state run completes (`ts_finish_dnba`), so no
/// such instruction may follow one in the stream: it would see the queue
/// without it.
pub fn ts_insn_queues_nba(i: &TsInsn) -> bool {
    matches!(
        i,
        TsInsn::StoreNba { .. }
            | TsInsn::ConstStoreNba { .. }
            | TsInsn::ConstStoreNbaX(..)
            | TsInsn::RangeStoreNba { .. }
            | TsInsn::RangeStoreNbaW { .. }
            | TsInsn::RangeStoreNbaDyn { .. }
            | TsInsn::BitStoreNbaDyn { .. }
            | TsInsn::RangeFillNbaW { .. }
            | TsInsn::RangeFillNbaXW { .. }
            | TsInsn::ElemStoreNba(..)
            | TsInsn::ElemStoreNbaFromSig(..)
            | TsInsn::WElemStoreNba(..)
            | TsInsn::NbaFromElem(..)
            | TsInsn::WNbaFromElem(..)
            | TsInsn::WStoreNba { .. }
            | TsInsn::WRangeStoreNba { .. }
            | TsInsn::FStoreNba { .. }
            | TsInsn::Fallback(..)
            | TsInsn::QualViolation(..)
            | TsInsn::QualCheck(..)
            | TsInsn::WaitEdge { .. }
            | TsInsn::WaitDelayRaw { .. }
            | TsInsn::WaitDelayInt { .. }
    )
}

fn ts_mask(w: u32) -> u64 {
    if w >= 64 { u64::MAX } else { (1u64 << w) - 1 }
}

/// Sensitivity mask of bits `lo .. lo + n` of a `width`-bit signal. A
/// signal of up to 64 bits maps bit for bit; a wider one maps mask bit `k`
/// to the `2^s`-bit chunk starting at `k << s`, `s` the smallest shift that
/// fits the signal in 64 chunks, so a span covers every chunk it touches.
/// (Bits past chunk 63 — only out-of-range spans — all map to chunk 63,
/// the same way for reads and writes.) An empty span claims the whole
/// signal.
#[inline(always)]
pub fn sig_span_mask(width: u32, lo: u32, n: u32) -> u64 {
    if n == 0 {
        return u64::MAX;
    }
    let sh = sig_chunk_shift(width);
    let first = (lo >> sh).min(63);
    let last = (lo.saturating_add(n - 1) >> sh).min(63);
    (u64::MAX >> (63 - last)) & (u64::MAX << first)
}

/// Sensitivity mask, in `sig_span_mask` chunks, of exactly the changed bits
/// `d` of a `width`-bit signal, where bit `i` of `d` is signal bit `lo + i`:
/// a chunk is in the mask when any of its bits changed, so a write reports
/// the chunks it moved rather than every chunk it covered. Zero when `d`
/// is. (Bits past chunk 63 map to chunk 63, as in `sig_span_mask`.)
#[inline]
pub fn sig_diff_mask(width: u32, lo: u32, mut d: u64) -> u64 {
    if d == 0 {
        return 0;
    }
    let sh = sig_chunk_shift(width);
    if sh == 0 {
        if lo >= 63 {
            return 1u64 << 63;
        }
        let spill = if lo == 0 { 0 } else { d >> (63 - lo) >> 1 };
        return (d << lo) | if spill != 0 { 1u64 << 63 } else { 0 };
    }
    let mut m = 0u64;
    loop {
        let k = lo.saturating_add(d.trailing_zeros()) >> sh;
        if k >= 63 {
            return m | (1u64 << 63);
        }
        m |= 1u64 << k;
        // Skip the rest of chunk `k`: its next chunk starts `next` bits in.
        let next = ((k + 1) << sh) - lo;
        if next >= 64 {
            return m;
        }
        d &= u64::MAX << next;
        if d == 0 {
            return m;
        }
    }
}

/// log2 of the chunk size `sig_span_mask` uses for a `width`-bit signal.
#[inline(always)]
pub fn sig_chunk_shift(width: u32) -> u32 {
    if width <= 64 {
        0
    } else {
        // ceil(log2(ceil(width / 64)))
        let c = width.div_ceil(64);
        32 - (c - 1).leading_zeros()
    }
}

/// Bits read by a two-state stream, per signal, for bit-granular comb
/// sensitivity: `(signal, mask)` with `sig_span_mask` chunks (`u64::MAX`
/// for a whole-signal read), plus every signal the stream stores, once per
/// store instruction. None when the stream holds anything whose reads are
/// not a fixed set of bits: array elements, AST fallbacks, waits, coverage
/// hits (an evaluation count is observable). The match is exhaustive on
/// purpose — a new instruction must be classified before it compiles.
pub fn ts_read_masks(insns: &[TsInsn], widths: &[u32]) -> Option<(Vec<(u32, u64)>, Vec<u32>)> {
    let mut reads: Vec<(u32, u64)> = Vec::new();
    let mut writes: Vec<u32> = Vec::new();
    let wid = |sig: u32| widths.get(sig as usize).copied().unwrap_or(0);
    let add = |reads: &mut Vec<(u32, u64)>, sig: u32, m: u64| {
        if let Some(e) = reads.iter_mut().find(|e| e.0 == sig) {
            e.1 |= m;
        } else {
            reads.push((sig, m));
        }
    };
    // Low contiguous `mask` → its bit count (0 claims the whole signal).
    let nbits = |mask: u64| 64 - mask.leading_zeros();
    for i in insns {
        match i {
            TsInsn::LoadSig { sig, .. }
            | TsInsn::LoadSigNot { sig, .. }
            | TsInsn::LoadSigLogAnd { sig, .. }
            | TsInsn::LoadSigBrNz { sig, .. }
            | TsInsn::BrFalseLoadSig { sig, .. }
            | TsInsn::LoadSigLogOr { sig, .. }
            | TsInsn::LoadSigAnd { sig, .. }
            | TsInsn::LoadSigRepl { sig, .. }
            | TsInsn::WLoadSig { sig, .. }
            | TsInsn::SigRangeDyn { sig, .. } => add(&mut reads, *sig, u64::MAX),
            TsInsn::LoadSig2 { sig1, sig2, .. } => {
                add(&mut reads, *sig1, u64::MAX);
                add(&mut reads, *sig2, u64::MAX);
            }
            TsInsn::SigBit { sig, bit, .. }
            | TsInsn::SigBitW { sig, bit, .. }
            | TsInsn::SigBitNot { sig, bit, .. } => {
                add(&mut reads, *sig, sig_span_mask(wid(*sig), *bit as u32, 1))
            }
            TsInsn::SigBit2 {
                sig1,
                bit1,
                sig2,
                bit2,
                ..
            } => {
                add(
                    &mut reads,
                    *sig1,
                    sig_span_mask(wid(*sig1), *bit1 as u32, 1),
                );
                add(
                    &mut reads,
                    *sig2,
                    sig_span_mask(wid(*sig2), *bit2 as u32, 1),
                );
            }
            TsInsn::SigRange { sig, lo, mask, .. }
            | TsInsn::SigRangeAnd { sig, lo, mask, .. }
            | TsInsn::SigRangeEq { sig, lo, mask, .. } => add(
                &mut reads,
                *sig,
                sig_span_mask(wid(*sig), *lo as u32, nbits(*mask)),
            ),
            TsInsn::SigRangeW { sig, lo, w, .. } | TsInsn::WSigRange { sig, lo, w, .. } => add(
                &mut reads,
                *sig,
                sig_span_mask(wid(*sig), *lo as u32, *w as u32),
            ),
            TsInsn::SigRangeEqC { sig, lo, w, .. } => add(
                &mut reads,
                *sig,
                sig_span_mask(wid(*sig), *lo as u32, *w as u32),
            ),
            TsInsn::LoadSigSigRange {
                sig,
                sig2,
                lo,
                mask,
                ..
            } => {
                add(&mut reads, *sig, u64::MAX);
                add(
                    &mut reads,
                    *sig2,
                    sig_span_mask(wid(*sig2), *lo as u32, nbits(*mask)),
                );
            }
            TsInsn::BrSigFalse { sig, bit, .. } => {
                let m = if *bit == u32::MAX {
                    u64::MAX
                } else {
                    sig_span_mask(wid(*sig), *bit, 1)
                };
                add(&mut reads, *sig, m);
            }
            TsInsn::LogAndStore { sig, .. }
            | TsInsn::AndRangeStore { sig, .. }
            | TsInsn::LogOrStore { sig, .. }
            | TsInsn::OrRangeStore { sig, .. }
            | TsInsn::BitStoreNbaDyn { sig, .. }
            | TsInsn::BitStoreDyn { sig, .. }
            | TsInsn::RangeStoreDyn { sig, .. }
            | TsInsn::RangeStoreNbaDyn { sig, .. }
            | TsInsn::RangeFillXW { sig, .. }
            | TsInsn::RangeFillNbaXW { sig, .. }
            | TsInsn::ConstStoreX { sig, .. }
            | TsInsn::Store { sig, .. }
            | TsInsn::StoreNba { sig, .. }
            | TsInsn::ConstStoreNba { sig, .. }
            | TsInsn::RangeStoreNba { sig, .. }
            | TsInsn::RangeStore { sig, .. }
            | TsInsn::RangeStoreW { sig, .. }
            | TsInsn::RangeStoreNbaW { sig, .. }
            | TsInsn::RangeFillW { sig, .. }
            | TsInsn::RangeFillNbaW { sig, .. }
            | TsInsn::WStore { sig, .. }
            | TsInsn::WStoreNba { sig, .. }
            | TsInsn::WRangeStore { sig, .. }
            | TsInsn::WRangeStoreNba { sig, .. }
            | TsInsn::FStore { sig, .. }
            | TsInsn::FStoreNba { sig, .. } => writes.push(*sig),
            TsInsn::RangeStoreX(p) | TsInsn::RangeStoreXW(p) | TsInsn::ConstStoreNbaX(p) => {
                writes.push(p.sig)
            }
            // A save snapshots a signal the stream is about to store, for
            // the undo after a bail: not an input.
            TsInsn::SaveSig { .. } | TsInsn::SaveSigW { .. } => {}
            TsInsn::ElemLoad(..)
            | TsInsn::WElemLoad(..)
            | TsInsn::ElemStoreNba(..)
            | TsInsn::WElemStoreNba(..)
            | TsInsn::ElemStoreNbaFromSig(..)
            | TsInsn::ElemStore(..)
            | TsInsn::WElemStore(..)
            | TsInsn::FElemStore(..)
            | TsInsn::NbaFromElem(..)
            | TsInsn::WNbaFromElem(..)
            | TsInsn::Fallback(..)
            | TsInsn::QualViolation(..)
            | TsInsn::QualCheck(..)
            | TsInsn::WaitEdge { .. }
            | TsInsn::WaitDelayRaw { .. }
            | TsInsn::WaitDelayInt { .. }
            // The time and a scheduled future write are not signal bits.
            | TsInsn::RealTime { .. }
            | TsInsn::TimeInt { .. }
            | TsInsn::DelayNba(..)
            | TsInsn::CovHit(..) => return None,
            TsInsn::Abort
            | TsInsn::Const { .. }
            | TsInsn::Bit { .. }
            | TsInsn::Range { .. }
            | TsInsn::Xor { .. }
            | TsInsn::And { .. }
            | TsInsn::Or { .. }
            | TsInsn::Sel { .. }
            | TsInsn::Not { .. }
            | TsInsn::XorC { .. }
            | TsInsn::EqC { .. }
            | TsInsn::Add { .. }
            | TsInsn::Sub { .. }
            | TsInsn::Eq { .. }
            | TsInsn::MaskEq { .. }
            | TsInsn::Neq { .. }
            | TsInsn::LogNotAnd { .. }
            | TsInsn::LogNotLogAnd { .. }
            | TsInsn::EqBrFalse { .. }
            | TsInsn::EqCBrFalse { .. }
            | TsInsn::ConstEq { .. }
            | TsInsn::AndOr { .. }
            | TsInsn::Lt { .. }
            | TsInsn::CmpS { .. }
            | TsInsn::BitDyn { .. }
            | TsInsn::Leq { .. }            | TsInsn::Gt { .. }
            | TsInsn::Geq { .. }
            | TsInsn::LogNot { .. }
            | TsInsn::LogAnd { .. }
            | TsInsn::LogOr { .. }
            | TsInsn::Concat { .. }
            | TsInsn::Concat2 { .. }
            | TsInsn::Concat3 { .. }
            | TsInsn::Mask { .. }
            | TsInsn::BrFalse { .. }
            | TsInsn::BrNz { .. }
            | TsInsn::Jmp { .. }
            | TsInsn::JmpPoll { .. }
            | TsInsn::LoopPoll
            | TsInsn::CaseJmp { .. }
            | TsInsn::CaseMaskJmp { .. }
            | TsInsn::RedOr { .. }
            | TsInsn::RedXor { .. }
            | TsInsn::Mod { .. }
            | TsInsn::Div { .. }
            | TsInsn::DivS { .. }
            | TsInsn::Negate { .. }
            | TsInsn::AShr { .. }
            | TsInsn::RangeSelW { .. }
            | TsInsn::WRedOr { .. }
            | TsInsn::WRedAnd { .. }
            | TsInsn::RedAnd { .. }
            | TsInsn::WSel { .. }
            | TsInsn::WConst { .. }
            | TsInsn::WXor { .. }
            | TsInsn::WAnd { .. }
            | TsInsn::WOr { .. }
            | TsInsn::WNot { .. }
            | TsInsn::WRange { .. }
            | TsInsn::WAShr { .. }
            | TsInsn::RangeFromW { .. }
            | TsInsn::BitFromW { .. }
            | TsInsn::WConcat { .. }
            | TsInsn::WMask { .. }
            | TsInsn::WFromN { .. }
            | TsInsn::NFromW { .. }
            | TsInsn::Mul { .. }
            | TsInsn::AddC { .. }
            | TsInsn::Shl { .. }
            | TsInsn::Shr { .. }
            | TsInsn::Repl { .. }
            | TsInsn::WRepl { .. }
            | TsInsn::DropXz { .. }
            | TsInsn::FAdd { .. }
            | TsInsn::FSub { .. }
            | TsInsn::FMul { .. }
            | TsInsn::FDiv { .. }
            | TsInsn::FAddC { .. }
            | TsInsn::FSubC { .. }
            | TsInsn::FMulC { .. }
            | TsInsn::FCmp { .. }
            | TsInsn::FNeg { .. }
            | TsInsn::FNz { .. }
            | TsInsn::IToF { .. }
            | TsInsn::FToI { .. }
            | TsInsn::FMath { .. } => {}
        }
    }
    Some((reads, writes))
}

thread_local! {
    /// Opcode the lowering was on when it gave up — the only way to answer
    /// "why is this block not an island?" on a design you cannot read.
    /// Reported by the XZ_TS_DBG dump.
    static TS_BAIL_AT: std::cell::Cell<(usize, &'static str)> =
        const { std::cell::Cell::new((0, "-")) };
}

/// (stream index, opcode) where the last `lower_two_state` call stopped.
pub fn ts_last_bail() -> (usize, &'static str) {
    TS_BAIL_AT.with(|c| c.get())
}

thread_local! {
    /// Fine-grained reason for the last bail, for arms that carry several
    /// distinct gates. The opcode alone was not enough: the gate census
    /// showed `BlockingAssignRange` accounting for 58% of all interpreter
    /// evaluations on the C906 SoC while its DESTINATION passed every
    /// signal-level check, so the deciding condition had to be named from
    /// inside the arm.
    static TS_GATE_WHY: std::cell::Cell<&'static str> =
        const { std::cell::Cell::new("-") };
}

/// Fine-grained gate label for the last `lower_two_state` bail ("-" when the
/// arm does not carry one).
pub fn ts_last_gate() -> &'static str {
    TS_GATE_WHY.with(|c| c.get())
}

/// Does the block read a signal (or array) BEFORE writing it, on some path,
/// with no write of that signal earlier on that same path?
///
/// Every two-state bail — an x-read, an out-of-range element index — hands
/// the block to the four-state interpreter, which re-runs it from the top
/// against the signal table as the two-state stores left it. That re-run
/// reproduces the aborted run exactly iff no load observed a signal the
/// block itself overwrites later on the same path: `cnt = cnt + 1; ...`
/// followed by a bail would increment twice. Loop counters (`i = 0; ...
/// i = i + 1`) are fine — every read of `i` is dominated by a store.
///
/// Two small dataflow passes over the block's CFG: MUST-stored (intersection
/// over predecessors) protects a read; a read of an unprotected signal is
/// recorded (union), and a later blocking store of a recorded signal is the
/// hazard. Non-blocking assignments queue and never touch the table.
/// Returns the signals whose read-after-write makes a re-run inexact
/// (`sigs`, saved at the top of the stream), the arrays too large to save
/// that way (`journal`: each store into one saves the element it is about
/// to overwrite), or `Err` when a hazard cannot be saved either way or the
/// dataflow did not converge.
fn ts_raw_hazard(
    insns: &[Insn],
    array_first_id: &HashMap<Arc<str>, (usize, i64, i64)>,
    signal_widths: &[u32],
) -> Result<TsHazards, ()> {
    #[derive(PartialEq, Eq, Hash, Clone)]
    enum Base {
        Sig(u32),
        Arr(usize),
        ArrName(String),
    }
    // One access site class: base + bit range. `protects` is false for a
    // store whose bits are not static (dynamic bit / array element), which
    // therefore shields no later read.
    struct Acc {
        base: Base,
        lo: u32,
        hi: u32,
        protects: bool,
    }
    const FULL: (u32, u32) = (0, u32::MAX);
    let arr_base = |a: &ArrayOperand| -> Base {
        match a {
            ArrayOperand::Dense { first_id, .. } => Base::Arr(*first_id),
            ArrayOperand::Named(name) => match array_first_id.get(name.as_str()) {
                Some(&(first, _, _)) => Base::Arr(first),
                None => Base::ArrName(name.clone()),
            },
        }
    };
    let n = insns.len();
    let mut loads: Vec<Acc> = Vec::new();
    let mut stores: Vec<Acc> = Vec::new();
    let mut reads: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut writes: Vec<Option<usize>> = vec![None; n];
    type AccKey = (Base, u32, u32, bool);
    // Linear for the usual handful of access classes; past that through an
    // index (an unrolled reduction loads one signal per trip), which covers
    // a prefix of the append-only list.
    fn intern(v: &mut Vec<Acc>, ix: &mut HashMap<AccKey, usize>, a: Acc) -> usize {
        let found = if v.len() < 16 {
            v.iter().position(|x| {
                x.base == a.base && x.lo == a.lo && x.hi == a.hi && x.protects == a.protects
            })
        } else {
            for (i, x) in v.iter().enumerate().skip(ix.len()) {
                ix.entry((x.base.clone(), x.lo, x.hi, x.protects))
                    .or_insert(i);
            }
            ix.get(&(a.base.clone(), a.lo, a.hi, a.protects)).copied()
        };
        match found {
            Some(i) => i,
            None => {
                v.push(a);
                v.len() - 1
            }
        }
    }
    let mut loads_ix: HashMap<AccKey, usize> = HashMap::default();
    let mut stores_ix: HashMap<AccKey, usize> = HashMap::default();
    let rng = |a: u32, b: u32| -> (u32, u32) { (a.min(b), a.max(b)) };
    // §7.4: the lowering's copy folds a constant-index element store into a
    // store on the element signal. A read of the same array at a run-time
    // index may see that element, so such a store also counts as a store
    // into the array (one that protects no later read).
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for insn in insns {
        if let Insn::LoadArrayElem(d) = insn {
            let t = match d.array.as_ref() {
                ArrayOperand::Dense { first_id, lo, hi, .. } => Some((*first_id, *lo, *hi)),
                ArrayOperand::Named(name) => array_first_id.get(name.as_str()).copied(),
            };
            if let Some((f, lo, hi)) = t {
                let len = (hi - lo).unsigned_abs() as usize + 1;
                if !spans.contains(&(f, len)) {
                    spans.push((f, len));
                }
            }
        }
    }
    let span_of = |sig: u32| -> Option<usize> {
        let s = sig as usize;
        spans.iter().find(|&&(f, len)| s >= f && s < f + len).map(|&(f, _)| f)
    };
    for (i, insn) in insns.iter().enumerate() {
        let mut ld = |base: Base, r: (u32, u32)| {
            reads[i].push(intern(
                &mut loads,
                &mut loads_ix,
                Acc {
                    base,
                    lo: r.0,
                    hi: r.1,
                    protects: false,
                },
            ));
        };
        match insn {
            Insn::LoadSignal(_, sig) => ld(Base::Sig(*sig), FULL), Insn::LoadSignalSigned(_, sig) => ld(Base::Sig(*sig), FULL),
            Insn::LoadSignalBit(_, sig, b) => ld(Base::Sig(*sig), (*b, *b)),
            Insn::LoadSignalRange(b_load_signal_range) => { let (_, sig, l, r) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right); ld(Base::Sig(*sig), rng(*l, *r))},
            Insn::BranchIfSignalFalse(sig, _, b) => ld(
                Base::Sig(*sig),
                if *b == u32::MAX { FULL } else { (*b, *b) },
            ),
            Insn::LoadArrayElem(b_load_array_elem) => { let (_, arr, _) = (&b_load_array_elem.dest, &b_load_array_elem.array, &b_load_array_elem.index_reg); ld(arr_base(arr), FULL)},
            Insn::NbaAssignArrayRead(d) => {
                ld(arr_base(&d.array), FULL);
                ld(Base::Sig(d.idx_sig), FULL);
            }
            _ => {}
        }
        let st = match insn {
            Insn::BlockingAssignDelayedReg(d) => Some(Acc {
                base: Base::Sig(d.signal_id),
                lo: 0,
                hi: u32::MAX,
                protects: true,
            }),
            Insn::BlockingAssign(sig, _, _) => Some(Acc {
                base: Base::Sig(*sig),
                lo: 0,
                hi: u32::MAX,
                protects: true,
            }), Insn::BlockingAssignString(sig, _) => Some(Acc {
                base: Base::Sig(*sig),
                lo: 0,
                hi: u32::MAX,
                protects: true,
            }), Insn::BlockingAssignDelayed(b_blocking_assign_delayed) => { let (sig, _, _) = (&b_blocking_assign_delayed.signal_id, &b_blocking_assign_delayed.value_reg, &b_blocking_assign_delayed.delay); Some(Acc {
                base: Base::Sig(*sig),
                lo: 0,
                hi: u32::MAX,
                protects: true,
            }) },
            Insn::BlockingAssignRange(b_blocking_assign_range) => {let (sig, hi, lo, _) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg);
                let r = rng(*hi, *lo);
                Some(Acc {
                    base: Base::Sig(*sig),
                    lo: r.0,
                    hi: r.1,
                    protects: true,
                })
            }
            Insn::BlockingAssignDelayedSliceReg(d) => Some(Acc {
                base: Base::Sig(d.signal_id),
                lo: u32::from(d.lo),
                hi: u32::from(d.lo) + u32::from(d.width) - 1,
                protects: true,
            }),
            Insn::BlockingAssignBitDyn(sig, _, _) => Some(Acc {
                base: Base::Sig(*sig),
                lo: 0,
                hi: u32::MAX,
                protects: false,
            }),
            Insn::BlockingAssignArray(d) => Some(Acc {
                base: arr_base(&d.array),
                lo: 0,
                hi: u32::MAX,
                protects: false,
            }),
            Insn::BlockingAssignArrayRange(d) => Some(Acc {
                base: arr_base(&d.array),
                lo: 0,
                hi: u32::MAX,
                protects: false,
            }),
            _ => None,
        };
        // A folded element store (see `spans`) stores into its array.
        let st = match st {
            Some(Acc { base: Base::Sig(sg), .. }) if span_of(sg).is_some() => Some(Acc {
                base: Base::Arr(span_of(sg).unwrap_or_default()),
                lo: 0,
                hi: u32::MAX,
                protects: false,
            }),
            other => other,
        };
        if let Some(a) = st {
            writes[i] = Some(intern(&mut stores, &mut stores_ix, a));
        }
    }
    if stores.is_empty() || loads.is_empty() {
        return Ok(TsHazards::default());
    }
    let (nl, ns) = (loads.len(), stores.len());
    if nl > 4096 || ns > 4096 {
        return Err(());
    }
    // covers[L]: store classes whose static range contains load class L.
    // overlaps[S]: load classes whose range meets store class S.
    let covers: Vec<Vec<usize>> = loads
        .iter()
        .map(|l| {
            stores
                .iter()
                .enumerate()
                .filter(|(_, s)| s.protects && s.base == l.base && s.lo <= l.lo && s.hi >= l.hi)
                .map(|(j, _)| j)
                .collect()
        })
        .collect();
    let overlaps: Vec<Vec<usize>> = stores
        .iter()
        .map(|s| {
            loads
                .iter()
                .enumerate()
                .filter(|(_, l)| l.base == s.base && l.lo <= s.hi && s.lo <= l.hi)
                .map(|(j, _)| j)
                .collect()
        })
        .collect();
    let lw = nl.div_ceil(64);
    let sw = ns.div_ceil(64);
    let succs = |i: usize| -> Vec<usize> {
        match &insns[i] {
            Insn::Jump(t) => vec![*t as usize],
            Insn::BranchIfFalse(_, t) => vec![i + 1, *t as usize], Insn::BranchUnlessZero(_, t) => vec![i + 1, *t as usize], Insn::BranchIfSignalFalse(_, t, _) => vec![i + 1, *t as usize], Insn::CmpBranch(b_cmp_branch) => { let (_, _, _, _, t) = (&b_cmp_branch.kind, &b_cmp_branch.l, &b_cmp_branch.r, &b_cmp_branch.r#tmp, &b_cmp_branch.target); vec![i + 1, *t as usize] },
            Insn::CmpBranchConst(d) => vec![i + 1, d.target as usize],
            Insn::CaseJump(_, cj) => cj
                .table
                .iter()
                .chain(std::iter::once(&cj.default))
                .map(|&t| t as usize)
                .collect(),
            Insn::CaseMaskJump(_, mj) => mj
                .table
                .iter()
                .chain(std::iter::once(&mj.xz_path))
                .map(|&t| t as usize)
                .collect(),
            _ => vec![i + 1],
        }
    };
    let bit = |v: &[u64], k: usize| (v[k >> 6] >> (k & 63)) & 1 != 0;
    // must_in over store classes (intersection; top = all-ones except the
    // entry), unprot_in over load classes (union).
    let mut must_in: Vec<Vec<u64>> = vec![vec![u64::MAX; sw]; n + 1];
    must_in[0] = vec![0; sw];
    let mut unprot_in: Vec<Vec<u64>> = vec![vec![0; lw]; n + 1];
    let mut must_out: Vec<Vec<u64>> = vec![vec![u64::MAX; sw]; n];
    let mut unprot_out: Vec<Vec<u64>> = vec![vec![0; lw]; n];
    let mut hazards: Vec<u32> = Vec::new();
    let mut arr_hazards: Vec<usize> = Vec::new();
    let mut changed = true;
    let mut sweeps = 0;
    while changed {
        changed = false;
        sweeps += 1;
        if sweeps > 64 {
            return Err(());
        }
        for i in 0..n {
            let mut mo = must_in[i].clone();
            let mut uo = unprot_in[i].clone();
            for &l in &reads[i] {
                let protected = covers[l].iter().any(|&sidx| bit(&must_in[i], sidx));
                if !protected {
                    uo[l >> 6] |= 1u64 << (l & 63);
                }
            }
            if let Some(sidx) = writes[i] {
                if overlaps[sidx].iter().any(|&l| bit(&unprot_in[i], l)) {
                    match stores[sidx].base {
                        Base::Sig(sg) => {
                            if !hazards.contains(&sg) {
                                hazards.push(sg);
                            }
                        }
                        // A dense array the block reads and then stores at
                        // a run-time index: every element is a hazard.
                        Base::Arr(first) => {
                            if !arr_hazards.contains(&first) {
                                arr_hazards.push(first);
                            }
                        }
                        Base::ArrName(_) => return Err(()),
                    }
                }
                mo[sidx >> 6] |= 1u64 << (sidx & 63);
            }
            if mo != must_out[i] || uo != unprot_out[i] {
                changed = true;
                must_out[i] = mo;
                unprot_out[i] = uo;
            }
            for t in succs(i) {
                if t > n {
                    continue;
                }
                let mut ch = false;
                for w in 0..sw {
                    let nm = must_in[t][w] & must_out[i][w];
                    if nm != must_in[t][w] {
                        must_in[t][w] = nm;
                        ch = true;
                    }
                }
                for w in 0..lw {
                    let nu = unprot_in[t][w] | unprot_out[i][w];
                    if nu != unprot_in[t][w] {
                        unprot_in[t][w] = nu;
                        ch = true;
                    }
                }
                if ch {
                    changed = true;
                }
            }
        }
    }
    // Expand array hazards to their elements (each saved and restored like
    // a signal), for small dense arrays of unpacked cells. An array past
    // that budget is journaled instead: each store into it saves the
    // element it overwrites, so the cost follows the stores the run makes,
    // not the array's size (a bank of state variables updated in a loop).
    let mut n_elems = 0usize;
    let mut journal: Vec<(usize, usize)> = Vec::new();
    let has_wait = insns
        .iter()
        .any(|i| matches!(i, Insn::WaitEdge(..) | Insn::WaitDelayReg(..)));
    for first in arr_hazards {
        let span = insns.iter().find_map(|insn| {
            let a = match insn {
                Insn::LoadArrayElem(d) => &d.array,
                Insn::BlockingAssignArray(d) => &d.array,
                Insn::BlockingAssignArrayRange(d) => &d.array,
                _ => return None,
            };
            let (f, lo, hi) = match a.as_ref() {
                ArrayOperand::Dense { first_id, lo, hi, .. } => (*first_id, *lo, *hi),
                ArrayOperand::Named(name) => *array_first_id.get(name.as_str())?,
            };
            (f == first).then_some((lo.min(hi), lo.max(hi)))
        });
        let Some((lo, hi)) = span else {
            return Err(());
        };
        let len = (hi - lo) as usize + 1;
        if crate::compiler::simulator::is_packed_id(first + len)
            || u32::try_from(first + len).is_err()
        {
            return Err(());
        }
        if n_elems + len > TS_ARRAY_HAZARD_MAX {
            // A process wait restarts the saves at each resume; journaled
            // stores are not tied to one, so such a stream keeps the VM.
            // The journal stores narrow saves only.
            if has_wait
                || len > TS_ARRAY_JOURNAL_MAX
                || first + len > signal_widths.len()
                || signal_widths[first..first + len]
                    .iter()
                    .any(|&w| w == 0 || w > 64)
            {
                return Err(());
            }
            journal.push((first, len));
            continue;
        }
        n_elems += len;
        for e in first..first + len {
            if !hazards.contains(&(e as u32)) {
                hazards.push(e as u32);
            }
        }
    }
    Ok(TsHazards { sigs: hazards, journal })
}

/// `ts_raw_hazard`'s result.
#[derive(Default)]
struct TsHazards {
    /// Read-after-write signals (and small arrays' elements), saved at the
    /// top of the stream.
    sigs: Vec<u32>,
    /// Arrays as (first element id, length) whose every store saves the
    /// element it overwrites (`TsElemOp::journal`, or a `SaveSig` ahead of
    /// a constant-index store).
    journal: Vec<(usize, usize)>,
}

/// The stream indices control can reach right after `ins` at index `i`
/// (a process wait counts as falling through).
fn ts_successors(ins: &TsInsn, i: usize) -> Vec<usize> {
    use TsInsn as T;
    match ins {
        T::Jmp { t } | T::JmpPoll { t } => vec![*t as usize],
        T::BrFalse { t, .. }
        | T::BrNz { t, .. }
        | T::BrSigFalse { t, .. }
        | T::LoadSigBrNz { t, .. }
        | T::BrFalseLoadSig { t, .. }
        | T::EqBrFalse { t, .. }
        | T::EqCBrFalse { t, .. } => vec![*t as usize, i + 1],
        T::CaseJmp { cj, .. } => cj
            .table
            .iter()
            .chain(std::iter::once(&cj.default))
            .map(|&t| t as usize)
            .collect(),
        T::CaseMaskJmp { mj, .. } => mj.mj.table.iter().map(|&t| t as usize).collect(),
        T::Abort => Vec::new(),
        _ => vec![i + 1],
    }
}

/// `TsInsn::DivS`: `Value::div`/`Value::modulo` on two signed operands of
/// at most 64 bits, None for a zero divisor.
#[inline]
pub fn ts_divs(a: u64, b: u64, sa: u8, sb: u8, rem: bool, mask: u64) -> Option<u64> {
    let x = ((a << sa) as i64) >> sa;
    let y = ((b << sb) as i64) >> sb;
    if y == 0 {
        return None;
    }
    Some((if rem { x.wrapping_rem(y) } else { x.wrapping_div(y) }) as u64 & mask)
}

/// A statement that only reports (`$error`, `$warning`, `$display` and
/// kin, possibly inside a named block): running it is the only effect.
fn ts_is_report(st: &crate::ast::stmt::Statement) -> bool {
    use crate::ast::stmt::StatementKind as K;
    match &st.kind {
        K::SeqBlock { stmts, .. } => stmts.iter().all(ts_is_report),
        K::Expr(e) => matches!(&e.kind, ExprKind::SystemCall(c) if matches!(
            c.name.as_str(),
            "$error" | "$warning" | "$info" | "$fatal" | "$display" | "$write" | "$fwrite" | "$fdisplay"
        )),
        _ => false,
    }
}

/// Every element of the dense array `first` over `[lo, hi]` is a 64-bit real.
fn ts_real_array(
    first: usize,
    lo: i64,
    hi: i64,
    signal_widths: &[u32],
    signal_real: &[bool],
) -> bool {
    let len = (hi - lo).unsigned_abs() as usize + 1;
    hi >= lo
        && len <= 1 << 16
        && first + len <= signal_widths.len()
        && (first..first + len).all(|e| signal_real[e] && signal_widths[e] == 64)
}

/// Most array elements a block saves for a bail (`ts_raw_hazard`).
const TS_ARRAY_HAZARD_MAX: usize = 256;

/// Largest array a block journals (`TsHazards::journal`); `ts_real_array`
/// takes the same bound.
const TS_ARRAY_JOURNAL_MAX: usize = 1 << 16;

/// Peephole over a lowered stream: the eight adjacent opcode pairs that a
/// c906 census put at 17% of all two-state instructions collapse into one
/// fused instruction each. A pair is only fused when its second half is not
/// a branch target; every branch target is then remapped.
pub(super) fn fuse_ts_pairs(out: &mut Vec<TsInsn>) {
    let n = out.len();
    if n < 2 {
        return;
    }
    let mut is_tgt = vec![false; n + 1];
    for i in out.iter() {
        match i {
            TsInsn::BrSigFalse { t, .. }
            | TsInsn::BrFalse { t, .. }
            | TsInsn::BrNz { t, .. }
            | TsInsn::EqCBrFalse { t, .. }
            | TsInsn::Jmp { t } => {
                if (*t as usize) <= n {
                    is_tgt[*t as usize] = true;
                }
            }
            TsInsn::CaseMaskJmp { mj, .. } => {
                let mj = &mj.mj;
                for t in mj.table.iter().chain(std::iter::once(&mj.xz_path)) {
                    if (*t as usize) <= n {
                        is_tgt[*t as usize] = true;
                    }
                }
            }
            TsInsn::CaseJmp { cj, .. } => {
                for t in cj.table.iter().chain(std::iter::once(&cj.default)) {
                    if (*t as usize) <= n {
                        is_tgt[*t as usize] = true;
                    }
                }
            }
            _ => {}
        }
    }
    let mut fused: Vec<TsInsn> = Vec::with_capacity(n);
    let mut new_of: Vec<u32> = vec![0; n + 1];
    let mut i = 0;
    let mut any = false;
    while i < n {
        new_of[i] = fused.len() as u32;
        // Three-instruction form: `LoadSig(data) ; LoadSig(index) ;
        // ElemStoreNba { s: data, idx: index }` (the lowering emits the data
        // load first). The data load folds into the x-tolerant
        // `ElemStoreNbaFromSig`; the index load stays. Checked before the
        // pair rules so the two-load merge does not pre-empt it.
        if i + 2 < n && !is_tgt[i + 1] && !is_tgt[i + 2] {
            if let (
                TsInsn::LoadSig { d: d1, sig: sig1 },
                TsInsn::LoadSig { d: d2, sig: sig2 },
                TsInsn::ElemStoreNba(op),
            ) = (&out[i], &out[i + 1], &out[i + 2])
            {
                if op.s == *d1 && op.idx == *d2 {
                    new_of[i + 1] = fused.len() as u32;
                    fused.push(TsInsn::LoadSig { d: *d2, sig: *sig2 });
                    new_of[i + 2] = fused.len() as u32;
                    fused.push(TsInsn::ElemStoreNbaFromSig(Box::new(TsElemStoreFromSig {
                        sig: *sig1,
                        dl: *d1,
                        op: (**op).clone(),
                    })));
                    any = true;
                    i += 3;
                    continue;
                }
            }
        }
        let f = if i + 1 < n && !is_tgt[i + 1] {
            match (&out[i], &out[i + 1]) {
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::ElemStoreNba(op)) if op.s == *dl => {
                    Some(TsInsn::ElemStoreNbaFromSig(Box::new(TsElemStoreFromSig {
                        sig: *sig,
                        dl: *dl,
                        op: (**op).clone(),
                    })))
                }
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::LogNot { d, s }) if s == dl => {
                    Some(TsInsn::LoadSigNot {
                        dl: *dl,
                        d: *d,
                        sig: *sig,
                    })
                }
                (
                    TsInsn::SigRange {
                        d: dr,
                        sig,
                        lo,
                        mask,
                    },
                    TsInsn::EqC { d, s, k },
                ) if s == dr
                    && *lo < 64
                    && mask.count_ones() as u64 == 64 - mask.leading_zeros() as u64 =>
                {
                    Some(TsInsn::SigRangeEqC {
                        dr: *dr,
                        d: *d,
                        sig: *sig,
                        lo: *lo as u8,
                        w: (64 - mask.leading_zeros()) as u8,
                        k: *k,
                    })
                }
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::LogAnd { d, a, b })
                    if a == dl || b == dl =>
                {
                    Some(TsInsn::LoadSigLogAnd {
                        dl: *dl,
                        sig: *sig,
                        d: *d,
                        a: *a,
                        b: *b,
                    })
                }
                (TsInsn::LogNot { d: dn, s }, TsInsn::And { d, a, b }) if a == dn || b == dn => {
                    Some(TsInsn::LogNotAnd {
                        dn: *dn,
                        s: *s,
                        d: *d,
                        a: *a,
                        b: *b,
                    })
                }
                (TsInsn::LogNot { d: dn, s }, TsInsn::LogAnd { d, a, b }) if a == dn || b == dn => {
                    Some(TsInsn::LogNotLogAnd {
                        dn: *dn,
                        s: *s,
                        d: *d,
                        a: *a,
                        b: *b,
                    })
                }
                (TsInsn::LogAnd { d, a, b }, TsInsn::Store { sig, s, mask }) if s == d => {
                    Some(TsInsn::LogAndStore {
                        d: *d,
                        a: *a,
                        b: *b,
                        sig: *sig,
                        mask: *mask,
                    })
                }
                (
                    TsInsn::And { d, a, b },
                    TsInsn::RangeStore {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    },
                ) if s == d && *mask == ts_mask(*hi - *lo + 1) => Some(TsInsn::AndRangeStore {
                    d: *d,
                    a: *a,
                    b: *b,
                    sig: *sig,
                    hi: *hi,
                    lo: *lo,
                }),
                (TsInsn::SigBit { d: db, sig, bit }, TsInsn::LogNot { d, s }) if s == db => {
                    Some(TsInsn::SigBitNot {
                        db: *db,
                        d: *d,
                        sig: *sig,
                        bit: *bit,
                    })
                }
                (TsInsn::LoadSig { d: d1, sig: sig1 }, TsInsn::LoadSig { d: d2, sig: sig2 }) => {
                    Some(TsInsn::LoadSig2 {
                        d1: *d1,
                        sig1: *sig1,
                        d2: *d2,
                        sig2: *sig2,
                    })
                }
                (
                    TsInsn::SigBit {
                        d: d1,
                        sig: sig1,
                        bit: bit1,
                    },
                    TsInsn::SigBit {
                        d: d2,
                        sig: sig2,
                        bit: bit2,
                    },
                ) => Some(TsInsn::SigBit2 {
                    d1: *d1,
                    sig1: *sig1,
                    bit1: *bit1,
                    d2: *d2,
                    sig2: *sig2,
                    bit2: *bit2,
                }),
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::BrNz { s, t }) if s == dl => {
                    Some(TsInsn::LoadSigBrNz {
                        dl: *dl,
                        sig: *sig,
                        t: *t,
                    })
                }
                (TsInsn::BrFalse { s, t }, TsInsn::LoadSig { d: dl, sig }) => {
                    Some(TsInsn::BrFalseLoadSig {
                        s: *s,
                        t: *t,
                        dl: *dl,
                        sig: *sig,
                    })
                }
                (TsInsn::Eq { d, a, b }, TsInsn::BrFalse { s, t }) if s == d => {
                    Some(TsInsn::EqBrFalse {
                        d: *d,
                        a: *a,
                        b: *b,
                        t: *t,
                    })
                }
                (TsInsn::EqC { d, s, k }, TsInsn::BrFalse { s: condition, t })
                    if condition == d =>
                {
                    Some(TsInsn::EqCBrFalse {
                        d: *d,
                        s: *s,
                        k: *k,
                        t: *t,
                    })
                }
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::LogOr { d, a, b })
                    if a == dl || b == dl =>
                {
                    Some(TsInsn::LoadSigLogOr {
                        dl: *dl,
                        sig: *sig,
                        d: *d,
                        a: *a,
                        b: *b,
                    })
                }
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::And { d, a, b }) if a == dl || b == dl => {
                    Some(TsInsn::LoadSigAnd {
                        dl: *dl,
                        sig: *sig,
                        d: *d,
                        a: *a,
                        b: *b,
                    })
                }
                (TsInsn::LoadSig { d: dl, sig }, TsInsn::Repl { d, s, w, count }) if s == dl => {
                    Some(TsInsn::LoadSigRepl {
                        dl: *dl,
                        sig: *sig,
                        d: *d,
                        w: *w,
                        count: *count,
                    })
                }
                (
                    TsInsn::LoadSig { d: dl, sig },
                    TsInsn::SigRange {
                        d,
                        sig: sig2,
                        lo,
                        mask,
                    },
                ) => Some(TsInsn::LoadSigSigRange {
                    dl: *dl,
                    sig: *sig,
                    d: *d,
                    sig2: *sig2,
                    lo: *lo,
                    mask: *mask,
                }),
                (
                    TsInsn::SigRange {
                        d: dr,
                        sig,
                        lo,
                        mask,
                    },
                    TsInsn::And { d, a, b },
                ) if a == dr || b == dr => Some(TsInsn::SigRangeAnd {
                    dr: *dr,
                    sig: *sig,
                    lo: *lo,
                    mask: *mask,
                    d: *d,
                    a: *a,
                    b: *b,
                }),
                (
                    TsInsn::SigRange {
                        d: dr,
                        sig,
                        lo,
                        mask,
                    },
                    TsInsn::Eq { d, a, b },
                ) if a == dr || b == dr => Some(TsInsn::SigRangeEq {
                    dr: *dr,
                    sig: *sig,
                    lo: *lo,
                    mask: *mask,
                    d: *d,
                    a: *a,
                    b: *b,
                }),
                (TsInsn::Const { d: dc, v }, TsInsn::Eq { d, a, b }) if a == dc || b == dc => {
                    Some(TsInsn::ConstEq {
                        dc: *dc,
                        v: *v,
                        d: *d,
                        a: *a,
                        b: *b,
                    })
                }
                (TsInsn::LogOr { d, a, b }, TsInsn::Store { sig, s, mask }) if s == d => {
                    Some(TsInsn::LogOrStore {
                        d: *d,
                        a: *a,
                        b: *b,
                        sig: *sig,
                        mask: *mask,
                    })
                }
                (
                    TsInsn::And {
                        d: d1,
                        a: a1,
                        b: b1,
                    },
                    TsInsn::Or { d, a, b },
                ) if a == d1 || b == d1 => Some(TsInsn::AndOr {
                    d1: *d1,
                    a1: *a1,
                    b1: *b1,
                    d: *d,
                    a: *a,
                    b: *b,
                }),
                (
                    TsInsn::Or { d, a, b },
                    TsInsn::RangeStore {
                        sig,
                        hi,
                        lo,
                        s,
                        mask,
                    },
                ) if s == d && *mask == ts_mask(*hi - *lo + 1) => Some(TsInsn::OrRangeStore {
                    d: *d,
                    a: *a,
                    b: *b,
                    sig: *sig,
                    hi: *hi,
                    lo: *lo,
                }),
                _ => None,
            }
        } else {
            None
        };
        if let Some(f) = f {
            new_of[i + 1] = fused.len() as u32;
            fused.push(f);
            any = true;
            i += 2;
        } else {
            fused.push(out[i].clone());
            i += 1;
        }
    }
    if !any {
        return;
    }
    new_of[n] = fused.len() as u32;
    for insn in fused.iter_mut() {
        match insn {
            TsInsn::BrSigFalse { t, .. }
            | TsInsn::BrFalse { t, .. }
            | TsInsn::BrNz { t, .. }
            | TsInsn::LoadSigBrNz { t, .. }
            | TsInsn::BrFalseLoadSig { t, .. }
            | TsInsn::EqBrFalse { t, .. }
            | TsInsn::EqCBrFalse { t, .. }
            | TsInsn::Jmp { t } => *t = new_of[(*t as usize).min(n)],
            TsInsn::CaseMaskJmp { mj, .. } => {
                let mj = &mut mj.mj;
                for t in mj.table.iter_mut().chain(std::iter::once(&mut mj.xz_path)) {
                    *t = new_of[(*t as usize).min(n)];
                }
            }
            TsInsn::CaseJmp { cj, .. } => {
                for t in cj.table.iter_mut().chain(std::iter::once(&mut cj.default)) {
                    *t = new_of[(*t as usize).min(n)];
                }
            }
            _ => {}
        }
    }
    *out = fused;
}

const _: () = assert!(
    std::mem::size_of::<TsInsn>() <= 24,
    "TsInsn grew past 24 bytes"
);

/// Calls `f` with every register `ins` defines, in place or as a destination.
fn ts_for_each_reg_def(ins: &Insn, mut f: impl FnMut(RegId)) {
    if let Some(d) = BytecodeCompiler::dest_reg(ins) {
        f(d);
    }
    if let Some(a) = BytecodeCompiler::in_place_reg(ins) {
        f(a);
    }
    match ins {
        Insn::CmpBranchConst(d) => f(d.tmp),
        Insn::BinOpConstAdd2(a) => {
            f(a.d1);
            f(a.d2);
        }
        Insn::EvalExprFallback(b_eval_expr_fallback) => { let (_, d, _) = (&b_eval_expr_fallback.fallback, &b_eval_expr_fallback.dest, &b_eval_expr_fallback.width); f(*d) }, Insn::LoadDynElem(b_load_dyn_elem) => { let (d, _, _) = (&b_load_dyn_elem.dest, &b_load_dyn_elem.op, &b_load_dyn_elem.index_reg); f(*d) }, Insn::QueuePop(d, ..) => f(*d), Insn::Format(d, _) => f(*d), Insn::StrOp(b_str_op) => { let (d, _, _) = (&b_str_op.dest, &b_str_op.kind, &b_str_op.args); f(*d) },
        _ => {}
    }
}

/// For each instruction index, the earliest forward branch that targets it.
fn ts_earliest_forward_branch(insns: &[Insn]) -> Vec<Option<usize>> {
    let mut earliest: Vec<Option<usize>> = vec![None; insns.len() + 1];
    for (i, insn) in insns.iter().enumerate() {
        let mut note = |t: u32| {
            if let Some(slot) = earliest.get_mut(t as usize)
                && t as usize > i
                && slot.is_none()
            {
                *slot = Some(i);
            }
        };
        match insn {
            Insn::BranchIfFalse(_, t)
            | Insn::BranchUnlessZero(_, t)
            | Insn::BranchIfSignalFalse(_, t, _)
            | Insn::Jump(t) => note(*t),
            Insn::CmpBranch(bx) => note(bx.target),
            Insn::CmpBranchConst(d) => note(d.target),
            Insn::CaseJump(_, cj) => {
                cj.table.iter().for_each(|&t| note(t));
                note(cj.default);
            }
            Insn::CaseMaskJump(_, mj) => {
                mj.table.iter().for_each(|&t| note(t));
                note(mj.xz_path);
            }
            _ => {}
        }
    }
    earliest
}

/// Lowering state for `lower_two_state`.
///
/// Construction (`new`) computes every block-independent analysis exactly
/// once; execution (`run`) consumes the precomputed tables and the mutable
/// per-register/per-signal worklists. Keeping the state on one struct makes
/// the ~50 interacting locals explicit and lets the phases be read and
/// maintained in isolation instead of as one 5,000-line free function.
struct TsLoweringState<'a> {
    // ---- borrowed inputs ----
    cb: &'a CompiledBlock,
    signal_widths: &'a [u32],
    signal_signed: &'a [bool],
    signal_real: &'a [bool],
    array_first_id: &'a HashMap<Arc<str>, (usize, i64, i64)>,
    // Folded copy of `cb.instructions` when array-store folding applies
    // (`fold_const_regs_masked`); `run` derives `insns` from this or from
    // `cb.instructions` directly.
    folded: Option<Vec<Insn>>,

    // ---- mutable block state prepared by `new`, consumed by `run` ----
    out: Vec<TsInsn>,
    rw: Vec<Option<u32>>,
    max_wide: u32,
    has_wait: bool,
    has_wild_case: bool,
    report_abort: bool,
    has_case_eq: bool,
    wait_regs: Vec<(u32, Box<[(u16, u32, bool)]>)>,
    skip_next: bool,
    wait_resume_fix: Vec<(u32, u32)>,
    rc: Vec<Option<u64>>,
    rneg: Vec<Option<u64>>,
    sg: Vec<bool>,
    rr: Vec<bool>,
    rkind: Vec<u8>,
    any_real: bool,
    scratch_used: bool,
}

pub fn lower_two_state(
    cb: &CompiledBlock,
    signal_widths: &[u32],
    signal_signed: &[bool],
    signal_real: &[bool],
    array_first_id: &HashMap<Arc<str>, (usize, i64, i64)>,
) -> Option<TwoStateBlock> {
    TsLoweringState::new(cb, signal_widths, signal_signed, signal_real, array_first_id)?.run()
}

impl<'a> TsLoweringState<'a> {
    fn new(
        cb: &'a CompiledBlock,
        signal_widths: &'a [u32],
        signal_signed: &'a [bool],
        signal_real: &'a [bool],
        array_first_id: &'a HashMap<Arc<str>, (usize, i64, i64)>,
    ) -> Option<Self> {
    // Constant-index array stores fold to stores on the element signal for
    // the lowering only (see `fold_const_regs_masked`); the copy is 1:1 with
    // the original, so every stream index below still names the same
    // four-state instruction.
    let folded: Option<Vec<Insn>> = if cb.instructions.iter().any(|i| {
        matches!(
            i,
            Insn::NbaAssignArrayRange(..)
                | Insn::BlockingAssignArrayRange(..)
                | Insn::NbaAssignArray(..)
                | Insn::BlockingAssignArray(..)
        )
    }) {
        let mut v = cb.instructions.clone();
        BytecodeCompiler::fold_const_regs_masked(&mut v, signal_widths, FOLD_STORES_LOWERING);
        debug_assert_eq!(v.len(), cb.instructions.len());
        Some(v)
    } else {
        None
    };
    let insns: &[Insn] = match &folded {
        Some(v) => v.as_slice(),
        None => cb.instructions.as_slice(),
    };
    let n = insns.len();
    let out: Vec<TsInsn> = Vec::with_capacity(n);
    // Static width per register. A register REDEFINED with a different width
    // (possible for loop-var slots, which are mutable) bails: stream-order
    // width tracking can't represent it.
    let rw: Vec<Option<u32>> = vec![None; cb.num_regs as usize];
    // Widest register defined in the block: picks the wide bank's word count.
    let max_wide: u32 = 0;
    // Process-FSM wait bookkeeping (see `TwoStateBlock::has_wait`).
    let has_wait = false;
    // Wildcard compares (`casez`/`casex`) lower to masked equalities that
    // are exact only on an x-free selector; the x-plane executor does not
    // get such streams (a z selector bit is a wildcard there, not an x).
    let has_wild_case = false;
    // A report path lowered to `TsInsn::Abort` (stores may precede it).
    let report_abort = false;
    // `===` lowers to the same `Eq`/`EqC` as `==` (they agree on x-free
    // operands); only the x-plane executor would tell them apart, so a
    // stream with a case equality stays off it.
    let has_case_eq = false;
    let wait_regs: Vec<(u32, Box<[(u16, u32, bool)]>)> = Vec::new();
    let skip_next = false;
    // Resume points are moved back onto the hazard saves that follow the
    // wait (a branch landing there runs the saves too, which is harmless).
    let wait_resume_fix: Vec<(u32, u32)> = Vec::new();
    // Constant value per register (from LoadConst), for folding const-index
    // array writes into static element stores. Cleared on any redefinition.
    let rc: Vec<Option<u64>> = vec![None; cb.num_regs as usize];
    // Own-width bit pattern of a register holding a NEGATIVE signed
    // constant (`rc` stays None for it, see `LoadConst`). Only a widening
    // `Resize` reads it, to sign-extend the constant at lowering time;
    // cleared wherever `rc` is.
    let rneg: Vec<Option<u64>> = vec![None; cb.num_regs as usize];
    // §6.11.1 signedness per register. Registers stay unsigned bit patterns;
    // the flag only decides (a) which relational compares are signed and
    // (b) where an implicit widening would have to sign-extend — `mn!`
    // (maybe negative) gates those, so a signed register whose value is a
    // known non-negative constant keeps lowering exactly as before.
    let sg: Vec<bool> = vec![false; cb.num_regs as usize];
    // §6.12 realness per register: `rr[r]` while `r` holds a real (its f64
    // bits in the u64 file). `rkind` remembers what each register was last
    // defined as (0 never, 1 integral, 2 real): a register defined both
    // ways is a phi conflict exactly like a width change (`wconf`), since
    // the four-state VM decides realness per value at run time.
    let rr: Vec<bool> = vec![false; cb.num_regs as usize];
    let rkind: Vec<u8> = vec![0; cb.num_regs as usize];
    let any_real = false;
    let scratch_used = false;
    Some(Self {
        cb,
        signal_widths,
        signal_signed,
        signal_real,
        array_first_id,
        folded,
        out,
        rw,
        max_wide,
        has_wait,
        has_wild_case,
        report_abort,
        has_case_eq,
        wait_regs,
        skip_next,
        wait_resume_fix,
        rc,
        rneg,
        sg,
        rr,
        rkind,
        any_real,
        scratch_used,
    })
}

    /// Lower one compiled block. Pure precomputation is done in `new`;
    /// this runs the forward instruction walk and the post-passes.
    fn run(&mut self) -> Option<TwoStateBlock> {
        let TsLoweringState {
            cb,
            signal_widths,
            signal_signed,
            signal_real,
            array_first_id,
            ref folded,
            ref mut out,
            ref mut rw,
            mut max_wide,
            mut has_wait,
            mut has_wild_case,
            mut report_abort,
            mut has_case_eq,
            ref mut wait_regs,
            mut skip_next,
            ref mut wait_resume_fix,
            ref mut rc,
            ref mut rneg,
            ref mut sg,
            ref mut rr,
            ref mut rkind,
            mut any_real,
            mut scratch_used,
        } = *self;
        let insns: &[Insn] = match folded {
            Some(v) => v.as_slice(),
            None => cb.instructions.as_slice(),
        };
        let n = insns.len();
        // Two scratch registers past the block's own, for operand conversions
        // (an integral operand of a real operation, a real condition's truth
        // value); each is consumed by the instruction right after its write.
        let s0: u16 = u16::try_from(cb.num_regs).ok()?;
        let s1: u16 = s0.checked_add(1)?;
        let _ = s1.checked_add(1)?;
        let mut side_effects = false;
        macro_rules! mn {
            ($r:expr) => {{
                let r = $r as usize;
                sg[r]
                    && !matches!((rc[r], rw[r]), (Some(v), Some(w)) if w == 0 || (v >> (w - 1)) & 1 == 0)
            }};
        }
    // Once a side-effecting op is emitted, ABORTABLE ops (dynamic element
    // reads) can no longer be admitted: an abort must leave no trace.
    // §5.7.1: an x or z constant consumed by an operation the two-state
    // registers cannot carry lowers to `TsInsn::Abort` while nothing has
    // been stored yet (`side_effects`), so the VM re-run is exact. Never in
    // a block with a back edge: a later trip of a loop runs after statements
    // that come later in the stream, so stream order no longer says what has
    // run (a loop's `$display` printed again on the re-run). Only where a
    // forward branch can skip it: an abort on every path would hand
    // every run to the VM after paying for the two-state try. The code after
    // an abort is unreachable up to the next branch target (`xc_dead`); it is
    // still lowered, so the walk's state at that target stays sound.
    let mut xc_dead = false;
    let mut xc_abort_now = false;
    let mut xc_aborted = false;
    let skippable: Vec<bool> = {
        let n = insns.len();
        let mut diff = vec![0i32; n + 1];
        for (p, ins) in insns.iter().enumerate() {
            let mut ts: Vec<usize> = Vec::new();
            match ins {
                Insn::BranchIfFalse(_, t)
                | Insn::BranchUnlessZero(_, t)
                | Insn::BranchIfSignalFalse(_, t, _)
                | Insn::Jump(t) => ts.push(*t as usize),
                Insn::CmpBranch(bx) => ts.push(bx.target as usize),
                Insn::CmpBranchConst(d) => ts.push(d.target as usize),
                Insn::CaseJump(_, cj) => {
                    ts.extend(cj.table.iter().map(|&t| t as usize));
                    ts.push(cj.default as usize);
                }
                Insn::CaseMaskJump(_, mj) => {
                    ts.extend(mj.table.iter().map(|&t| t as usize));
                    ts.push(mj.xz_path as usize);
                }
                _ => {}
            }
            for t in ts {
                if t > p + 1 && t <= n {
                    diff[p + 1] += 1;
                    diff[t] -= 1;
                }
            }
        }
        let mut acc = 0;
        (0..n)
            .map(|i| {
                acc += diff[i];
                acc > 0
            })
            .collect()
    };
    // Staged with a skip flag: a read of a signal this block has ALREADY
    // STORED (blocking) this evaluation is clean by construction and needs
    // no prefilter entry — but only for STRAIGHT-LINE blocks (a store inside
    // a branch may not execute), so the skip is applied after `has_ctrl` is
    // known. Wide loads BEFORE any side effect are covered by the exec-time
    // abort instead of the prefilter.
    let mut reads_whole: Vec<(u32, bool)> = Vec::new();
    let mut reads_slice: Vec<(u32, u16, u16, bool)> = Vec::new();
    let mut reads_wide: Vec<(u32, bool)> = Vec::new();
    let mut stored: Vec<u32> = Vec::new();
    // idx_map[i] = lowered index of the first lowered insn at-or-after
    // 4-state index i (dropped insns map to their successor). Branch targets
    // are rewritten through it in a fixup pass.
    let mut idx_map: Vec<u32> = Vec::with_capacity(n + 1);
    // ≤64-bit signals are checked whole (one raw_bits each) regardless of
    // which part is read; only WIDE signals get slice entries.
    // A block reading many signals (an unrolled reduction reads one per
    // trip) looks them up through an index instead of a linear scan; the
    // list only ever grows, so the index covers a prefix of it.
    let mut rw_index: HashMap<u32, usize> = HashMap::default();
    let mut note_read = |sig: usize,
                         lo: u32,
                         w: u32,
                         narrow: bool,
                         skip: bool,
                         rw_: &mut Vec<(u32, bool)>,
                         rs_: &mut Vec<(u32, u16, u16, bool)>| {
        if narrow {
            let s32 = sig as u32;
            let hit = if rw_.len() < 16 {
                rw_.iter().position(|(x, _)| *x == s32)
            } else {
                for (i, &(x, _)) in rw_.iter().enumerate().skip(rw_index.len()) {
                    rw_index.entry(x).or_insert(i);
                }
                rw_index.get(&s32).copied()
            };
            match hit {
                Some(i) => rw_[i].1 &= skip,
                None => rw_.push((s32, skip)),
            }
        } else {
            let t = (sig as u32, lo as u16, w as u16);
            if let Some(e) = rs_.iter_mut().find(|(a, b, c, _)| (*a, *b, *c) == t) {
                e.3 &= skip;
            } else {
                rs_.push((t.0, t.1, t.2, skip));
            }
        }
    };
    // Whole-value loads need the value in one u64; selects only need the
    // addressed slice, so they accept ANY signal width (the exec reads the
    // slice via raw_bits_slice).
    let sig_ok = |sig: usize| -> bool {
        sig < signal_widths.len() && signal_widths[sig] <= 64 && !signal_real[sig]
    };
    let sig_ok_slice = |sig: usize| -> bool { sig < signal_widths.len() && !signal_real[sig] };
    let sig_ok_wide = |sig: usize| -> bool {
        sig < signal_widths.len()
            && signal_widths[sig] > 64
            && signal_widths[sig] <= 512
            && !signal_real[sig]
    };
    // Static array span: (first_id, lo, hi, elem_w, elem_signed) with elements
    // proven non-real (elements of one array share their declaration; the first
    // element's metadata or the Dense operand's metadata for packed-arena arrays
    // stands for all).
    let array_info = |a: &ArrayOperand| -> Option<(usize, i64, i64, u32, bool)> {
        let (first, lo, hi, op_w, op_sg) = match a {
            ArrayOperand::Dense {
                first_id,
                lo,
                hi,
                elem_w,
                elem_signed,
                ..
            } => (*first_id, *lo, *hi, *elem_w, *elem_signed),
            ArrayOperand::Named(name) => {
                let &(first, lo, hi) = array_first_id.get(name.as_str())?;
                (first, lo, hi, 0, false)
            }
        };
        if hi < lo {
            return None;
        }
        if first < signal_widths.len() {
            if signal_real[first] {
                return None;
            }
            Some((first, lo, hi, signal_widths[first], signal_signed[first]))
        } else if first >= (1usize << 48) && op_w > 0 {
            Some((first, lo, hi, op_w, op_sg))
        } else {
            None
        }
    };
    let array_span = |a: &ArrayOperand| -> Option<(usize, i64, i64)> {
        let (first, lo, hi, ew, _) = array_info(a)?;
        if ew > 64 {
            return None;
        }
        Some((first, lo, hi))
    };
    let clean_const = |k: &Value| -> Option<u64> {
        if k.width > 64 || k.is_real || k.is_fill {
            return None;
        }
        let (v, x) = k.raw_bits();
        if x != 0 {
            return None;
        }
        let v = v & ts_mask(k.width);
        // Bare decimal literals are SIGNED (§5.7.1), so rejecting every
        // signed constant kept `x + 1`, `x >> 3` and `x == 5` — most of the
        // RTL ever written — out of the islands. A NON-NEGATIVE signed
        // constant is admissible: zero- and sign-extension agree on it, and
        // every lowered register is unsigned by construction, so no
        // operation's signedness can flip (§5.5.1). A negative one still
        // bails, since its widening differs.
        if k.is_signed && k.width > 0 && (v >> (k.width - 1)) & 1 == 1 {
            return None;
        }
        Some(v)
    };
    // Stream-order width tracking is EXACT wherever a register's read is
    // reached by exactly ONE of its definitions. Bailing on every
    // differing-width redefinition threw away the `case` shape, where each
    // arm reuses the same temp slot at its own width and every use stays
    // inside its own arm: on the C906 SoC that single rule was the first
    // blocker for 58% of the remaining interpreter-bound evaluations.
    // Instead, allow the redefinition and reject only a read that a BRANCH
    // TARGET separates from its stream-order definition -- the one place a
    // second definition could reach it. `tcount[i]` counts branch targets at
    // indices <= i, so "no target in between" is one integer compare.
    let n_ins = insns.len();
    let mut tgts: Vec<u32> = Vec::new();
    for insn in insns.iter() {
        match insn {
            Insn::BranchIfFalse(_, t)
            | Insn::BranchUnlessZero(_, t)
            | Insn::BranchIfSignalFalse(_, t, _)
            | Insn::Jump(t) => tgts.push(*t),
            Insn::CmpBranch(bx) => tgts.push(bx.target),
            Insn::CmpBranchConst(d) => tgts.push(d.target),
            Insn::CaseJump(_, cj) => {
                tgts.extend(cj.table.iter().copied());
                tgts.push(cj.default);
            }
            Insn::CaseMaskJump(_, mj) => {
                tgts.extend(mj.table.iter().copied());
                tgts.push(mj.xz_path);
            }
            _ => {}
        }
    }
    let mut is_tgt = vec![false; n_ins + 1];
    for t in tgts {
        if (t as usize) <= n_ins {
            is_tgt[t as usize] = true;
        }
    }
    let mut tcount = vec![0u32; n_ins + 1];
    let mut tc_run = 0u32;
    for i in 0..=n_ins {
        if is_tgt[i] {
            tc_run += 1;
        }
        tcount[i] = tc_run;
    }
    // A back edge can re-enter an earlier read from a LATER definition, which
    // the forward-only reasoning above does not model.
    let back_branch = BytecodeCompiler::has_backward_branch(insns);
    // A wide (65..=512-bit) x or z constant, and an unsized `'x` / `'z`
    // (§5.7.1), have no folded form: they are never materialized, a `Resize`
    // only gives one its width (§11.6.1), and any other read aborts as above.
    // Per register: 0 = not one, 1 = one on every path here, 2 = one on some
    // paths only (a read rejects the block). Values reaching a branch target
    // are carried to it.
    let nregs = cb.num_regs as usize;
    let mut xcw = vec![0u8; nregs];
    let mut xcw_at_target: HashMap<usize, Vec<usize>> = HashMap::default();
    let mut xcw_any = false;
    // See `ts_raw_hazard`: a block that reads a signal it later overwrites
    // cannot be re-run by the interpreter after a partial two-state run, and
    // every bail is such a re-run.
    // A hazardous ≤64-bit signal is saved at the top of the stream and
    // restored by the executor on a bail, so the re-run starts from the
    // values the block saw (`failures++` in a check's failing branch, with
    // an x read later in the block, counted twice before this).
    let TsHazards {
        sigs: hazards,
        journal,
    } = match ts_raw_hazard(insns, array_first_id, signal_widths) {
        Ok(h) => h,
        Err(()) => {
            if std::env::var_os("XEZIM_TS_DBG").is_some() {
                TS_BAIL_AT.with(|c| c.set((usize::MAX, "RawHazard")));
            }
            return None;
        }
    };
    for &sig in &hazards {
        let sg = sig as usize;
        // A real is one inline 64-bit word; its save and restore keep the
        // value's real tag (`set_inline_bits` writes the planes only).
        if sg >= signal_widths.len()
            || signal_widths[sg] > 512
            || signal_widths[sg] == 0
            || (signal_real[sg] && signal_widths[sg] != 64)
        {
            if std::env::var_os("XEZIM_TS_DBG").is_some() {
                TS_BAIL_AT.with(|c| c.set((usize::MAX, "RawHazard")));
                TS_GATE_WHY.with(|c| c.set("raw hazard on a >512b signal"));
            }
            return None;
        }
        // A wide read-modify-write (`bus = {bus[..], ..}` on a >64-bit bus)
        // saves the whole value: cheaper than the interpreter these blocks
        // ran on, and it was 32% of a C910 SoC's interpreted evaluations.
        out.push(if signal_widths[sg] > 64 {
            TsInsn::SaveSigW { sig }
        } else {
            TsInsn::SaveSig { sig }
        });
    }
    let mut wconf: Vec<bool> = vec![false; cb.num_regs as usize];
    let mut wconf_list: Vec<RegId> = Vec::new();
    let mut def_tc: Vec<u32> = vec![0; cb.num_regs as usize];
    // Mirror of the loop index, readable from `def!` (a `for` pattern binding
    // is not, due to macro hygiene).
    let mut cur_i: usize;
    // Registers holding a folded 4-state constant: (value plane, xz plane).
    // These registers are NEVER materialized in the u64 file, so any reader
    // outside the fold set would see an unwritten slot -- the guard at the
    // top of the loop rejects the block instead.
    let mut xc: Vec<Option<(u64, u64)>> = vec![None; cb.num_regs as usize];
    let mut xc_sg: Vec<bool> = vec![false; cb.num_regs as usize];
    let mut xc_live: Vec<RegId> = Vec::new();
    // A `{N{bit}}` replicate wider than the register banks is not
    // materialised: the register only remembers the bit, `rw` stays None so
    // every ordinary consumer bails, and the store arms turn it into a fill.
    let mut wfill: Vec<Option<u8>> = vec![None; cb.num_regs as usize];
    // `{N{1'bx}}` wider than the banks, the x/z twin of `wfill`: the register
    // remembers (value bit, x bit); only a blocking store may consume it.
    let mut xfill: Vec<Option<(u8, u8)>> = vec![None; cb.num_regs as usize];
    // §10.4.1, §12.4, §12.5: a register holding a folded constant (`xc`,
    // `xfill`, `wfill`) is never written, so where paths meet (an `if`
    // without `else`, a `case` without `default`, a jump table's default)
    // one path can bring the fold and another a written value. The read
    // after the join then saw the previous evaluation's value, not x. Each
    // forward branch records the unwritten registers it carries to its
    // targets (`um_at_target`, `None` for one already in doubt); a register
    // whose state at a join differs by path is marked in `um_join` until
    // its next definition, and a block that reads one stays on the
    // four-state VM.
    type Um = (Option<(u64, u64)>, Option<(u8, u8)>, Option<u8>);
    let mut um_join: Vec<bool> = vec![false; cb.num_regs as usize];
    // How many registers `um_join` marks: an instruction that may read any
    // register (an AST fallback) reads a marked one when there is one.
    let mut um_join_count: usize = 0;
    // One past the last instruction that reads each register, and one past
    // the last that may read any. A register no later instruction reads
    // decides nothing more: `um_regs` drops it, and a branch stops carrying
    // it, so a long `case` does not carry every earlier arm's constants.
    let mut um_read_end: Vec<usize> = vec![0; cb.num_regs as usize];
    let mut um_any_end: usize = 0;
    for (j, ins) in insns.iter().enumerate() {
        if !BytecodeCompiler::insn_read_regs(ins, &mut |r| {
            if let Some(e) = um_read_end.get_mut(r as usize) {
                *e = j + 1;
            }
        }) {
            um_any_end = j + 1;
        }
    }
    let mut um_seen: Vec<bool> = vec![false; cb.num_regs as usize];
    let mut um_regs: Vec<RegId> = Vec::new();
    let mut um_at_target: HashMap<usize, Vec<(RegId, Option<Um>)>> = HashMap::default();
    // A back edge brings a fold made later in the loop to its head: every
    // register a constant, a replicate or a copy of one may fold into. A
    // chain of copies can run against program order (`t = z; z = y;` after
    // `y`'s fold), one pass per link, so the marking runs to a fixed point.
    let um_cand: Vec<RegId> = if back_branch {
        let mut c = vec![false; cb.num_regs as usize];
        let mut changed = true;
        while changed {
            changed = false;
            for ins in insns.iter() {
                let d = match ins {
                    Insn::LoadConst(d, k) if k.has_xz() || k.is_fill => *d,
                    Insn::Replicate(d, ..) => *d,
                    Insn::Move(d, s) if c.get(*s as usize).copied().unwrap_or(false) => *d,
                    _ => continue,
                };
                if let Some(slot) = c.get_mut(d as usize)
                    && !*slot
                {
                    *slot = true;
                    changed = true;
                }
            }
        }
        (0..c.len()).filter(|&r| c[r]).map(|r| r as RegId).collect()
    } else {
        Vec::new()
    };
    // Which candidates may hold a fold at each loop head, by a forward
    // data flow over the block (a copy carries its source's fold, any other
    // definition ends it, paths join by union): a candidate the walk sees
    // redefined later in the loop, but only ever with a plain value, does
    // not reach the head folded.
    let um_head_taint: HashMap<usize, Vec<bool>> = if back_branch && !um_cand.is_empty() {
        let n = insns.len();
        let mut cix: Vec<Option<usize>> = vec![None; cb.num_regs as usize];
        for (j, &r) in um_cand.iter().enumerate() {
            cix[r as usize] = Some(j);
        }
        let nc = um_cand.len();
        let mut inn: Vec<Option<Vec<bool>>> = vec![None; n + 1];
        inn[0] = Some(vec![false; nc]);
        let mut work: Vec<usize> = vec![0];
        let mut guard = 0usize;
        let mut ok = true;
        while let Some(i) = work.pop() {
            guard += 1;
            if guard > 64 * (n + 1) {
                ok = false;
                break;
            }
            if i >= n {
                continue;
            }
            let mut st = inn[i].clone().unwrap_or_else(|| vec![false; nc]);
            let ins = &insns[i];
            let src_t = |st: &Vec<bool>, r: RegId| cix[r as usize].is_some_and(|j| st[j]);
            let t = match ins {
                Insn::LoadConst(_, k) => k.has_xz() || k.is_fill,
                Insn::Replicate(..) => true,
                Insn::Move(_, src) => src_t(&st, *src),
                _ => false,
            };
            ts_for_each_reg_def(ins, |d| {
                if let Some(j) = cix[d as usize] {
                    st[j] = t;
                }
            });
            let succ: Vec<usize> = match ins {
                Insn::Jump(t) => vec![*t as usize],
                Insn::BranchIfFalse(_, t)
                | Insn::BranchUnlessZero(_, t)
                | Insn::BranchIfSignalFalse(_, t, _) => vec![i + 1, *t as usize],
                Insn::CmpBranch(b) => vec![i + 1, b.target as usize],
                Insn::CmpBranchConst(b) => vec![i + 1, b.target as usize],
                Insn::CaseJump(_, cj) => cj
                    .table
                    .iter()
                    .chain(std::iter::once(&cj.default))
                    .map(|&t| t as usize)
                    .collect(),
                Insn::CaseMaskJump(_, mj) => mj
                    .table
                    .iter()
                    .chain(std::iter::once(&mj.xz_path))
                    .map(|&t| t as usize)
                    .collect(),
                _ => vec![i + 1],
            };
            for t in succ {
                if t > n {
                    continue;
                }
                match &mut inn[t] {
                    Some(e) => {
                        let mut ch = false;
                        for (a, b) in e.iter_mut().zip(&st) {
                            if *b && !*a {
                                *a = true;
                                ch = true;
                            }
                        }
                        if ch {
                            work.push(t);
                        }
                    }
                    None => {
                        inn[t] = Some(st.clone());
                        work.push(t);
                    }
                }
            }
        }
        let mut m: HashMap<usize, Vec<bool>> = HashMap::default();
        if ok {
            for i in 0..n {
                if is_tgt[i] {
                    let mut v = vec![false; cb.num_regs as usize];
                    if let Some(e) = &inn[i] {
                        for (j, &r) in um_cand.iter().enumerate() {
                            v[r as usize] = e[j];
                        }
                    }
                    m.insert(i, v);
                }
            }
        }
        m
    } else {
        HashMap::default()
    };
    macro_rules! um_poison {
        ($r:expr) => {{
            let r = $r as usize;
            xc[r] = None;
            xfill[r] = None;
            wfill[r] = None;
            if !um_join[r] {
                um_join[r] = true;
                um_join_count += 1;
            }
        }};
    }
    macro_rules! def {
        ($rw:ident, $r:expr, $w:expr) => {{
            let r = $r as usize;
            let w = $w;
            if w > max_wide {
                max_wide = w;
            }
            sg[r] = false;
            wfill[r] = None;
            xfill[r] = None;
            if rkind[r] == 2 && !wconf[r] {
                wconf[r] = true;
                wconf_list.push(r as RegId);
            }
            rkind[r] = 1;
            rr[r] = false;
            match $rw[r] {
                Some(prev) if prev != w => {
                    if !wconf[r] {
                        wconf[r] = true;
                        wconf_list.push(r as RegId);
                    }
                    $rw[r] = Some(w);
                }
                _ => $rw[r] = Some(w),
            }
            def_tc[r] = tcount[cur_i];
            rc[r] = None;
            rneg[r] = None;
            xc[r] = None;
            if um_join[r] {
                um_join[r] = false;
                um_join_count -= 1;
            }
        }};
    }
    // Tracking costs one thread-local store per instruction, so it is armed
    // only when the dump is requested.
    static TRACK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let track = *TRACK.get_or_init(|| std::env::var("XEZIM_TS_DBG").is_ok());
    // Runtime opcode bisection: XEZIM_TS_DENY=CaseJump,RedOr,... makes any
    // block containing a listed 4-state opcode bail back to the interpreter,
    // so a suspected two-state miscompile can be isolated without rebuilding.
    static DENY: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let deny = DENY.get_or_init(|| {
        std::env::var("XEZIM_TS_DENY")
            .map(|v| {
                v.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    });
    // Names the exact condition that rejected an instruction, for arms with
    // more than one gate. Costs nothing unless the dump is armed.
    // A register wider than 64 bits lives in the WIDE plane file, so any
    // TsInsn that reads `regs[r]` must prove the register is narrow first —
    // otherwise it reads whatever the previous evaluation left in the slot.
    macro_rules! narrow_reg {
        ($rw:ident, $r:expr, $why:expr) => {{
            let w = $rw[$r as usize]?;
            if w > 64 {
                gate!($why);
            }
            w
        }};
    }
    macro_rules! gate {
        ($why:expr) => {{
            if track {
                TS_GATE_WHY.with(|c| c.set($why));
            }
            return None;
        }};
    }
    let bt_map = BytecodeCompiler::branch_target_map(insns);
    // Index of each register's LAST definition (dest or in-place), for the
    // back-edge reset below; `usize::MAX` marks the fused pair form, which
    // the lowering handles but this table does not model.
    let mut last_def: Vec<usize> = vec![0; cb.num_regs as usize];
    for (j, ins) in insns.iter().enumerate() {
        ts_for_each_reg_def(ins, |r| {
            if let Some(slot) = last_def.get_mut(r as usize) {
                *slot = j;
            }
        });
    }
    let earliest_branch = ts_earliest_forward_branch(insns);
    // Index of each register's latest definition in the forward walk, for the
    // forward-join reset below.
    let mut walk_def: Vec<usize> = vec![0; cb.num_regs as usize];
    for (ins_i, insn) in insns.iter().enumerate() {
        if track {
            TS_BAIL_AT.with(|c| c.set((ins_i, insn_opcode_name(insn))));
            TS_GATE_WHY.with(|c| c.set("-"));
        }
        if !deny.is_empty() && deny.iter().any(|d| d == insn_opcode_name(insn)) {
            gate!("bare bail at bytecode.rs:15020");
        }
        cur_i = ins_i;
        if is_tgt[ins_i] {
            xc_dead = false;
        }
        // A back edge re-enters a branch target from a LATER definition, so
        // nothing known about a register's VALUE survives the merge: a loop
        // counter seeded by `LoadConst(i, 0)` is not 0 on the second trip,
        // and an element read indexed by it must not become a constant
        // element read. Widths are guarded by the phi rule below.
        // Only a register DEFINED at or after the target can arrive here
        // with a value the forward walk did not see; a constant set before
        // the loop and never touched inside it stays known (clearing every
        // register cost a c906 SoC 0.8% in lost constant-index folds).
        if back_branch && is_tgt[ins_i] {
            for r in 0..rc.len() {
                if last_def[r] >= ins_i {
                    rc[r] = None;
                    rneg[r] = None;
                    wfill[r] = None;
                }
            }
        }
        // A forward branch can skip a definition between it and its target,
        // so a value the walk learned there is only one of the values that
        // reach the target. The out-of-range arm of a 2-D element index
        // (`flat = count`, see `compile_2d_flat_index`) read as a constant
        // index here, and the store it guards was dropped as out of range.
        if ins_i > 0 {
            ts_for_each_reg_def(&insns[ins_i - 1], |r| {
                if let Some(slot) = walk_def.get_mut(r as usize) {
                    *slot = ins_i - 1;
                }
            });
            ts_for_each_reg_def(&insns[ins_i - 1], |r| {
                let r = r as usize;
                if r < um_seen.len()
                    && !um_seen[r]
                    && (xc[r].is_some() || xfill[r].is_some() || wfill[r].is_some())
                {
                    um_seen[r] = true;
                    um_regs.push(r as RegId);
                }
            });
        }
        if let Some(carried) = um_at_target.remove(&ins_i) {
            for (r, at_branch) in carried {
                let ru = r as usize;
                if at_branch != Some((xc[ru], xfill[ru], wfill[ru])) {
                    um_poison!(r);
                }
            }
        }
        if let Some(branch) = earliest_branch[ins_i] {
            for k in 0..um_regs.len() {
                let r = um_regs[k] as usize;
                if (xc[r].is_some() || xfill[r].is_some() || wfill[r].is_some())
                    && walk_def[r] > branch
                {
                    um_poison!(r);
                }
            }
        }
        if back_branch && is_tgt[ins_i] {
            for &r in &um_cand {
                let reaches = match um_head_taint.get(&ins_i) {
                    Some(t) => t[r as usize],
                    None => last_def[r as usize] >= ins_i,
                };
                if reaches {
                    um_poison!(r);
                }
            }
        }
        if let Some(branch) = earliest_branch[ins_i] {
            for r in 0..rc.len() {
                if walk_def[r] > branch {
                    rc[r] = None;
                    rneg[r] = None;
                    wfill[r] = None;
                    if xcw_any && xcw[r] == 1 {
                        xcw[r] = 2;
                    }
                }
            }
        }
        if xcw_any && let Some(carried) = xcw_at_target.remove(&ins_i) {
            for r in carried {
                if xcw[r] == 0 || walk_def[r] > earliest_branch[ins_i].unwrap_or(0) {
                    xcw[r] = 2;
                }
            }
        }
        if xcw_any && insn.is_branch() {
            let live: Vec<usize> = (0..nregs).filter(|&r| xcw[r] != 0).collect();
            if !live.is_empty() {
                let mut targets: Vec<u32> = Vec::new();
                match insn {
                    Insn::BranchIfFalse(_, t)
                    | Insn::BranchUnlessZero(_, t)
                    | Insn::BranchIfSignalFalse(_, t, _)
                    | Insn::Jump(t) => targets.push(*t),
                    Insn::CmpBranch(bx) => targets.push(bx.target),
                    Insn::CmpBranchConst(d) => targets.push(d.target),
                    Insn::CaseJump(_, cj) => {
                        targets.extend(cj.table.iter().copied());
                        targets.push(cj.default);
                    }
                    Insn::CaseMaskJump(_, mj) => {
                        targets.extend(mj.table.iter().copied());
                        targets.push(mj.xz_path);
                    }
                    _ => gate!("wide x-const branch"),
                }
                targets.sort_unstable();
                targets.dedup();
                for t in targets {
                    if t as usize > ins_i {
                        xcw_at_target
                            .entry(t as usize)
                            .or_default()
                            .extend(live.iter().copied());
                    }
                }
            }
        }
        if !wconf_list.is_empty() {
            // With a back edge, the check after the walk also covers reads
            // a later definition reaches around the loop.
            let tc = tcount[cur_i];
            if wconf_list
                .iter()
                .any(|&r| tc != def_tc[r as usize] && BytecodeCompiler::insn_reads_reg(insn, r))
            {
                gate!("reg width phi");
            }
        }
        if !xc_live.is_empty()
            && !matches!(insn, Insn::SetSigned(..) | Insn::ClearSigned(..))
            && xc_live.iter().any(|&r| {
                xc[r as usize].is_some()
                    && xc_sg[r as usize]
                    && BytecodeCompiler::insn_reads_reg(insn, r)
            })
        {
            gate!("x-const signed consumed");
        }
        if !xc_live.is_empty()
            && !matches!(
                insn,
                Insn::SetSigned(..)
                    | Insn::ClearSigned(..)
                    | Insn::Replicate(..)
                    | Insn::Move(..)
                    | Insn::BlockingAssign(..)
                    | Insn::BlockingAssignDelayed(..)
                    | Insn::BlockingAssignDelayedReg(..)
                    | Insn::BlockingAssignDelayedSliceReg(..)
                    | Insn::BlockingAssignRange(..)
                    | Insn::NbaAssign(..)
                    | Insn::NbaAssignRange(..)
                    | Insn::CasezEq(..)
                    | Insn::CasexEq(..)
            )
            && xc_live
                .iter()
                .any(|&r| xc[r as usize].is_some() && BytecodeCompiler::insn_reads_reg(insn, r))
        {
            if xc_dead || (!back_branch && !side_effects && skippable[ins_i]) {
                if !xc_dead {
                    xc_abort_now = true;
                    xc_dead = true;
                }
                let _ = BytecodeCompiler::insn_read_regs(insn, &mut |r| {
                    if let Some(s) = xc.get_mut(r as usize) {
                        *s = None;
                    }
                });
            } else {
                gate!("x-const consumed");
            }
        }
        // A wider-than-64-bit fill of x (`{N{1'bx}}`) is read only by the
        // stores that write its x plane; any other reader aborts likewise.
        if !matches!(
            insn,
            Insn::Move(..)
                | Insn::DropXz(..)
                | Insn::BlockingAssign(..)
                | Insn::BlockingAssignRange(..)
                | Insn::NbaAssign(..)
        ) && (xc_dead || (!back_branch && !side_effects && skippable[ins_i]))
        {
            let mut hit = false;
            let _ = BytecodeCompiler::insn_read_regs(insn, &mut |r| {
                hit |= xfill.get(r as usize).is_some_and(|f| f.is_some());
            });
            if hit {
                if !xc_dead {
                    xc_abort_now = true;
                    xc_dead = true;
                }
                let _ = BytecodeCompiler::insn_read_regs(insn, &mut |r| {
                    if let Some(f) = xfill.get_mut(r as usize) {
                        *f = None;
                    }
                });
            }
        }
        let xcw_resize =
            xcw_any && matches!(insn, Insn::Resize(r, _) if xcw.get(*r as usize) == Some(&1));
        if xcw_any && !xcw_resize {
            let (mut hit, mut maybe) = (false, false);
            let all = BytecodeCompiler::insn_read_regs(insn, &mut |r| {
                let state = xcw.get(r as usize).copied().unwrap_or(0);
                hit |= state == 1;
                maybe |= state == 2;
            });
            if maybe && !xc_dead {
                gate!("wide x-const join");
            }
            if hit {
                if xc_dead || (!back_branch && !side_effects && skippable[ins_i]) {
                    if !xc_dead {
                        xc_abort_now = true;
                        xc_dead = true;
                    }
                } else {
                    gate!("wide x-const consumed");
                }
            } else if !all {
                gate!("wide x-const consumed");
            }
        }
        if um_join_count > 0 {
            let mut hit = false;
            let any = !BytecodeCompiler::insn_read_regs(insn, &mut |r| {
                hit |= um_join.get(r as usize).copied().unwrap_or(false);
            });
            if hit || any {
                gate!("x-const join");
            }
        }
        if insn.is_branch() && !um_regs.is_empty() {
            let from = ins_i + 1;
            um_regs.retain(|&r| um_read_end[r as usize] > from || um_any_end > from);
        }
        if insn.is_branch() && !um_regs.is_empty() {
            let carried: Vec<(RegId, Option<Um>)> = um_regs
                .iter()
                .filter_map(|&r| {
                    let ru = r as usize;
                    if um_join[ru] {
                        return Some((r, None));
                    }
                    let u = (xc[ru], xfill[ru], wfill[ru]);
                    (u != (None, None, None)).then_some((r, Some(u)))
                })
                .collect();
            if !carried.is_empty() {
                let mut targets: Vec<u32> = Vec::new();
                match insn {
                    Insn::BranchIfFalse(_, t)
                    | Insn::BranchUnlessZero(_, t)
                    | Insn::BranchIfSignalFalse(_, t, _)
                    | Insn::Jump(t) => targets.push(*t),
                    Insn::CmpBranch(bx) => targets.push(bx.target),
                    Insn::CmpBranchConst(d) => targets.push(d.target),
                    Insn::CaseJump(_, cj) => {
                        targets.extend(cj.table.iter().copied());
                        targets.push(cj.default);
                    }
                    Insn::CaseMaskJump(_, mj) => {
                        targets.extend(mj.table.iter().copied());
                        targets.push(mj.xz_path);
                    }
                    _ => {}
                }
                targets.sort_unstable();
                targets.dedup();
                for t in targets {
                    if t as usize > ins_i {
                        um_at_target
                            .entry(t as usize)
                            .or_default()
                            .extend(carried.iter().copied());
                    }
                }
            }
        }
        idx_map.push(out.len() as u32);
        if std::mem::take(&mut xc_abort_now) {
            out.push(TsInsn::Abort);
            xc_aborted = true;
        }
        if skip_next {
            // The `WaitDelayReg` consumed by the constant fold below.
            skip_next = false;
            continue;
        }
        if xcw_any {
            ts_for_each_reg_def(insn, |r| {
                if let Some(s) = xcw.get_mut(r as usize) {
                    *s = 0;
                }
            });
        }
        // A store into a journaled array (see `TsHazards::journal`) saves
        // the element it overwrites first: a `SaveSig` ahead of a store on
        // the element signal, or the `journal` flag of a run-time-index
        // store (set by the arms below from `journal_now`).
        let mut journal_now = false;
        if !journal.is_empty() {
            let in_journal = |e: usize| journal.iter().any(|&(f, len)| e >= f && e < f + len);
            let arr_first = |a: &ArrayOperand| -> Option<usize> {
                match a {
                    ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                    ArrayOperand::Named(name) => array_first_id.get(name.as_str()).map(|t| t.0),
                }
            };
            match insn {
                Insn::BlockingAssign(sig, ..)
                | Insn::BlockingAssignString(sig, _)
                | Insn::BlockingAssignBitDyn(sig, _, _)
                    if in_journal(*sig as usize) =>
                {
                    out.push(TsInsn::SaveSig { sig: *sig });
                }
                Insn::BlockingAssignRange(d) if in_journal(d.signal_id as usize) => {
                    out.push(TsInsn::SaveSig { sig: d.signal_id });
                }
                Insn::BlockingAssignDelayedReg(d) if in_journal(d.signal_id as usize) => {
                    gate!("journaled array delayed store");
                }
                Insn::BlockingAssignDelayed(d) if in_journal(d.signal_id as usize) => {
                    gate!("journaled array delayed store");
                }
                Insn::BlockingAssignDelayedSliceReg(d) if in_journal(d.signal_id as usize) => {
                    gate!("journaled array delayed store");
                }
                Insn::BlockingAssignArray(d) => match arr_first(&d.array) {
                    Some(f) if journal.iter().any(|&(jf, _)| jf == f) => journal_now = true,
                    Some(_) => {}
                    None => gate!("journaled array store shape"),
                },
                Insn::BlockingAssignArrayRange(d) => match arr_first(&d.array) {
                    Some(f) if !journal.iter().any(|&(jf, _)| jf == f) => {}
                    _ => gate!("journaled array store shape"),
                },
                // A statement the interpreter runs (a fallback, a task
                // called for its effects, an assertion's action) may store
                // into the array without saving the element.
                Insn::StmtFallback(..)
                | Insn::EvalExprFallback(..)
                | Insn::AssertImm(..)
                | Insn::InitLocalColl(..) => gate!("journaled array and a fallback"),
                _ => {}
            }
        }
        // §6.12 reals. The four-state VM types each value at run time
        // (`Value::is_real`); the lowering knows statically which registers
        // hold a real (`rr`), so every instruction that reads one, defines
        // one, or stores into a real variable is lowered here, as the f64
        // expression its `Value` method evaluates. Every other arm below
        // therefore only ever sees integral registers; an instruction with a
        // real operand that is not handled here keeps the block on the VM.
        let reads_real = {
            let mut hit = false;
            BytecodeCompiler::insn_read_regs(insn, &mut |r| {
                hit |= rr.get(r as usize).copied().unwrap_or(false);
            });
            hit
        };
        let sig_real = |s: u32| signal_real.get(s as usize).copied().unwrap_or(false);
        let real_insn = reads_real
            || match insn {
                Insn::LoadSignal(_, s) | Insn::LoadSignalSigned(_, s) => sig_real(*s),
                // `LoadConst(real ticks); WaitDelayReg` is the folded wait
                // the `LoadConst` arm below lowers.
                Insn::LoadConst(d, k) => {
                    k.is_real
                        && !matches!(insns.get(ins_i + 1), Some(Insn::WaitDelayReg(r)) if r == d)
                }
                Insn::BinOpConst(b) => b.val.is_real,
                Insn::CmpBranchConst(c) => c.val.is_real,
                Insn::TimeRead(..) | Insn::RealMath(..) => true,
                Insn::BlockingAssign(s, ..) | Insn::NbaAssign(s, ..) => sig_real(*s),
                Insn::LoadArrayElem(b) => match &*b.array {
                    ArrayOperand::Dense { first_id, .. } => {
                        u32::try_from(*first_id).is_ok_and(sig_real)
                    }
                    ArrayOperand::Named(name) => array_first_id
                        .get(name.as_str())
                        .is_some_and(|&(f, _, _)| u32::try_from(f).is_ok_and(sig_real)),
                },
                _ => false,
            };
        if real_insn {
            any_real = true;
            // A register defined as a real: like `def!`, plus the realness.
            macro_rules! defr {
                ($r:expr) => {{
                    let r = $r as usize;
                    let prev = rkind[r];
                    rkind[r] = 0;
                    def!(rw, r, 64);
                    if prev == 1 && !wconf[r] {
                        wconf[r] = true;
                        wconf_list.push(r as RegId);
                    }
                    rkind[r] = 2;
                    rr[r] = true;
                }};
            }
            // The register holding operand `r` as a real: `r` itself, or the
            // integral value converted into `scratch` (`Value::to_f64`).
            macro_rules! fsrc {
                ($r:expr, $scratch:expr) => {{
                    let r = $r as usize;
                    if rr[r] {
                        r as u16
                    } else {
                        let w = narrow_reg!(rw, r, "wide operand (real op)");
                        if w == 0 || xc[r].is_some() {
                            gate!("real op on a folded/empty integral");
                        }
                        scratch_used = true;
                        out.push(TsInsn::IToF {
                            d: $scratch,
                            s: r as u16,
                            sh: (64 - w) as u8,
                            signed: sg[r],
                        });
                        $scratch
                    }
                }};
            }
            // The register holding operand `r`'s truth value (§12.4).
            macro_rules! cond {
                ($r:expr, $scratch:expr) => {{
                    let r = $r as usize;
                    if rr[r] {
                        scratch_used = true;
                        out.push(TsInsn::FNz {
                            d: $scratch,
                            s: r as u16,
                        });
                        $scratch
                    } else {
                        narrow_reg!(rw, r, "wide condition (real op)");
                        if xc[r].is_some() {
                            gate!("real op on a folded integral");
                        }
                        r as u16
                    }
                }};
            }
            let cmp_kind = |k: &CmpKind| -> Option<u8> {
                Some(match k {
                    CmpKind::Lt => 0,
                    CmpKind::Leq => 1,
                    CmpKind::Gt => 2,
                    CmpKind::Geq => 3,
                    CmpKind::Eq => 4,
                    CmpKind::Neq => 5,
                    CmpKind::CaseEq => return None,
                })
            };
            match insn {
                Insn::LoadSignal(d, sig) | Insn::LoadSignalSigned(d, sig) if sig_real(*sig) => {
                    let s = *sig as usize;
                    if signal_widths[s] != 64 {
                        gate!("real signal width");
                    }
                    note_read(
                        s,
                        0,
                        64,
                        true,
                        stored.contains(sig),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                    defr!(*d);
                    out.push(TsInsn::LoadSig { d: *d as u16, sig: *sig });
                }
                Insn::LoadConst(d, k) => {
                    defr!(*d);
                    out.push(TsInsn::Const {
                        d: *d as u16,
                        v: k.to_f64().to_bits(),
                    });
                }
                Insn::Move(d, s) => {
                    defr!(*d);
                    out.push(TsInsn::Range {
                        d: *d as u16,
                        s: *s as u16,
                        lo: 0,
                        mask: u64::MAX,
                    });
                }
                Insn::Select(b) => {
                    if b.kind != SelectKind::Bits {
                        gate!("nonintegral real select");
                    }
                    let (d, a, e) = (b.dest, b.r#then, b.r#else);
                    // §11.4.11: the VM yields the chosen operand as it is, so
                    // both must be real for the result to be one statically.
                    let (ra, re) = (rr[a as usize], rr[e as usize]);
                    if !ra && !re {
                        // Integral arms under a real condition.
                        let (wa, we) = (
                            narrow_reg!(rw, a, "wide select arm"),
                            narrow_reg!(rw, e, "wide select arm"),
                        );
                        if wa != we || xc[a as usize].is_some() || xc[e as usize].is_some() {
                            gate!("select arms differ (real condition)");
                        }
                        let both_sg = sg[a as usize] && sg[e as usize];
                        let c = cond!(b.cond, s0);
                        def!(rw, d, wa);
                        sg[d as usize] = both_sg;
                        out.push(TsInsn::Sel {
                            d: d as u16,
                            c,
                            a: a as u16,
                            b: e as u16,
                            m: ts_mask(wa),
                        });
                        continue;
                    }
                    if !(ra && re) {
                        gate!("real select with an integral arm");
                    }
                    let c = cond!(b.cond, s0);
                    defr!(d);
                    out.push(TsInsn::Sel {
                        d: d as u16,
                        c,
                        a: a as u16,
                        b: e as u16,
                        m: u64::MAX,
                    });
                }
                // `resize_for_assign(w)` of a real (an inlined function's
                // result, an argument bound to its formal): 64 keeps the
                // real, a narrower width converts it (§6.12.2).
                Insn::MoveResize(d, src, w) if rr[*src as usize] => {
                    if *w == 64 {
                        defr!(*d);
                        out.push(TsInsn::Range {
                            d: *d as u16,
                            s: *src as u16,
                            lo: 0,
                            mask: u64::MAX,
                        });
                    } else if *w >= 1 && *w < 64 {
                        let s16 = *src as u16;
                        def!(rw, *d, *w);
                        out.push(TsInsn::FToI {
                            d: *d as u16,
                            s: s16,
                            mask: ts_mask(*w),
                        });
                    } else {
                        gate!("real resize width");
                    }
                }
                // A real stays real at 64 bits (`Value::resize`); any other
                // width converts it (`from_real_wrapped`).
                Insn::Resize(r, w) => {
                    if *w == 64 {
                        continue;
                    }
                    if *w == 0 || *w > 64 {
                        gate!("real resize width");
                    }
                    let r = *r as usize;
                    out.push(TsInsn::FToI {
                        d: r as u16,
                        s: r as u16,
                        mask: ts_mask(*w),
                    });
                    rkind[r] = 1;
                    rr[r] = false;
                    if !wconf[r] {
                        wconf[r] = true;
                        wconf_list.push(r as RegId);
                    }
                    rw[r] = Some(*w);
                    sg[r] = false;
                    rc[r] = None;
                    def_tc[r] = tcount[cur_i];
                }
                Insn::RealToInt(r) => {
                    let r = *r as usize;
                    out.push(TsInsn::FToI {
                        d: r as u16,
                        s: r as u16,
                        mask: u64::MAX,
                    });
                    rkind[r] = 1;
                    rr[r] = false;
                    if !wconf[r] {
                        wconf[r] = true;
                        wconf_list.push(r as RegId);
                    }
                    rw[r] = Some(64);
                    sg[r] = false;
                    rc[r] = None;
                    def_tc[r] = tcount[cur_i];
                }
                // Signedness and x/z planes mean nothing to a real.
                Insn::SetSigned(_) | Insn::ClearSigned(_) | Insn::DropXz(_) => {}
                Insn::Add(d, a, b) | Insn::Sub(d, a, b) | Insn::Mul(d, a, b) | Insn::Div(d, a, b) => {
                    let fa = fsrc!(*a, s0);
                    let fb = fsrc!(*b, s1);
                    defr!(*d);
                    let d = *d as u16;
                    out.push(match insn {
                        Insn::Add(..) => TsInsn::FAdd { d, a: fa, b: fb },
                        Insn::Sub(..) => TsInsn::FSub { d, a: fa, b: fb },
                        Insn::Mul(..) => TsInsn::FMul { d, a: fa, b: fb },
                        _ => TsInsn::FDiv { d, a: fa, b: fb },
                    });
                }
                Insn::BinOpConst(..) | Insn::CmpBranchConst(..) => {
                    let (d, s, k, kind, branch_t) = match insn {
                        Insn::BinOpConst(b) => (b.dest, b.src, &b.val, b.kind, None),
                        Insn::CmpBranchConst(c) => (c.tmp, c.src, &c.val, c.kind, Some(c.target)),
                        _ => unreachable!(),
                    };
                    // The VM reads the constant with `Value::to_f64`; a fill
                    // (`'1`) would first take the other operand's width.
                    if k.is_fill {
                        gate!("real op on a fill constant");
                    }
                    let kf = k.to_f64().to_bits();
                    let fs = fsrc!(s, s0);
                    match kind {
                        BinOpConstKind::Add | BinOpConstKind::Sub | BinOpConstKind::Mul
                            if branch_t.is_none() =>
                        {
                            defr!(d);
                            let d = d as u16;
                            out.push(match kind {
                                BinOpConstKind::Add => TsInsn::FAddC { d, s: fs, k: kf },
                                BinOpConstKind::Sub => TsInsn::FSubC { d, s: fs, k: kf },
                                _ => TsInsn::FMulC { d, s: fs, k: kf },
                            });
                        }
                        BinOpConstKind::Eq => {
                            scratch_used = true;
                            out.push(TsInsn::Const { d: s1, v: kf });
                            def!(rw, d, 1);
                            out.push(TsInsn::FCmp {
                                d: d as u16,
                                a: fs,
                                b: s1,
                                kind: 4,
                            });
                            if let Some(t) = branch_t {
                                out.push(TsInsn::BrFalse { s: d as u16, t });
                            }
                        }
                        _ => gate!("real constant op kind"),
                    }
                }
                Insn::Eq(d, a, b)
                | Insn::Neq(d, a, b)
                | Insn::Lt(d, a, b)
                | Insn::Leq(d, a, b)
                | Insn::Gt(d, a, b)
                | Insn::Geq(d, a, b) => {
                    let kind = match insn {
                        Insn::Lt(..) => 0,
                        Insn::Leq(..) => 1,
                        Insn::Gt(..) => 2,
                        Insn::Geq(..) => 3,
                        Insn::Eq(..) => 4,
                        _ => 5,
                    };
                    let fa = fsrc!(*a, s0);
                    let fb = fsrc!(*b, s1);
                    def!(rw, *d, 1);
                    out.push(TsInsn::FCmp {
                        d: *d as u16,
                        a: fa,
                        b: fb,
                        kind,
                    });
                }
                Insn::CmpBranch(b) => {
                    let Some(kind) = cmp_kind(&b.kind) else {
                        gate!("real case equality");
                    };
                    let fa = fsrc!(b.l, s0);
                    let fb = fsrc!(b.r, s1);
                    def!(rw, b.r#tmp, 1);
                    out.push(TsInsn::FCmp {
                        d: b.r#tmp as u16,
                        a: fa,
                        b: fb,
                        kind,
                    });
                    out.push(TsInsn::BrFalse {
                        s: b.r#tmp as u16,
                        t: b.target,
                    });
                }
                Insn::Negate(d, s) => {
                    defr!(*d);
                    out.push(TsInsn::FNeg {
                        d: *d as u16,
                        s: *s as u16,
                    });
                }
                Insn::LogNot(d, s) => {
                    let c = cond!(*s, s0);
                    def!(rw, *d, 1);
                    out.push(TsInsn::LogNot { d: *d as u16, s: c });
                }
                Insn::LogAnd(d, a, b) | Insn::LogOr(d, a, b) => {
                    let ca = cond!(*a, s0);
                    let cb_ = cond!(*b, s1);
                    def!(rw, *d, 1);
                    let d = *d as u16;
                    out.push(if matches!(insn, Insn::LogAnd(..)) {
                        TsInsn::LogAnd { d, a: ca, b: cb_ }
                    } else {
                        TsInsn::LogOr { d, a: ca, b: cb_ }
                    });
                }
                Insn::BranchIfFalse(c, t) => {
                    let c = cond!(*c, s0);
                    out.push(TsInsn::BrFalse { s: c, t: *t });
                }
                Insn::TimeRead(d, kind) => match kind {
                    TimeReadKind::RealTime => {
                        defr!(*d);
                        out.push(TsInsn::RealTime { d: *d as u16 });
                    }
                    TimeReadKind::Time | TimeReadKind::STime => {
                        let w = if matches!(kind, TimeReadKind::Time) { 64 } else { 32 };
                        def!(rw, *d, w);
                        out.push(TsInsn::TimeInt {
                            d: *d as u16,
                            mask: ts_mask(w),
                        });
                    }
                },
                Insn::RealMath(d, a, b, op) => {
                    // §20.5: `$bitstoreal` and `$bitstoshortreal` read the
                    // operand's bits (`Value::to_u64`), which a register
                    // holds as they are: a real's IEEE 754 pattern, an
                    // integral value zero-extended. Converting it to real
                    // first read `64'h3FF0...` as 4.6e18.
                    let fa = if op.reads_bits() {
                        let r = *a as usize;
                        if !rr[r] {
                            let w = narrow_reg!(rw, r, "wide operand (bit conversion)");
                            if w == 0 || xc[r].is_some() {
                                gate!("bit conversion of a folded/empty integral");
                            }
                        }
                        r as u16
                    } else {
                        fsrc!(*a, s0)
                    };
                    let fb = if b == a { fa } else { fsrc!(*b, s1) };
                    // §20.5: `$rtoi`, `$realtobits` and `$shortrealtobits`
                    // give integral results (`RealMathOp::apply_bits`).
                    match op.integral_result() {
                        Some((w, signed)) => {
                            def!(rw, *d, w);
                            sg[*d as usize] = signed;
                        }
                        None => defr!(*d),
                    }
                    out.push(TsInsn::FMath {
                        d: *d as u16,
                        a: fa,
                        b: fb,
                        op: *op,
                    });
                }
                Insn::BlockingAssign(sig, r, w) => {
                    let s = *sig as usize;
                    if s >= signal_widths.len() {
                        gate!("real store dest oob");
                    }
                    if signal_real[s] {
                        // §6.12.2: an integral source converts with
                        // `Value::to_f64` (`fit_value_to_signal`).
                        if signal_widths[s] != 64 || *w != 64 {
                            gate!("real store width");
                        }
                        let src = fsrc!(*r, s0);
                        side_effects = true;
                        stored.push(*sig);
                        out.push(TsInsn::FStore { sig: *sig, s: src });
                    } else {
                        // A real into an integral variable rounds to the
                        // variable's width (`fit_value_to_signal`).
                        let sw = signal_widths[s];
                        if sw == 0 || sw > 64 || *w != sw {
                            gate!("real to integral store shape");
                        }
                        scratch_used = true;
                        out.push(TsInsn::FToI {
                            d: s0,
                            s: *r as u16,
                            mask: ts_mask(sw),
                        });
                        side_effects = true;
                        stored.push(*sig);
                        out.push(TsInsn::Store {
                            sig: *sig,
                            s: s0,
                            mask: ts_mask(sw),
                        });
                    }
                }
                Insn::NbaAssign(sig, r, w) => {
                    let s = *sig as usize;
                    if s >= signal_widths.len() {
                        gate!("real nba dest oob");
                    }
                    if signal_real[s] {
                        // The queued value is `resize_for_assign(64)`, which
                        // keeps a real and widens an integral operand the way
                        // `to_f64` reads it; the commit converts.
                        if signal_widths[s] != 64 || *w != 64 {
                            gate!("real nba width");
                        }
                        let src = fsrc!(*r, s0);
                        side_effects = true;
                        out.push(TsInsn::FStoreNba { sig: *sig, s: src });
                    } else {
                        let sw = signal_widths[s];
                        if sw == 0 || sw > 64 || *w != sw {
                            gate!("real to integral nba shape");
                        }
                        scratch_used = true;
                        out.push(TsInsn::FToI {
                            d: s0,
                            s: *r as u16,
                            mask: ts_mask(sw),
                        });
                        side_effects = true;
                        out.push(TsInsn::StoreNba {
                            sig: *sig,
                            s: s0,
                            w: sw,
                            mask: ts_mask(sw),
                        });
                    }
                }
                Insn::NbaAssignDelayedReg(dn) => {
                    if dn.signal_id as usize >= signal_widths.len() {
                        gate!("delayed nba dest oob");
                    }
                    let shape = |r: RegId| -> Option<(u16, u32, bool, bool)> {
                        let ru = r as usize;
                        if rr[ru] {
                            return Some((r as u16, 64, false, true));
                        }
                        let w = rw[ru]?;
                        if w == 0 || w > 64 || xc[ru].is_some() {
                            return None;
                        }
                        Some((r as u16, w, sg[ru], false))
                    };
                    let (Some(val), Some(delay)) = (shape(dn.value_reg), shape(dn.delay_reg)) else {
                        gate!("delayed nba operand shape");
                    };
                    side_effects = true;
                    out.push(TsInsn::DelayNba(Box::new(TsDelayNba {
                        data: (**dn).clone(),
                        val,
                        delay,
                        strict: false,
                    })));
                }
                // §7.4: a constant-index element of a real array is its own
                // variable. The hazard analysis names the array, not the
                // element, so an element this block also stores is saved
                // here, before any store to it can have run.
                Insn::LoadArrayElem(b) => {
                    let (first, lo, hi) = match &*b.array {
                        ArrayOperand::Dense { first_id, lo, hi, .. } => (*first_id, *lo, *hi),
                        ArrayOperand::Named(name) => match array_first_id.get(name.as_str()) {
                            Some(&t) => t,
                            None => gate!("real array unknown"),
                        },
                    };
                    let ir = b.index_reg as usize;
                    let const_ix = rc[ir].filter(|_| !mn!(ir) && !back_branch);
                    let Some(k) = const_ix else {
                        // §7.4.6: a run-time index reads the element, or
                        // aborts (x index, out of range: the four-state
                        // re-run supplies the value the VM gives).
                        // `ts_raw_hazard` saved every element of an array
                        // the block also stores after reading it.
                        if !ts_real_array(first, lo, hi, signal_widths, signal_real) {
                            gate!("real array element shape");
                        }
                        narrow_reg!(rw, ir, "wide array index");
                        defr!(b.dest);
                        out.push(TsInsn::ElemLoad(Box::new(TsElemOp {
                            first,
                            lo,
                            hi,
                            idx: ir as u16,
                            s: b.dest as u16,
                            w: 64,
                            mask: 0,
                            two_state: false,
                            journal: false,
                        })));
                        continue;
                    };
                    let ki = k as i64;
                    if ki < lo || ki > hi {
                        gate!("real array element out of range");
                    }
                    let eid = first + (ki - lo) as usize;
                    if eid >= signal_widths.len() || !signal_real[eid] || signal_widths[eid] != 64 {
                        gate!("real array element shape");
                    }
                    let e32 = eid as u32;
                    // A store earlier in a branch-free prefix covers the read.
                    let covered = stored.contains(&e32)
                        && !out.iter().any(|i| {
                            matches!(
                                i,
                                TsInsn::BrSigFalse { .. }
                                    | TsInsn::BrFalse { .. }
                                    | TsInsn::BrNz { .. }
                                    | TsInsn::Jmp { .. }
                                    | TsInsn::CaseJmp { .. }
                                    | TsInsn::CaseMaskJmp { .. }
                            )
                        });
                    if !covered
                        && !hazards.contains(&e32)
                        && insns
                            .iter()
                            .any(|i| matches!(i, Insn::BlockingAssign(s, ..) if *s == e32))
                    {
                        if stored.contains(&e32) {
                            gate!("real array element read after a branch and its store");
                        }
                        out.push(TsInsn::SaveSig { sig: e32 });
                    }
                    note_read(
                        eid,
                        0,
                        64,
                        true,
                        stored.contains(&e32),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                    defr!(b.dest);
                    out.push(TsInsn::LoadSig {
                        d: b.dest as u16,
                        sig: e32,
                    });
                }
                // `arr[i] = r` into an array of reals.
                Insn::BlockingAssignArray(d) => {
                    let (first, lo, hi) = match &*d.array {
                        ArrayOperand::Dense { first_id, lo, hi, .. } => (*first_id, *lo, *hi),
                        ArrayOperand::Named(name) => match array_first_id.get(name.as_str()) {
                            Some(&t) => t,
                            None => gate!("real array unknown"),
                        },
                    };
                    if d.width != 64 || !ts_real_array(first, lo, hi, signal_widths, signal_real) {
                        gate!("real array store shape");
                    }
                    let src = fsrc!(d.value_reg, s0);
                    side_effects = true;
                    let ir = d.index_reg as usize;
                    if let Some(k) = rc[ir].filter(|_| !mn!(ir)) {
                        let ki = k as i64;
                        if ki >= lo && ki <= hi {
                            let eid = (first + (ki - lo) as usize) as u32;
                            stored.push(eid);
                            if journal_now {
                                out.push(TsInsn::SaveSig { sig: eid });
                            }
                            out.push(TsInsn::FStore { sig: eid, s: src });
                        }
                    } else {
                        narrow_reg!(rw, ir, "wide array index");
                        out.push(TsInsn::FElemStore(Box::new(TsElemOp {
                            first,
                            lo,
                            hi,
                            idx: ir as u16,
                            s: src,
                            w: 64,
                            mask: 0,
                            two_state: false,
                            journal: journal_now,
                        })));
                    }
                }
                _ => gate!("real operand"),
            }
            continue;
        }
        match insn {
            Insn::Nop => {}
            Insn::WaitEdge(ix) => {
                has_wait = true;
                let resume = ins_i as u32 + 1;
                out.push(TsInsn::WaitEdge { ix: *ix, resume });
                wait_resume_fix.push((resume, out.len() as u32));
                let snap: Vec<(u16, u32, bool)> = rw
                    .iter()
                    .enumerate()
                    .filter_map(|(r, w)| w.map(|w| (r as u16, w, sg[r])))
                    .collect();
                wait_regs.push((resume, snap.into_boxed_slice()));
                for &sig in &hazards {
                    out.push(TsInsn::SaveSig { sig });
                }
            }
            Insn::WaitDelayReg(r) => {
                // §9.4.1: an integral delay (`#5` where the unit equals the
                // precision, `#(n)`). The VM hands the register's value to
                // `fsm_delay_ticks`, which quantizes `to_u64()` of an
                // integral value; a narrow register known non-negative holds
                // exactly that u64 as its two-state bits (no x past the read
                // guards, no sign to extend). A real delay other than the
                // folded constant below, a wide register, or a signed one
                // that may be negative keeps the four-state VM.
                let Some(w) = rw[*r as usize] else {
                    gate!("dynamic delay wait");
                };
                if w > 64 || mn!(*r) {
                    gate!("dynamic delay wait");
                }
                has_wait = true;
                let resume = ins_i as u32 + 1;
                out.push(TsInsn::WaitDelayInt {
                    r: *r as u16,
                    resume,
                });
                wait_resume_fix.push((resume, out.len() as u32));
                let snap: Vec<(u16, u32, bool)> = rw
                    .iter()
                    .enumerate()
                    .filter_map(|(r, w)| w.map(|w| (r as u16, w, sg[r])))
                    .collect();
                wait_regs.push((resume, snap.into_boxed_slice()));
                for &sig in &hazards {
                    out.push(TsInsn::SaveSig { sig });
                }
            }
            // No-op here: every lowered register is unsigned by construction
            // (signed sources bail below).
            Insn::ClearSigned(r) => sg[*r as usize] = false,
            Insn::LoadSignal(d, sig) => {
                let sig = *sig as usize;
                // A signed source (an `integer` loop counter, typically) is
                // admitted narrow as an unsigned bit pattern tagged signed in
                // `sg`; a WIDE signed source is admitted into the wide bank the
                // same way — the bank stores raw bit patterns, so a signedness
                // tag only drives signed compares/widening (which gate
                // themselves) and AShr (which re-derives the sign from the
                // runtime MSB).
                let signed = signal_signed.get(sig).copied().unwrap_or(true)
                    || matches!(insn, Insn::LoadSignalSigned(..));
                if sig_ok(sig) {
                    note_read(
                        sig,
                        0,
                        signal_widths[sig],
                        true,
                        stored.contains(&(sig as u32)),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                    def!(rw, *d, signal_widths[sig]);
                    sg[*d as usize] = signed;
                    out.push(TsInsn::LoadSig {
                        d: *d as u16,
                        sig: sig as u32,
                    });
                } else if sig_ok_wide(sig) {
                    let skip = !side_effects || stored.contains(&(sig as u32));
                    let s32 = sig as u32;
                    if let Some(e) = reads_wide.iter_mut().find(|(x, _)| *x == s32) {
                        e.1 &= skip;
                    } else {
                        reads_wide.push((s32, skip));
                    }
                    def!(rw, *d, signal_widths[sig]);
                    sg[*d as usize] = signed;
                    out.push(TsInsn::WLoadSig {
                        d: *d as u16,
                        sig: sig as u32,
                    });
                } else {
                    gate!("signal >512b");
                }
            }, Insn::LoadSignalSigned(d, sig) => {
                let sig = *sig as usize;
                // A signed source (an `integer` loop counter, typically) is
                // admitted narrow as an unsigned bit pattern tagged signed in
                // `sg`; a WIDE signed source is admitted into the wide bank the
                // same way — the bank stores raw bit patterns, so a signedness
                // tag only drives signed compares/widening (which gate
                // themselves) and AShr (which re-derives the sign from the
                // runtime MSB).
                let signed = signal_signed.get(sig).copied().unwrap_or(true)
                    || matches!(insn, Insn::LoadSignalSigned(..));
                if sig_ok(sig) {
                    note_read(
                        sig,
                        0,
                        signal_widths[sig],
                        true,
                        stored.contains(&(sig as u32)),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                    def!(rw, *d, signal_widths[sig]);
                    sg[*d as usize] = signed;
                    out.push(TsInsn::LoadSig {
                        d: *d as u16,
                        sig: sig as u32,
                    });
                } else if sig_ok_wide(sig) {
                    let skip = !side_effects || stored.contains(&(sig as u32));
                    let s32 = sig as u32;
                    if let Some(e) = reads_wide.iter_mut().find(|(x, _)| *x == s32) {
                        e.1 &= skip;
                    } else {
                        reads_wide.push((s32, skip));
                    }
                    def!(rw, *d, signal_widths[sig]);
                    sg[*d as usize] = signed;
                    out.push(TsInsn::WLoadSig {
                        d: *d as u16,
                        sig: sig as u32,
                    });
                } else {
                    gate!("signal >512b");
                }
            }
            Insn::LoadConst(d, k) => {
                if k.is_real {
                    // `LoadConst(real ticks); WaitDelayReg(d)` — the
                    // registration's constant-delay fold — lowers to one
                    // wait; any other real constant bails.
                    if let Some(Insn::WaitDelayReg(r)) = insns.get(ins_i + 1) {
                        if r == d {
                            has_wait = true;
                            let resume = ins_i as u32 + 2;
                            out.push(TsInsn::WaitDelayRaw {
                                raw: k.to_f64().to_bits(),
                                resume,
                            });
                            wait_resume_fix.push((resume, out.len() as u32));
                            let snap: Vec<(u16, u32, bool)> = rw
                                .iter()
                                .enumerate()
                                .filter_map(|(r, w)| w.map(|w| (r as u16, w, sg[r])))
                                .collect();
                            wait_regs.push((resume, snap.into_boxed_slice()));
                            for &sig in &hazards {
                                out.push(TsInsn::SaveSig { sig });
                            }
                            skip_next = true;
                            continue;
                        }
                    }
                    gate!("real constant");
                }
                if !back_branch
                    && k.has_xz()
                    && !k.is_signed
                    && (k.is_fill || k.width > 64)
                    && k.width <= 512
                {
                    def!(rw, *d, k.width);
                    xcw[*d as usize] = 1;
                    xcw_any = true;
                    continue;
                }
                if k.width > 64 {
                    if k.width > 512 || k.is_signed {
                        gate!("bare bail at bytecode.rs:15157");
                    }
                    let mut wv = vec![0u64; (k.width as usize).div_ceil(64)];
                    if !k.words_if_clean(&mut wv) {
                        gate!("bare bail at bytecode.rs:15161");
                    }
                    def!(rw, *d, k.width);
                    out.push(TsInsn::WConst {
                        d: *d as u16,
                        v: wv.into_boxed_slice(),
                    });
                } else if k.is_fill && !k.has_xz() {
                    // `'0` / `'1`: a fill takes the width of its consumer, so
                    // it rides the same fill-register path as `{N{bit}}` —
                    // the stores emit a range fill, and any other use bails.
                    let (v, _) = k.raw_bits();
                    def!(rw, *d, 1);
                    rw[*d as usize] = None;
                    wfill[*d as usize] = Some((v & 1) as u8);
                } else if k.has_xz() {
                    // Fold rather than reject: admitted only while it stays
                    // a constant all the way to a store (see the loop guard).
                    if k.is_real || k.is_fill {
                        gate!("x-const signed/real");
                    }
                    let Some((v, x)) = k.inline_bits() else {
                        gate!("x-const not inline");
                    };
                    def!(rw, *d, k.width);
                    let m = ts_mask(k.width);
                    xc[*d as usize] = Some((v & m, x & m));
                    // A signed one (an `integer` local's x start value,
                    // §6.8) is admitted only while nothing but a
                    // redefinition or a signedness flag touches it.
                    xc_sg[*d as usize] = k.is_signed;
                    xc_live.push(*d);
                } else if let Some(v) = clean_const(k) {
                    def!(rw, *d, k.width);
                    rc[*d as usize] = Some(v);
                    sg[*d as usize] = k.is_signed;
                    out.push(TsInsn::Const { d: *d as u16, v });
                } else if k.is_signed && k.width > 0 && k.width <= 64 && !k.is_real && !k.is_fill {
                    // A NEGATIVE signed constant (`-1`, `-32'sd5`, §5.7.1):
                    // the register holds its own-width two's-complement bit
                    // pattern, tagged signed and with NO known constant — the
                    // exact state a load of a signed variable holding the
                    // same value leaves (`LoadSig` above). Every consumer
                    // then treats it as possibly negative: a widening of it
                    // gates on `mn!` (sign extension, §11.8.2), signed
                    // compares and `>>>` read the sign from the MSB, and a
                    // store into a wider target gates too. Constant folds
                    // that read `rc` (array indices, casez patterns, const
                    // concatenations) do not see it, so they keep bailing
                    // exactly as before.
                    let (raw, x) = k.raw_bits();
                    if x != 0 {
                        gate!("x-const signed/real");
                    }
                    def!(rw, *d, k.width);
                    sg[*d as usize] = true;
                    rneg[*d as usize] = Some(raw & ts_mask(k.width));
                    out.push(TsInsn::Const {
                        d: *d as u16,
                        v: raw & ts_mask(k.width),
                    });
                } else {
                    gate!("constant not two-state");
                }
            }
            Insn::LoadSignalBit(d, sig, idx) => {
                let sig = *sig as usize;
                if !sig_ok_slice(sig) || *idx >= signal_widths[sig] || *idx > u16::MAX as u32 {
                    gate!("bare bail at bytecode.rs:15197");
                }
                let narrow = signal_widths[sig] <= 64;
                note_read(
                    sig,
                    *idx,
                    1,
                    narrow,
                    stored.contains(&(sig as u32)),
                    &mut reads_whole,
                    &mut reads_slice,
                );
                def!(rw, *d, 1);
                out.push(if narrow {
                    TsInsn::SigBit {
                        d: *d as u16,
                        sig: sig as u32,
                        bit: *idx as u16,
                    }
                } else {
                    TsInsn::SigBitW {
                        d: *d as u16,
                        sig: sig as u32,
                        bit: *idx as u16,
                    }
                });
            }
            Insn::LoadSignalRange(b_load_signal_range1) => {let (d, sig, l, r) = (&b_load_signal_range1.dest, &b_load_signal_range1.signal_id, &b_load_signal_range1.left, &b_load_signal_range1.right);
                let sig = *sig as usize;
                let (hi, lo) = (*l.max(r), *l.min(r));
                if !sig_ok_slice(sig) || hi >= signal_widths[sig] || hi > u16::MAX as u32 {
                    gate!("bare bail at bytecode.rs:15212");
                }
                let w = hi - lo + 1;
                if w > 64 {
                    if w > 512 {
                        gate!("bare bail at bytecode.rs:15217");
                    }
                    // Wide slice of a signal, noted as ≤64-bit chunks.
                    let mut off = 0;
                    while off < w {
                        let cw = (w - off).min(64);
                        note_read(
                            sig,
                            lo + off,
                            cw,
                            false,
                            stored.contains(&(sig as u32)),
                            &mut reads_whole,
                            &mut reads_slice,
                        );
                        off += 64;
                    }
                    def!(rw, *d, w);
                    out.push(TsInsn::WSigRange {
                        d: *d as u16,
                        sig: sig as u32,
                        lo: lo as u16,
                        w: w as u16,
                    });
                    continue;
                }
                let narrow = signal_widths[sig] <= 64;
                note_read(
                    sig,
                    lo,
                    w,
                    narrow,
                    stored.contains(&(sig as u32)),
                    &mut reads_whole,
                    &mut reads_slice,
                );
                def!(rw, *d, w);
                out.push(if narrow {
                    TsInsn::SigRange {
                        d: *d as u16,
                        sig: sig as u32,
                        lo: lo as u16,
                        mask: ts_mask(w),
                    }
                } else {
                    TsInsn::SigRangeW {
                        d: *d as u16,
                        sig: sig as u32,
                        lo: lo as u16,
                        w: w as u16,
                        mask: ts_mask(w),
                    }
                });
            }
            Insn::BitSelect(d, base, idx) => {
                let wb = narrow_reg!(rw, *base, "wide operand (bitsel)");
                narrow_reg!(rw, *idx, "wide bit index");
                def!(rw, *d, 1);
                out.push(TsInsn::BitDyn {
                    d: *d as u16,
                    s: *base as u16,
                    i: *idx as u16,
                    w: wb,
                });
            }
            Insn::BitSelectConst(d, s, idx) => {
                let sw = rw[*s as usize]?;
                if *idx >= sw || *idx > 511 {
                    gate!("bare bail at bytecode.rs:15264");
                }
                def!(rw, *d, 1);
                out.push(if sw > 64 {
                    TsInsn::BitFromW {
                        d: *d as u16,
                        s: *s as u16,
                        bit: *idx as u16,
                    }
                } else {
                    TsInsn::Bit {
                        d: *d as u16,
                        s: *s as u16,
                        bit: *idx as u8,
                    }
                });
            }
            Insn::RangeSelectConst(b_range_select_const) => {let (d, s, l, r) = (&b_range_select_const.dest, &b_range_select_const.base, &b_range_select_const.left, &b_range_select_const.right);
                let sw = rw[*s as usize]?;
                let (hi, lo) = (*l.max(r), *l.min(r));
                if hi >= sw || hi > 511 {
                    gate!("bare bail at bytecode.rs:15277");
                }
                let w = hi - lo + 1;
                def!(rw, *d, w);
                out.push(if sw > 64 {
                    if w > 64 {
                        TsInsn::WRange {
                            d: *d as u16,
                            s: *s as u16,
                            lo: lo as u16,
                            w: w as u16,
                        }
                    } else {
                        TsInsn::RangeFromW {
                            d: *d as u16,
                            s: *s as u16,
                            lo: lo as u16,
                            mask: ts_mask(w),
                        }
                    }
                } else {
                    TsInsn::Range {
                        d: *d as u16,
                        s: *s as u16,
                        lo: lo as u8,
                        mask: ts_mask(w),
                    }
                });
            }
            // §11.5.1 indexed part-select `base[idx +: w]` / `base[idx -: w]`
            // with a constant width. The index is runtime; the base is an
            // X-free two-state pattern, so an out-of-range index truncates the
            // read to the in-range bits (no x fill). Computed as a dynamic
            // shift+mask, matching `oob_range_select` on a clean value.
            Insn::RangeSelectW(b_range_select_w) => {let (d, base, idx, w, up) = (&b_range_select_w.dest, &b_range_select_w.base, &b_range_select_w.idx, &b_range_select_w.width, &b_range_select_w.up);
                narrow_reg!(rw, *base, "wide operand (rngselw)");
                let wi = narrow_reg!(rw, *idx, "wide part-select index");
                if wi > 24 {
                    gate!("wide part-select index");
                }
                let w = *w;
                if w == 0 || w > 64 || rw[*base as usize].unwrap() > 64 {
                    gate!("bare bail at bytecode.rs:range-select-w");
                }
                def!(rw, *d, w);
                out.push(TsInsn::RangeSelW {
                    d: *d as u16,
                    s: *base as u16,
                    i: *idx as u16,
                    w,
                    down: !*up,
                    mask: ts_mask(w),
                });
            }
            // A plain register copy. Lowered as `d = s | s`, which is exact
            // (`x | x == x`) and needs no new opcode or executor arm — the
            // wide bank has the same identity. Worth an arm at all because
            // the TS bail census measured `Move` gating 43.8M interpreter
            // evaluations on the C906 SoC (14.1% of all of them): the block
            // was not doing anything two-state could not express, it just
            // had no lowering.
            Insn::Move(d, s) => {
                if let Some(f) = xfill[*s as usize] {
                    def!(rw, *d, 1);
                    rw[*d as usize] = None;
                    xfill[*d as usize] = Some(f);
                    continue;
                }
                if let Some(bit) = wfill[*s as usize] {
                    def!(rw, *d, 1);
                    rw[*d as usize] = None;
                    wfill[*d as usize] = Some(bit);
                    continue;
                }
                let Some(w) = rw[*s as usize] else {
                    gate!("move source width unknown");
                };
                if let Some(k) = xc[*s as usize] {
                    def!(rw, *d, w);
                    xc[*d as usize] = Some(k);
                    xc_live.push(*d);
                    continue;
                }
                def!(rw, *d, w);
                sg[*d as usize] = sg[*s as usize];
                rc[*d as usize] = rc[*s as usize];
                let (d, s) = (*d as u16, *s as u16);
                out.push(if w > 64 {
                    TsInsn::WOr { d, a: s, b: s }
                } else {
                    TsInsn::Range {
                        d,
                        s,
                        lo: 0,
                        mask: ts_mask(w),
                    }
                });
            }
            // §11.4.11 conditional. The TS bail census measured `Select`
            // gating 57.8M interpreter evaluations (18.6%) — muxes are
            // everywhere in RTL and nothing about them resists two-state.
            // Both branches must share a width: the 4-state arm yields the
            // CHOSEN branch's own width, and a downstream `Not`/`Range` masks
            // by the register width, so adopting the max would change those
            // results. Unequal branches bail (conservative, still covers the
            // ordinary same-width mux).
            Insn::Select(b_select) => {let (d, c, a, b) = (&b_select.dest, &b_select.cond, &b_select.r#then, &b_select.r#else);
                if b_select.kind != SelectKind::Bits {
                    gate!("nonintegral select");
                }
                let (wc, wa, wb) = (rw[*c as usize]?, rw[*a as usize]?, rw[*b as usize]?);
                if wa != wb {
                    gate!("select branch widths differ");
                }
                if wc > 64 {
                    gate!("wide select condition");
                }
                if wa > 512 {
                    gate!("select >512b");
                }
                def!(rw, *d, wa);
                sg[*d as usize] = sg[*a as usize] && sg[*b as usize];
                let (d, c, a, b) = (*d as u16, *c as u16, *a as u16, *b as u16);
                out.push(if wa > 64 {
                    TsInsn::WSel { d, c, a, b }
                } else {
                    TsInsn::Sel {
                        d,
                        c,
                        a,
                        b,
                        m: ts_mask(wa),
                    }
                });
            }
            Insn::BitXor(d, a, b) => {
                let (wa, wb) = (rw[*a as usize]?, rw[*b as usize]?);
                let (aw, bw) = (wa > 64, wb > 64);
                if aw != bw {
                    // Mixed-bank operands — bail rather than model the
                    // zero-extension across banks.
                    gate!("mixed-width bitop");
                }
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (bitop)");
                }
                let w = wa.max(wb);
                if aw && w > 512 {
                    gate!("wide bitop >512b");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if aw {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::WXor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::WXor { d, a, b });
                            out.push(TsInsn::WNot {
                                d,
                                s: d,
                                w: w as u16,
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::WAnd { d, a, b }),
                        _ => out.push(TsInsn::WOr { d, a, b }),
                    }
                } else {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::Xor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::Xor { d, a, b });
                            out.push(TsInsn::Not {
                                d,
                                s: d,
                                mask: ts_mask(w),
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::And { d, a, b }),
                        _ => out.push(TsInsn::Or { d, a, b }),
                    }
                }
            }, Insn::BitXnor(d, a, b) => {
                let (wa, wb) = (rw[*a as usize]?, rw[*b as usize]?);
                let (aw, bw) = (wa > 64, wb > 64);
                if aw != bw {
                    // Mixed-bank operands — bail rather than model the
                    // zero-extension across banks.
                    gate!("mixed-width bitop");
                }
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (bitop)");
                }
                let w = wa.max(wb);
                if aw && w > 512 {
                    gate!("wide bitop >512b");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if aw {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::WXor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::WXor { d, a, b });
                            out.push(TsInsn::WNot {
                                d,
                                s: d,
                                w: w as u16,
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::WAnd { d, a, b }),
                        _ => out.push(TsInsn::WOr { d, a, b }),
                    }
                } else {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::Xor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::Xor { d, a, b });
                            out.push(TsInsn::Not {
                                d,
                                s: d,
                                mask: ts_mask(w),
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::And { d, a, b }),
                        _ => out.push(TsInsn::Or { d, a, b }),
                    }
                }
            }, Insn::BitAnd(d, a, b) => {
                let (wa, wb) = (rw[*a as usize]?, rw[*b as usize]?);
                let (aw, bw) = (wa > 64, wb > 64);
                if aw != bw {
                    // Mixed-bank operands — bail rather than model the
                    // zero-extension across banks.
                    gate!("mixed-width bitop");
                }
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (bitop)");
                }
                let w = wa.max(wb);
                if aw && w > 512 {
                    gate!("wide bitop >512b");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if aw {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::WXor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::WXor { d, a, b });
                            out.push(TsInsn::WNot {
                                d,
                                s: d,
                                w: w as u16,
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::WAnd { d, a, b }),
                        _ => out.push(TsInsn::WOr { d, a, b }),
                    }
                } else {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::Xor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::Xor { d, a, b });
                            out.push(TsInsn::Not {
                                d,
                                s: d,
                                mask: ts_mask(w),
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::And { d, a, b }),
                        _ => out.push(TsInsn::Or { d, a, b }),
                    }
                }
            }, Insn::BitOr(d, a, b) => {
                let (wa, wb) = (rw[*a as usize]?, rw[*b as usize]?);
                let (aw, bw) = (wa > 64, wb > 64);
                if aw != bw {
                    // Mixed-bank operands — bail rather than model the
                    // zero-extension across banks.
                    gate!("mixed-width bitop");
                }
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (bitop)");
                }
                let w = wa.max(wb);
                if aw && w > 512 {
                    gate!("wide bitop >512b");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if aw {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::WXor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::WXor { d, a, b });
                            out.push(TsInsn::WNot {
                                d,
                                s: d,
                                w: w as u16,
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::WAnd { d, a, b }),
                        _ => out.push(TsInsn::WOr { d, a, b }),
                    }
                } else {
                    match insn {
                        Insn::BitXor(..) => out.push(TsInsn::Xor { d, a, b }),
                        Insn::BitXnor(..) => {
                            out.push(TsInsn::Xor { d, a, b });
                            out.push(TsInsn::Not {
                                d,
                                s: d,
                                mask: ts_mask(w),
                            });
                        }
                        Insn::BitAnd(..) => out.push(TsInsn::And { d, a, b }),
                        _ => out.push(TsInsn::Or { d, a, b }),
                    }
                }
            }
            Insn::BitNot(d, s) => {
                let w = rw[*s as usize]?;
                let s_sg = sg[*s as usize];
                def!(rw, *d, w);
                sg[*d as usize] = s_sg;
                out.push(if w > 64 {
                    if w > 512 {
                        gate!("bare bail at bytecode.rs:15409");
                    }
                    TsInsn::WNot {
                        d: *d as u16,
                        s: *s as u16,
                        w: w as u16,
                    }
                } else {
                    TsInsn::Not {
                        d: *d as u16,
                        s: *s as u16,
                        mask: ts_mask(w),
                    }
                });
            }
            // §11.4.3 two's-complement negation. Two-state patterns are X-free,
            // and every lowered register is an unsigned bit pattern, so `-x`
            // is `(!x + 1) & mask` — the 4-state all-X case (unknown operand
            // bit) cannot arise. Result keeps the operand width.
            Insn::Negate(d, s) => {
                let w = rw[*s as usize]?;
                if w > 64 {
                    gate!("wide operand (negate)");
                }
                let s_sg = sg[*s as usize];
                // `-8'sd1` compiles to the negation of a positive constant:
                // note the (negative, signed) result like a negative
                // constant load, so a widening `Resize` can sign-extend it.
                let known = rc[*s as usize];
                def!(rw, *d, w);
                sg[*d as usize] = s_sg;
                if let Some(v) = known
                    && s_sg
                    && w > 0
                {
                    let r = v.wrapping_neg() & ts_mask(w);
                    if (r >> (w - 1)) & 1 == 1 {
                        rneg[*d as usize] = Some(r);
                    }
                }
                out.push(TsInsn::Negate {
                    d: *d as u16,
                    s: *s as u16,
                    mask: ts_mask(w),
                });
            }
            // Wrapping at max operand width; zero-extension is the correct
            // §11.8.1 widening because both registers are unsigned.
            Insn::Add(d, a, b) => {
                let (wa, wb) = (
                    narrow_reg!(rw, *a, "wide operand (add/sub)"),
                    narrow_reg!(rw, *b, "wide operand (add/sub)"),
                );
                let w = wa.max(wb);
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (add/sub)");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                out.push(if matches!(insn, Insn::Add(..)) {
                    TsInsn::Add {
                        d,
                        a,
                        b,
                        mask: ts_mask(w),
                    }
                } else {
                    TsInsn::Sub {
                        d,
                        a,
                        b,
                        mask: ts_mask(w),
                    }
                });
            }, Insn::Sub(d, a, b) => {
                let (wa, wb) = (
                    narrow_reg!(rw, *a, "wide operand (add/sub)"),
                    narrow_reg!(rw, *b, "wide operand (add/sub)"),
                );
                let w = wa.max(wb);
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (add/sub)");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                out.push(if matches!(insn, Insn::Add(..)) {
                    TsInsn::Add {
                        d,
                        a,
                        b,
                        mask: ts_mask(w),
                    }
                } else {
                    TsInsn::Sub {
                        d,
                        a,
                        b,
                        mask: ts_mask(w),
                    }
                });
            }
            // §11.4.10 logical shifts. Result width = LEFT operand width.
            // AShr is excluded: every lowered register is unsigned, so an
            // arithmetic shift would need sign tracking the bank lacks.
            Insn::Shl(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (shift)");
                narrow_reg!(rw, *b, "wide shift amount");
                let a_sg = sg[*a as usize];
                def!(rw, *d, wa);
                sg[*d as usize] = a_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                out.push(if matches!(insn, Insn::Shl(..)) {
                    TsInsn::Shl {
                        d,
                        a,
                        b,
                        w: wa,
                        mask: ts_mask(wa),
                    }
                } else {
                    TsInsn::Shr { d, a, b, w: wa }
                });
            }, Insn::Shr(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (shift)");
                narrow_reg!(rw, *b, "wide shift amount");
                let a_sg = sg[*a as usize];
                def!(rw, *d, wa);
                sg[*d as usize] = a_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                out.push(if matches!(insn, Insn::Shl(..)) {
                    TsInsn::Shl {
                        d,
                        a,
                        b,
                        w: wa,
                        mask: ts_mask(wa),
                    }
                } else {
                    TsInsn::Shr { d, a, b, w: wa }
                });
            }
            // §11.4.10 arithmetic shift-right: preserves the SIGN bit, filling
            // the vacated high bits with it. The bytecode emits `AShr` only in
            // a signed context (§11.8.1), so the left operand is a signed bit
            // pattern (MSB = sign, runtime data): the executor re-derives it.
            // Result width = left operand width, like `Shr`.
            Insn::AShr(d, a, b) => {
                let a_sg = sg[*a as usize];
                if !a_sg {
                    // A logical shift on an unsigned register; bytecode normally
                    // lowers this to `Shr`, but keep the identity explicit.
                    gate!("ashr unsigned");
                }
                narrow_reg!(rw, *b, "wide shift amount");
                let wa = rw[*a as usize]?;
                if wa > 512 {
                    gate!("wide ashr >512b");
                }
                def!(rw, *d, wa);
                sg[*d as usize] = a_sg;
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if wa > 64 {
                    out.push(TsInsn::WAShr { d, s: a, amt: b, w: wa });
                } else {
                    out.push(TsInsn::AShr { d, s: a, amt: b, w: wa });
                }
            }
            // 4-state table semantics (x/z selector -> default) cannot lower
            // to the 2-state pipeline. `CaseJump` is the exception and is
            // handled below, as is `CaseMaskJump`: the eval-site prefilter
            // proves every signal the block reads is X-free, so their selectors
            // cannot carry x/z and the "no pattern matches -> default" /
            // wildcard-chain branches are unreachable, leaving a plain
            // bounds-checked table index.
            Insn::CaseLut(..) => return None,
            Insn::Format(..) => return None,
            Insn::StrOp(..) => return None,
            Insn::BlockingAssignString(..) => return None,
            // 1-bit results. CaseEq/CaseNeq equal Eq/Neq on X-free values.
            Insn::CasezEq(d, a, b) | Insn::CasexEq(d, a, b) => {
                has_wild_case = true;
                let sw = narrow_reg!(rw, *a, "wide operand (casez)");
                let Some(pw) = rw[*b as usize] else {
                    gate!("casez pattern width unknown");
                };
                if pw > 64 {
                    gate!("wide operand (casez)");
                }
                let casex = matches!(insn, Insn::CasexEq(..));
                let (pv, px) = if let Some((v, x)) = xc[*b as usize] {
                    (v, x)
                } else if let Some(v) = rc[*b as usize] {
                    (v, 0u64)
                } else {
                    gate!("casez pattern not const");
                };
                let w = sw.max(pw);
                let m = ts_mask(w);
                // §12.5 sizes selector and label to the wider of them; §11.8.2
                // sign-extends a signed operand to that width. The masked
                // compare below reads the selector register raw, so a signed
                // selector narrower than the label must be sign-extended into a
                // scratch register first; an unsigned selector keeps its
                // zero-extension (§11.8.1).
                let mut sel = *a as u16;
                if sw < w && mn!(*a) {
                    scratch_used = true;
                    let ext = s0;
                    let sh = (64 - sw) as u64;
                    out.push(TsInsn::Const { d: ext, v: sh });
                    out.push(TsInsn::Shl {
                        d: s1,
                        a: sel,
                        b: ext,
                        w: 64,
                        mask: u64::MAX,
                    });
                    out.push(TsInsn::AShr {
                        d: ext,
                        s: s1,
                        amt: ext,
                        w: 64,
                    });
                    out.push(TsInsn::Mask {
                        d: ext,
                        mask: ts_mask(w),
                    });
                    sel = ext;
                }
                // Z (val=1,xz=1) is the wildcard for casez; casex also
                // treats X (val=0,xz=1) as one. A literal X in a casez
                // pattern never equals a clean selector bit.
                let wild = if casex { px } else { px & pv };
                let d = *d as u16;
                def!(rw, d, 1);
                if !casex && (px & !pv) != 0 {
                    rc[d as usize] = Some(0);
                    out.push(TsInsn::Const { d, v: 0 });
                } else {
                    let mask = m & !wild;
                    out.push(TsInsn::MaskEq {
                        d,
                        s: sel,
                        mask,
                        v: pv & mask,
                    });
                }
            }
            Insn::Eq(d, a, b) => {
                if matches!(insn, Insn::CaseEq(..)) {
                    has_case_eq = true;
                }
                let wa = narrow_reg!(rw, *a, "wide operand (eq)");
                let wb = narrow_reg!(rw, *b, "wide operand (eq)");
                if sg[*a as usize]
                    && sg[*b as usize]
                    && wa != wb
                    && (if wa < wb { mn!(*a) } else { mn!(*b) })
                {
                    gate!("signed widening (eq)");
                }
                def!(rw, *d, 1);
                out.push(TsInsn::Eq {
                    d: *d as u16,
                    a: *a as u16,
                    b: *b as u16,
                });
            }, Insn::CaseEq(d, a, b) => {
                if matches!(insn, Insn::CaseEq(..)) {
                    has_case_eq = true;
                }
                let wa = narrow_reg!(rw, *a, "wide operand (eq)");
                let wb = narrow_reg!(rw, *b, "wide operand (eq)");
                if sg[*a as usize]
                    && sg[*b as usize]
                    && wa != wb
                    && (if wa < wb { mn!(*a) } else { mn!(*b) })
                {
                    gate!("signed widening (eq)");
                }
                def!(rw, *d, 1);
                out.push(TsInsn::Eq {
                    d: *d as u16,
                    a: *a as u16,
                    b: *b as u16,
                });
            }
            Insn::Neq(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (neq)");
                let wb = narrow_reg!(rw, *b, "wide operand (neq)");
                if sg[*a as usize]
                    && sg[*b as usize]
                    && wa != wb
                    && (if wa < wb { mn!(*a) } else { mn!(*b) })
                {
                    gate!("signed widening (neq)");
                }
                def!(rw, *d, 1);
                out.push(TsInsn::Neq {
                    d: *d as u16,
                    a: *a as u16,
                    b: *b as u16,
                });
            }
            // §5.5.1: unsigned compare when either operand is unsigned —
            // always here, since every lowered register is unsigned.
            Insn::Lt(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (cmp)");
                let wb = narrow_reg!(rw, *b, "wide operand (cmp)");
                let both_sg = sg[*a as usize] && sg[*b as usize];
                def!(rw, *d, 1);
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if both_sg {
                    let kind = match insn {
                        Insn::Lt(..) => 0,
                        Insn::Leq(..) => 1,
                        Insn::Gt(..) => 2,
                        _ => 3,
                    };
                    out.push(TsInsn::CmpS {
                        d,
                        a,
                        b,
                        kind,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                    });
                    continue;
                }
                out.push(match insn {
                    Insn::Lt(..) => TsInsn::Lt { d, a, b },
                    Insn::Leq(..) => TsInsn::Leq { d, a, b },
                    Insn::Gt(..) => TsInsn::Gt { d, a, b },
                    _ => TsInsn::Geq { d, a, b },
                });
            }, Insn::Leq(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (cmp)");
                let wb = narrow_reg!(rw, *b, "wide operand (cmp)");
                let both_sg = sg[*a as usize] && sg[*b as usize];
                def!(rw, *d, 1);
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if both_sg {
                    let kind = match insn {
                        Insn::Lt(..) => 0,
                        Insn::Leq(..) => 1,
                        Insn::Gt(..) => 2,
                        _ => 3,
                    };
                    out.push(TsInsn::CmpS {
                        d,
                        a,
                        b,
                        kind,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                    });
                    continue;
                }
                out.push(match insn {
                    Insn::Lt(..) => TsInsn::Lt { d, a, b },
                    Insn::Leq(..) => TsInsn::Leq { d, a, b },
                    Insn::Gt(..) => TsInsn::Gt { d, a, b },
                    _ => TsInsn::Geq { d, a, b },
                });
            }, Insn::Gt(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (cmp)");
                let wb = narrow_reg!(rw, *b, "wide operand (cmp)");
                let both_sg = sg[*a as usize] && sg[*b as usize];
                def!(rw, *d, 1);
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if both_sg {
                    let kind = match insn {
                        Insn::Lt(..) => 0,
                        Insn::Leq(..) => 1,
                        Insn::Gt(..) => 2,
                        _ => 3,
                    };
                    out.push(TsInsn::CmpS {
                        d,
                        a,
                        b,
                        kind,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                    });
                    continue;
                }
                out.push(match insn {
                    Insn::Lt(..) => TsInsn::Lt { d, a, b },
                    Insn::Leq(..) => TsInsn::Leq { d, a, b },
                    Insn::Gt(..) => TsInsn::Gt { d, a, b },
                    _ => TsInsn::Geq { d, a, b },
                });
            }, Insn::Geq(d, a, b) => {
                let wa = narrow_reg!(rw, *a, "wide operand (cmp)");
                let wb = narrow_reg!(rw, *b, "wide operand (cmp)");
                let both_sg = sg[*a as usize] && sg[*b as usize];
                def!(rw, *d, 1);
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                if both_sg {
                    let kind = match insn {
                        Insn::Lt(..) => 0,
                        Insn::Leq(..) => 1,
                        Insn::Gt(..) => 2,
                        _ => 3,
                    };
                    out.push(TsInsn::CmpS {
                        d,
                        a,
                        b,
                        kind,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                    });
                    continue;
                }
                out.push(match insn {
                    Insn::Lt(..) => TsInsn::Lt { d, a, b },
                    Insn::Leq(..) => TsInsn::Leq { d, a, b },
                    Insn::Gt(..) => TsInsn::Gt { d, a, b },
                    _ => TsInsn::Geq { d, a, b },
                });
            }
            Insn::LogNot(d, s) => {
                narrow_reg!(rw, *s, "wide operand (lognot)");
                def!(rw, *d, 1);
                out.push(TsInsn::LogNot {
                    d: *d as u16,
                    s: *s as u16,
                });
            }
            Insn::LogAnd(d, a, b) => {
                narrow_reg!(rw, *a, "wide operand (logic)");
                narrow_reg!(rw, *b, "wide operand (logic)");
                def!(rw, *d, 1);
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                out.push(if matches!(insn, Insn::LogAnd(..)) {
                    TsInsn::LogAnd { d, a, b }
                } else {
                    TsInsn::LogOr { d, a, b }
                });
            }, Insn::LogOr(d, a, b) => {
                narrow_reg!(rw, *a, "wide operand (logic)");
                narrow_reg!(rw, *b, "wide operand (logic)");
                def!(rw, *d, 1);
                let (d, a, b) = (*d as u16, *a as u16, *b as u16);
                out.push(if matches!(insn, Insn::LogAnd(..)) {
                    TsInsn::LogAnd { d, a, b }
                } else {
                    TsInsn::LogOr { d, a, b }
                });
            }
            Insn::BinOpConstAdd2(a) => {
                if mn!(a.s1) || mn!(a.s2) {
                    gate!("signed operand (addc2)");
                }
                // Exactly the two `AddC` lowerings the pair had before
                // merging — in order, so a chained `s2 == d1` sees d1's
                // freshly defined width.
                let w1 = narrow_reg!(rw, a.s1, "wide operand (addc2)");
                let v1 = clean_const(&a.k1)?;
                let wr1 = w1.max(a.k1.width);
                def!(rw, a.d1, wr1);
                out.push(TsInsn::AddC {
                    d: a.d1 as u16,
                    s: a.s1 as u16,
                    k: v1,
                    mask: ts_mask(wr1),
                });
                let w2 = narrow_reg!(rw, a.s2, "wide operand (addc2)");
                let v2 = clean_const(&a.k2)?;
                let wr2 = w2.max(a.k2.width);
                def!(rw, a.d2, wr2);
                out.push(TsInsn::AddC {
                    d: a.d2 as u16,
                    s: a.s2 as u16,
                    k: v2,
                    mask: ts_mask(wr2),
                });
            }
            Insn::BinOpConst(..) | Insn::CmpBranchConst(..) => {
                let (d, s, k, kind, branch_t) = match insn {
                    Insn::BinOpConst(b_bin_op_const) => { let (d, s, k, kind) = (&b_bin_op_const.dest, &b_bin_op_const.src, &b_bin_op_const.val, &b_bin_op_const.kind); (d, s, k, kind, None)},
                    Insn::CmpBranchConst(c) => (&c.tmp, &c.src, &c.val, &c.kind, Some(c.target)),
                    _ => unreachable!(),
                };
                if branch_t.is_some()
                    && !matches!(kind, BinOpConstKind::Eq | BinOpConstKind::CaseEq)
                {
                    gate!("unsupported constant comparison");
                }
                let w = narrow_reg!(rw, *s, "wide operand (binop-const)");
                // `x === 1'bx` (e.g. SRAM `if (^addr === 1'bx)`): on a clean
                // two-state register, a case-equality against a constant with
                // X/Z bits is ALWAYS 0. Marking `has_case_eq` keeps `tsx` off
                // so an actual X input falls back to the 4-state VM.
                if matches!(kind, BinOpConstKind::CaseEq)
                    && k.has_xz()
                    && !k.is_real
                    && !k.is_fill
                    && k.width <= 64
                    && xfill[*s as usize].is_none()
                {
                    has_case_eq = true;
                    def!(rw, *d, 1);
                    rc[*d as usize] = Some(0);
                    out.push(TsInsn::Const { d: *d as u16, v: 0 });
                    if let Some(t) = branch_t {
                        out.push(TsInsn::Jmp { t });
                    }
                    continue;
                }
                // A negative signed constant operand (`x == -1`, `x + -3`)
                // is its own-width bit pattern. Every kind here (xor, and,
                // or, add, sub, mul, equality) is exact on that pattern at
                // the result width unless the constant itself must be
                // sign-extended — narrower than the result in a signed
                // expression (§11.8.2). In an unsigned expression
                // (`sg[s]` clear) it zero-extends (§11.8.1), which is what
                // the pattern does.
                let v = match clean_const(k) {
                    Some(v) => v,
                    None if k.is_signed
                        && !k.is_real
                        && !k.is_fill
                        && k.width > 0
                        && k.width <= 64
                        && (k.width >= w || !sg[*s as usize]) =>
                    {
                        let (raw, x) = k.raw_bits();
                        if x != 0 {
                            gate!("x-const signed/real");
                        }
                        raw & ts_mask(k.width)
                    }
                    None => gate!("negative constant widened (binop-const)"),
                };
                let both_sg = sg[*s as usize] && k.is_signed;
                if both_sg && w < k.width && mn!(*s) {
                    gate!("signed widening (binop-const)");
                }
                match kind {
                    BinOpConstKind::Xor => {
                        def!(rw, *d, w.max(k.width));
                        sg[*d as usize] = both_sg;
                        out.push(TsInsn::XorC {
                            d: *d as u16,
                            s: *s as u16,
                            k: v,
                        });
                    }
                    BinOpConstKind::Eq | BinOpConstKind::CaseEq => {
                        if matches!(kind, BinOpConstKind::CaseEq) {
                            has_case_eq = true;
                        }
                        def!(rw, *d, 1);
                        out.push(TsInsn::EqC {
                            d: *d as u16,
                            s: *s as u16,
                            k: v,
                        });
                    }
                    BinOpConstKind::Add => {
                        let wr = w.max(k.width);
                        def!(rw, *d, wr);
                        sg[*d as usize] = both_sg;
                        out.push(TsInsn::AddC {
                            d: *d as u16,
                            s: *s as u16,
                            k: v,
                            mask: ts_mask(wr),
                        });
                    }
                    // No constant-operand two-state form for these. The
                    // constant is materialised in the DESTINATION register,
                    // which this instruction defines anyway, and the
                    // register form follows; `d == s` would clobber the
                    // source first.
                    BinOpConstKind::And
                    | BinOpConstKind::Or
                    | BinOpConstKind::Mul
                    | BinOpConstKind::Sub => {
                        if k.width > 64 {
                            gate!("bare bail at bytecode.rs:15625");
                        }
                        let wr = w.max(k.width);
                        def!(rw, *d, wr);
                        sg[*d as usize] = both_sg;
                        let (d, s) = (*d as u16, *s as u16);
                        // In place (`d == s`, an index scaled in place):
                        // the constant goes to the scratch register.
                        let kr = if d == s {
                            scratch_used = true;
                            s0
                        } else {
                            d
                        };
                        out.push(TsInsn::Const { d: kr, v });
                        out.push(match kind {
                            BinOpConstKind::And => TsInsn::And { d, a: s, b: kr },
                            BinOpConstKind::Or => TsInsn::Or { d, a: s, b: kr },
                            BinOpConstKind::Sub => TsInsn::Sub {
                                d,
                                a: s,
                                b: kr,
                                mask: ts_mask(wr),
                            },
                            _ => TsInsn::Mul {
                                d,
                                a: s,
                                b: kr,
                                mask: ts_mask(wr),
                            },
                        });
                    }
                }
                if let Some(t) = branch_t {
                    out.push(TsInsn::BrFalse { s: *d, t });
                }
            }
            Insn::Concat(d, parts) => {
                let mut total = 0u32;
                let mut any_wide = false;
                let mut lowered: Vec<(u16, u16, bool)> = Vec::with_capacity(parts.len());
                for &p in parts.iter() {
                    let Some(w) = rw[p as usize] else {
                        gate!("concat part width unknown");
                    };
                    if w > 512 {
                        gate!("concat part >512b");
                    }
                    total += w;
                    if w > 64 {
                        any_wide = true;
                    }
                    lowered.push((p as u16, w as u16, w > 64));
                }
                if total == 0 || total > 512 {
                    gate!("concat total >512b");
                }
                def!(rw, *d, total);
                out.push(if total > 64 || any_wide {
                    TsInsn::WConcat {
                        d: *d as u16,
                        parts: lowered.into_boxed_slice(),
                    }
                } else if lowered.len() == 2 {
                    // Narrow forms: every part is ≤ 64 bits here.
                    TsInsn::Concat2 {
                        d: *d as u16,
                        a: lowered[0].0,
                        wa: lowered[0].1 as u8,
                        b: lowered[1].0,
                        wb: lowered[1].1 as u8,
                    }
                } else if lowered.len() == 3 {
                    TsInsn::Concat3 {
                        d: *d as u16,
                        a: lowered[0].0,
                        wa: lowered[0].1 as u8,
                        b: lowered[1].0,
                        wb: lowered[1].1 as u8,
                        c: lowered[2].0,
                        wc: lowered[2].1 as u8,
                    }
                } else {
                    TsInsn::Concat {
                        d: *d as u16,
                        parts: lowered
                            .into_iter()
                            .map(|(r, w, _)| (r, w as u8))
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    }
                });
            }
            Insn::Resize(r, w) => {
                if xcw_resize {
                    // Width only, as below: not a new value of another width.
                    rw[*r as usize] = Some(*w);
                    def_tc[*r as usize] = tcount[cur_i];
                    xcw[*r as usize] = 1;
                    continue;
                }
                let cur = rw[*r as usize]?;
                if *w > 512 {
                    gate!("bare bail at bytecode.rs:15697");
                }
                if *w > cur && mn!(*r) {
                    // A known negative constant sign-extends here, at
                    // lowering time (§11.8.2): the register is redefined to
                    // the constant's pattern at the new width.
                    if let Some(k) = rneg[*r as usize]
                        && *w <= 64
                        && cur > 0
                    {
                        let ext = (k | !ts_mask(cur)) & ts_mask(*w);
                        out.push(TsInsn::Const {
                            d: *r as u16,
                            v: ext,
                        });
                        rw[*r as usize] = Some(*w);
                        def_tc[*r as usize] = tcount[cur_i];
                        rneg[*r as usize] = Some(ext);
                        continue;
                    }
                    gate!("signed widening (resize)");
                }
                if *w > 64 {
                    if *w > max_wide {
                        max_wide = *w;
                    }
                    if cur <= 64 {
                        out.push(TsInsn::WFromN { r: *r as u16 });
                    } else if *w < cur {
                        out.push(TsInsn::WMask {
                            d: *r as u16,
                            w: *w as u16,
                        });
                    }
                    rw[*r as usize] = Some(*w);
                    def_tc[*r as usize] = tcount[cur_i];
                    rc[*r as usize] = None;
                    continue;
                }
                if cur > 64 {
                    out.push(TsInsn::NFromW {
                        r: *r as u16,
                        mask: ts_mask(*w),
                    });
                    rw[*r as usize] = Some(*w);
                    def_tc[*r as usize] = tcount[cur_i];
                    rc[*r as usize] = None;
                    continue;
                }
                if *w < cur {
                    out.push(TsInsn::Mask {
                        d: *r as u16,
                        mask: ts_mask(*w),
                    });
                }
                // Widening zero-extends — free for an unsigned register.
                // Redefinition width-conflict does not apply: Resize is a
                // width CHANGE of the same value, not a second definition.
                // It IS the point the width now dates from, though, so the
                // phi guard measures from here (without marking a conflict,
                // which would newly reject blocks that lower correctly today).
                rw[*r as usize] = Some(*w);
                def_tc[*r as usize] = tcount[cur_i];
                // Keep const knowledge in sync with the (possible) truncation.
                if let Some(k) = rc[*r as usize] {
                    rc[*r as usize] = Some(k & ts_mask(*w));
                }
                // A negative constant cut to fewer bits is negative only if its
                // new sign bit is set (§6.24.1, §10.7).
                if let Some(k) = rneg[*r as usize] {
                    let k = k & ts_mask(*w);
                    let neg = *w > 0 && (k >> (*w - 1)) & 1 == 1;
                    rneg[*r as usize] = neg.then_some(k);
                    rc[*r as usize] = (!neg).then_some(k);
                }
            }
            Insn::BranchIfSignalFalse(sig, t, bit) => {
                let sig = *sig as usize;
                if *bit == u32::MAX {
                    // Whole-value truthiness needs the value in one word.
                    if !sig_ok(sig) {
                        gate!("bare bail at bytecode.rs:15744");
                    }
                    note_read(
                        sig,
                        0,
                        signal_widths[sig],
                        true,
                        stored.contains(&(sig as u32)),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                } else {
                    if !sig_ok_slice(sig) || *bit >= signal_widths[sig] || *bit > u16::MAX as u32 {
                        gate!("bare bail at bytecode.rs:15752");
                    }
                    let narrow = signal_widths[sig] <= 64;
                    note_read(
                        sig,
                        *bit,
                        1,
                        narrow,
                        stored.contains(&(sig as u32)),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                }
                out.push(TsInsn::BrSigFalse {
                    sig: sig as u32,
                    bit: *bit,
                    t: *t,
                });
            }
            Insn::BranchIfFalse(c, t) => {
                narrow_reg!(rw, *c, "wide branch condition");
                out.push(TsInsn::BrFalse {
                    s: *c as u16,
                    t: *t,
                });
            }
            // Fused compare+branch: decompose to the exact unfused lowering,
            // reusing the embedded dead register as the compare scratch.
            Insn::CmpBranch(b_cmp_branch1) => {let (kind, a, b, tmp, t) = (&b_cmp_branch1.kind, &b_cmp_branch1.l, &b_cmp_branch1.r, &b_cmp_branch1.r#tmp, &b_cmp_branch1.target);
                let wa = narrow_reg!(rw, *a, "wide operand (cmpbranch)");
                let wb = narrow_reg!(rw, *b, "wide operand (cmpbranch)");
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg
                    && matches!(kind, CmpKind::Eq | CmpKind::CaseEq | CmpKind::Neq)
                    && wa != wb
                    && (if wa < wb { mn!(*a) } else { mn!(*b) })
                {
                    gate!("signed widening (cmpbranch)");
                }
                def!(rw, *tmp, 1);
                let (d, a, b) = (*tmp as u16, *a as u16, *b as u16);
                if both_sg && !matches!(kind, CmpKind::Eq | CmpKind::CaseEq | CmpKind::Neq) {
                    let k = match kind {
                        CmpKind::Lt => 0,
                        CmpKind::Leq => 1,
                        CmpKind::Gt => 2,
                        _ => 3,
                    };
                    out.push(TsInsn::CmpS {
                        d,
                        a,
                        b,
                        kind: k,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                    });
                    out.push(TsInsn::BrFalse { s: d, t: *t });
                    continue;
                }
                out.push(match kind {
                    CmpKind::Eq | CmpKind::CaseEq => TsInsn::Eq { d, a, b },
                    CmpKind::Neq => TsInsn::Neq { d, a, b },
                    CmpKind::Lt => TsInsn::Lt { d, a, b },
                    CmpKind::Leq => TsInsn::Leq { d, a, b },
                    CmpKind::Gt => TsInsn::Gt { d, a, b },
                    CmpKind::Geq => TsInsn::Geq { d, a, b },
                });
                out.push(TsInsn::BrFalse { s: d, t: *t });
            }
            Insn::BranchUnlessZero(s, t) => {
                narrow_reg!(rw, *s, "wide branch condition");
                // do-while back-edge: see `TsInsn::LoopPoll`.
                if (*t as usize) <= ins_i {
                    out.push(TsInsn::LoopPoll);
                }
                out.push(TsInsn::BrNz {
                    s: *s as u16,
                    t: *t,
                });
            }
            Insn::Jump(t) => {
                out.push(TsInsn::Jmp { t: *t });
            }
            Insn::CaseJump(src, cj) => {
                // The selector must live in the u64 register file: a wider
                // one is kept in the wide plane file, where `regs[s]` is not
                // its value at all.
                let sw = rw[*src as usize]?;
                if sw > 64 {
                    gate!("casejump sel >64b");
                }
                out.push(TsInsn::CaseJmp {
                    s: *src as u16,
                    cj: cj.clone(),
                });
            }
            Insn::CaseMaskJump(src, mj) => {
                has_wild_case = true;
                let sw = rw[*src as usize]?;
                if sw > 64 {
                    gate!("casemaskjump sel >64b");
                }
                if mj.lo + mj.width > 64 {
                    gate!("casemaskjump window >=64");
                }
                out.push(TsInsn::CaseMaskJmp {
                    s: *src as u16,
                    mj: Box::new(TsCaseMaskJmp {
                        mask: ts_mask(sw),
                        lo: mj.lo,
                        wmask: ts_mask(mj.width),
                        mj: mj.clone(),
                    }),
                });
            }
            Insn::ReduceOr(d, src) => {
                // Registers wider than 64 bits live in the WIDE plane file;
                // `regs[s]` for such a register is whatever the previous
                // block's evaluation left in that slot. Emitting the narrow
                // form regardless of width made `|wide_bus` evaluate from
                // stale garbage — on the C910 SoC that wedged the LSU after
                // exactly 250 retired instructions (the first `|128-bit`
                // control reduction on the store path).
                let sw = rw[*src as usize]?;
                def!(rw, *d, 1);
                out.push(if sw > 64 {
                    TsInsn::WRedOr {
                        d: *d as u16,
                        s: *src as u16,
                    }
                } else {
                    TsInsn::RedOr {
                        d: *d as u16,
                        s: *src as u16,
                    }
                });
            }
            Insn::ReduceAnd(d, src) => {
                let sw = rw[*src as usize]?;
                def!(rw, *d, 1);
                out.push(if sw > 64 {
                    TsInsn::WRedAnd {
                        d: *d as u16,
                        s: *src as u16,
                        w: sw as u16,
                    }
                } else {
                    TsInsn::RedAnd {
                        d: *d as u16,
                        s: *src as u16,
                        mask: ts_mask(sw),
                    }
                });
            }
            Insn::ReduceXor(d, src) => {
                let sw = narrow_reg!(rw, *src, "wide operand (redxor)");
                let _ = sw;
                def!(rw, *d, 1);
                out.push(TsInsn::RedXor {
                    d: *d as u16,
                    s: *src as u16,
                });
            }
            Insn::Mod(d, a, b) => {
                let (wa, wb) = (
                    narrow_reg!(rw, *a, "wide operand (mod)"),
                    narrow_reg!(rw, *b, "wide operand (mod)"),
                );
                let w = wa.max(wb);
                if sg[*a as usize] && sg[*b as usize] {
                    if wa == 0 || wb == 0 {
                        gate!("signed mod");
                    }
                    def!(rw, *d, w);
                    sg[*d as usize] = true;
                    out.push(TsInsn::DivS {
                        d: *d as u16,
                        a: *a as u16,
                        b: *b as u16,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                        rem: true,
                        mask: ts_mask(w),
                    });
                    continue;
                }
                def!(rw, *d, w);
                out.push(TsInsn::Mod {
                    d: *d as u16,
                    a: *a as u16,
                    b: *b as u16,
                    mask: ts_mask(w),
                });
            }
            // §11.4.3 integer division at max operand width. Two-state
            // operands are X-free so `b == 0` (the only all-X case) bails to
            // the 4-state VM; a non-zero divisor needs no x-plane merge.
            Insn::Div(d, a, b) => {
                let (wa, wb) = (
                    narrow_reg!(rw, *a, "wide operand (div)"),
                    narrow_reg!(rw, *b, "wide operand (div)"),
                );
                let w = wa.max(wb);
                if sg[*a as usize] && sg[*b as usize] {
                    if wa == 0 || wb == 0 {
                        gate!("signed div");
                    }
                    def!(rw, *d, w);
                    sg[*d as usize] = true;
                    out.push(TsInsn::DivS {
                        d: *d as u16,
                        a: *a as u16,
                        b: *b as u16,
                        sa: (64 - wa) as u8,
                        sb: (64 - wb) as u8,
                        rem: false,
                        mask: ts_mask(w),
                    });
                    continue;
                }
                if sg[*a as usize] && sg[*b as usize] && wa != wb
                    && (if wa < wb { mn!(*a) } else { mn!(*b) })
                {
                    gate!("signed widening (div)");
                }
                def!(rw, *d, w);
                out.push(TsInsn::Div {
                    d: *d as u16,
                    a: *a as u16,
                    b: *b as u16,
                    mask: ts_mask(w),
                });
            }
            // A signed tag on a narrow register: the LoadSignalSigned
            // treatment — an unsigned bit pattern marked in `sg`, which the
            // consumers that care (`mn!`) test. `int` loop counters produce
            // this on every iteration.
            Insn::SetSigned(r) => {
                let w = rw[*r as usize]?;
                if w > 64 {
                    gate!("wide signed");
                }
                // A folded x constant is never materialized; its flag
                // means nothing to the folded value.
                if xc[*r as usize].is_none() {
                    sg[*r as usize] = true;
                }
            }
            // Two-state registers hold no X/Z: nothing to drop there, but
            // emit `TsInsn::DropXz` so the x-plane executor (`tsx`) scrubs
            // any X/Z bits when running a block that contains a 2-state cast.
            Insn::DropXz(r) => {
                if let Some((v, x)) = xc[*r as usize].take() {
                    rc[*r as usize] = Some(v & !x);
                }
                if let Some((_, x)) = xfill[*r as usize].take() {
                    if x != 0 {
                        wfill[*r as usize] = Some(0);
                    }
                }
                if rw[*r as usize].is_some_and(|w| w <= 64) {
                    out.push(TsInsn::DropXz { r: *r as u16 });
                }
            }
            // Nor reals: real signals and real constants gate above.
            Insn::RealToInt(_) => {}
            // A copy with the Resize arm's narrow rules folded in.
            Insn::MoveResize(d, s, w) => {
                if xc_dead {
                    // Unreachable (after an abort): only the width matters.
                    def!(rw, *d, *w);
                    continue;
                }
                let cur = rw[*s as usize]?;
                if *w == 0 || *w > 64 || cur > 64 {
                    gate!("wide move-resize");
                }
                if xc[*s as usize].is_some() || wfill[*s as usize].is_some() {
                    gate!("x-const move-resize");
                }
                let widen_signed = *w > cur && mn!(*s);
                if widen_signed && cur == 0 {
                    gate!("signed widening (move-resize)");
                }
                let src_sg = sg[*s as usize];
                let src_rc = rc[*s as usize];
                let s16 = *s as u16;
                def!(rw, *d, *w);
                sg[*d as usize] = src_sg;
                if widen_signed {
                    // §11.8.2: a signed operand sign-extends to the wider
                    // width: shift its sign bit to bit 63, shift it back
                    // arithmetically, truncate.
                    scratch_used = true;
                    let sh = (64 - cur) as u64;
                    out.push(TsInsn::Const { d: s0, v: sh });
                    out.push(TsInsn::Shl {
                        d: s0 + 1,
                        a: s16,
                        b: s0,
                        w: 64,
                        mask: u64::MAX,
                    });
                    out.push(TsInsn::AShr {
                        d: *d as u16,
                        s: s0 + 1,
                        amt: s0,
                        w: 64,
                    });
                    out.push(TsInsn::Mask {
                        d: *d as u16,
                        mask: ts_mask(*w),
                    });
                    continue;
                }
                rc[*d as usize] = src_rc.map(|k| k & ts_mask(*w));
                out.push(TsInsn::Range {
                    d: *d as u16,
                    s: s16,
                    lo: 0,
                    mask: ts_mask(*w),
                });
            }
            // `sig[lo +: W]` with a run-time `lo`: the whole signal counts
            // as read, since the slice can land anywhere in it.
            Insn::LoadSignalRangeDyn(b_load_signal_range_dyn) => {let (d, sig, lo, w) = (&b_load_signal_range_dyn.dest, &b_load_signal_range_dyn.signal_id, &b_load_signal_range_dyn.lo_reg, &b_load_signal_range_dyn.width);
                let sig = *sig as usize;
                let Some(&sw) = signal_widths.get(sig) else {
                    gate!("dyn slice source oob");
                };
                if signal_real[sig] || *w == 0 || *w > 64 || sw > u16::MAX as u32 {
                    gate!("dyn slice source shape");
                }
                narrow_reg!(rw, *lo, "wide slice offset");
                let s32 = sig as u32;
                if sw > 64 {
                    if !sig_ok_wide(sig) {
                        gate!("dyn slice wide source");
                    }
                    let skip = !side_effects || stored.contains(&s32);
                    if let Some(e) = reads_wide.iter_mut().find(|(x, _)| *x == s32) {
                        e.1 &= skip;
                    } else {
                        reads_wide.push((s32, skip));
                    }
                } else {
                    if !sig_ok(sig) {
                        gate!("dyn slice source");
                    }
                    note_read(
                        sig,
                        0,
                        sw,
                        true,
                        stored.contains(&s32),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                }
                def!(rw, *d, *w);
                out.push(TsInsn::SigRangeDyn {
                    d: *d as u16,
                    sig: s32,
                    i: *lo as u16,
                    w: *w as u16,
                    sw,
                    mask: ts_mask(*w),
                });
            }
            // `sig[lo +: W] = v` / `<= v` with a run-time `lo`. The width is
            // static only in the compiler's own shapes: `hi == lo` (one
            // bit) or `hi` defined as `lo + K` immediately upstream.
            Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (sig, hi, lo, r) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); {
                let sig = *sig as usize;
                let Some(&sw) = signal_widths.get(sig) else {
                    gate!("dyn range dest oob");
                };
                if signal_real[sig] || sw > u16::MAX as u32 {
                    gate!("dyn range dest shape");
                }
                let w = if hi == lo {
                    1
                } else {
                    let mut k = None;
                    for j in (0..ins_i).rev() {
                        if bt_map[j + 1] {
                            break;
                        }
                        let ins = &insns[j];
                        if BytecodeCompiler::dest_reg(ins) == Some(*lo)
                            || BytecodeCompiler::in_place_reg(ins) == Some(*lo)
                        {
                            break;
                        }
                        if BytecodeCompiler::dest_reg(ins) == Some(*hi)
                            || BytecodeCompiler::in_place_reg(ins) == Some(*hi)
                        {
                            if let Insn::BinOpConst(bx) = ins {
                                if bx.kind == BinOpConstKind::Add
                                    && bx.src == *lo
                                    && !bx.val.is_signed
                                    && !bx.val.has_xz()
                                {
                                    k = bx.val.to_u64();
                                }
                            }
                            break;
                        }
                    }
                    match k {
                        Some(k) if k < 64 => k as u32 + 1,
                        _ => gate!("dyn range width"),
                    }
                };
                if xc[*r as usize].is_some() || wfill[*r as usize].is_some() {
                    gate!("x-const dyn range store");
                }
                let lw = narrow_reg!(rw, *lo, "wide range offset");
                let iw = if mn!(*lo) { lw as u8 } else { 0 };
                let cw = narrow_reg!(rw, *r, "wide store source");
                if cw < w && mn!(*r) {
                    gate!("signed widening (dyn range store)");
                }
                side_effects = true;
                let nba = matches!(insn, Insn::NbaAssignRangeDyn(..));
                if !nba {
                    stored.push(sig as u32);
                }
                let (sig, i, s, w16, mask) =
                    (sig as u32, *lo as u16, *r as u16, w as u16, ts_mask(w));
                out.push(if nba {
                    TsInsn::RangeStoreNbaDyn {
                        sig,
                        i,
                        s,
                        iw,
                        w: w16,
                        sw,
                        mask,
                    }
                } else {
                    TsInsn::RangeStoreDyn {
                        sig,
                        i,
                        s,
                        iw,
                        w: w16,
                        sw,
                        mask,
                    }
                });
            } }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (sig, hi, lo, r) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); {
                let sig = *sig as usize;
                let Some(&sw) = signal_widths.get(sig) else {
                    gate!("dyn range dest oob");
                };
                if signal_real[sig] || sw > u16::MAX as u32 {
                    gate!("dyn range dest shape");
                }
                let w = if hi == lo {
                    1
                } else {
                    let mut k = None;
                    for j in (0..ins_i).rev() {
                        if bt_map[j + 1] {
                            break;
                        }
                        let ins = &insns[j];
                        if BytecodeCompiler::dest_reg(ins) == Some(*lo)
                            || BytecodeCompiler::in_place_reg(ins) == Some(*lo)
                        {
                            break;
                        }
                        if BytecodeCompiler::dest_reg(ins) == Some(*hi)
                            || BytecodeCompiler::in_place_reg(ins) == Some(*hi)
                        {
                            if let Insn::BinOpConst(bx) = ins {
                                if bx.kind == BinOpConstKind::Add
                                    && bx.src == *lo
                                    && !bx.val.is_signed
                                    && !bx.val.has_xz()
                                {
                                    k = bx.val.to_u64();
                                }
                            }
                            break;
                        }
                    }
                    match k {
                        Some(k) if k < 64 => k as u32 + 1,
                        _ => gate!("dyn range width"),
                    }
                };
                if xc[*r as usize].is_some() || wfill[*r as usize].is_some() {
                    gate!("x-const dyn range store");
                }
                let lw = narrow_reg!(rw, *lo, "wide range offset");
                let iw = if mn!(*lo) { lw as u8 } else { 0 };
                let cw = narrow_reg!(rw, *r, "wide store source");
                if cw < w && mn!(*r) {
                    gate!("signed widening (dyn range store)");
                }
                side_effects = true;
                let nba = matches!(insn, Insn::NbaAssignRangeDyn(..));
                if !nba {
                    stored.push(sig as u32);
                }
                let (sig, i, s, w16, mask) =
                    (sig as u32, *lo as u16, *r as u16, w as u16, ts_mask(w));
                out.push(if nba {
                    TsInsn::RangeStoreNbaDyn {
                        sig,
                        i,
                        s,
                        iw,
                        w: w16,
                        sw,
                        mask,
                    }
                } else {
                    TsInsn::RangeStoreDyn {
                        sig,
                        i,
                        s,
                        iw,
                        w: w16,
                        sw,
                        mask,
                    }
                });
            } }
            Insn::NbaAssignBitDyn(sig, idx, r) => {
                let sig = *sig as usize;
                if sig >= signal_widths.len() || signal_real[sig] || signal_widths[sig] > 64 {
                    gate!("nba bit dest oob/real/wide");
                }
                narrow_reg!(rw, *idx, "wide bit index");
                narrow_reg!(rw, *r, "wide store source");
                side_effects = true;
                out.push(TsInsn::BitStoreNbaDyn {
                    sig: sig as u32,
                    i: *idx as u16,
                    s: *r as u16,
                    w: signal_widths[sig],
                });
            }
            Insn::BlockingAssignBitDyn(sig, idx, r) => {
                let sig = *sig as usize;
                if sig >= signal_widths.len() || signal_real[sig] {
                    gate!("dest oob/real");
                }
                // A >64-bit destination is fine: the executor sets one bit in
                // the wide planes (`ts_wide_bit_store`) instead of splicing
                // the inline word.
                narrow_reg!(rw, *idx, "wide bit index");
                narrow_reg!(rw, *r, "wide store source");
                side_effects = true;
                stored.push(sig as u32);
                out.push(TsInsn::BitStoreDyn {
                    sig: sig as u32,
                    i: *idx as u16,
                    s: *r as u16,
                    w: signal_widths[sig],
                });
            }
            Insn::BlockingAssignDelayed(..)
            | Insn::BlockingAssignDelayedReg(..)
            | Insn::BlockingAssignDelayedSliceReg(..) => {
                // The delayed scheduler must own the write (inertial
                // cancellation + transition selection); the two-state
                // lowering can only fold immediate X/Z fills, so bail to the
                // interpreter for the whole block.
                gate!("delayed blocking assign");
            }
            Insn::BlockingAssign(sig, r, w) => {
                let sig = *sig as usize;
                if let Some((v, _)) = xfill[*r as usize] {
                    if sig >= signal_widths.len()
                        || signal_widths[sig] != *w
                        || signal_real[sig]
                        || *w == 0
                    {
                        gate!("x-fill dest shape");
                    }
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::RangeFillXW {
                        sig: sig as u32,
                        hi: *w - 1,
                        lo: 0,
                        v,
                    });
                    continue;
                }
                if let Some(bit) = wfill[*r as usize] {
                    if sig >= signal_widths.len()
                        || signal_widths[sig] != *w
                        || signal_real[sig]
                        || *w == 0
                    {
                        gate!("fill dest shape");
                    }
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::RangeFillW {
                        sig: sig as u32,
                        hi: *w - 1,
                        lo: 0,
                        bit,
                    });
                    continue;
                }
                let cw = rw[*r as usize]?;
                if let Some((v, x)) = xc[*r as usize] {
                    // §10.4.1 with a folded constant source. Every lowered
                    // register is unsigned, so a narrow source zero-extends:
                    // masking to the narrower of the two widths IS the resize.
                    if sig >= signal_widths.len()
                        || signal_widths[sig] != *w
                        || signal_real[sig]
                        || *w > 64
                    {
                        gate!("x-const dest shape");
                    }
                    let m = ts_mask(cw.min(*w));
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::ConstStoreX {
                        sig: sig as u32,
                        v: v & m,
                        x: x & m,
                    });
                    continue;
                }
                // Same-width, non-real destination only: the 4-state slow
                // path's fit/resize semantics are not reproduced here.
                if sig >= signal_widths.len() || signal_widths[sig] != *w || signal_real[sig] {
                    gate!("bare bail at bytecode.rs:16076");
                }
                if *w > 64 {
                    // Wide store: register and destination agree exactly (a
                    // Resize precedes otherwise). Same-width signed targets
                    // are a plain bit-pattern copy (no sign-extension); the
                    // two-state bank stores raw bits and signedness only
                    // biases later signed ops (which gate themselves).
                    if *w > 512 || cw != *w {
                        gate!("bare bail at bytecode.rs:16082");
                    }
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::WStore {
                        sig: sig as u32,
                        s: *r as u16,
                    });
                } else {
                    if cw > 64 {
                        gate!("bare bail at bytecode.rs:16089");
                    }
                    if cw < *w && mn!(*r) {
                        gate!("signed widening (store)");
                    }
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::Store {
                        sig: sig as u32,
                        s: *r as u16,
                        mask: ts_mask(*w),
                    });
                }
            }
            Insn::NbaAssignConst(d) => {
                let NbaAssignConstData {
                    signal_id: sig,
                    val: k,
                    width: w,
                } = &**d;
                let sig = *sig as usize;
                if sig >= signal_widths.len() || signal_real[sig] || *w > 64 {
                    gate!("bare bail at bytecode.rs:16102");
                }
                let v = clean_const(k)?;
                side_effects = true;
                out.push(TsInsn::ConstStoreNba {
                    sig: sig as u32,
                    v: v & ts_mask(*w),
                    w: *w,
                });
            }
            Insn::BlockingAssignRange(b_blocking_assign_range1) => {let (sig, hi, lo, r) = (&b_blocking_assign_range1.signal_id, &b_blocking_assign_range1.hi, &b_blocking_assign_range1.lo, &b_blocking_assign_range1.value_reg);
                let sig = *sig as usize;
                if sig >= signal_widths.len() || signal_real[sig] {
                    gate!("dest oob/real");
                }
                if let Some((v, _)) = xfill[*r as usize] {
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if high >= signal_widths[sig] {
                        gate!("x-fill range past dest");
                    }
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::RangeFillXW {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        v,
                    });
                    continue;
                }
                if let Some(bit) = wfill[*r as usize] {
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if high >= signal_widths[sig] {
                        gate!("fill range past dest");
                    }
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::RangeFillW {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        bit,
                    });
                    continue;
                }
                let wide_dest = signal_widths[sig] > 64;
                if let Some((v, x)) = xc[*r as usize] {
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if high - low + 1 > 64 {
                        gate!("range span >64");
                    }
                    if !wide_dest && high >= 64 {
                        gate!("range top >=64");
                    }
                    if high >= signal_widths[sig] {
                        gate!("range top past dest");
                    }
                    let m = ts_mask(high - low + 1);
                    side_effects = true;
                    stored.push(sig as u32);
                    let px = Box::new(TsRangeStoreX {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        v: v & m,
                        x: x & m,
                    });
                    out.push(if wide_dest {
                        TsInsn::RangeStoreXW(px)
                    } else {
                        TsInsn::RangeStoreX(px)
                    });
                    continue;
                }
                let Some(cw) = rw[*r as usize] else {
                    gate!("src reg width unknown");
                };
                let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                let w = high - low + 1;
                if cw > 64 && cw <= 512 && w == cw && wide_dest && high < signal_widths[sig] {
                    side_effects = true;
                    stored.push(sig as u32);
                    out.push(TsInsn::WRangeStore {
                        sig: sig as u32,
                        lo: low,
                        s: *r as u16,
                        w,
                    });
                    continue;
                }
                if cw > 64 || w > 64 {
                    gate!("src reg >64b");
                }
                if cw < w && mn!(*r) {
                    gate!("signed widening (range store)");
                }
                if !wide_dest && high >= 64 {
                    gate!("range top >=64");
                }
                if high >= signal_widths[sig] {
                    gate!("range top past dest");
                }
                side_effects = true;
                stored.push(sig as u32);
                out.push(if wide_dest {
                    TsInsn::RangeStoreW {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        s: *r as u16,
                        mask: ts_mask(w),
                    }
                } else {
                    TsInsn::RangeStore {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        s: *r as u16,
                        mask: ts_mask(w),
                    }
                });
            }
            Insn::NbaAssignRange(b_nba_assign_range) => {let (sig, hi, lo, r) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg);
                let sig = *sig as usize;
                if sig >= signal_widths.len() || signal_real[sig] {
                    gate!("nba range dest oob/real");
                }
                // The range stores below carry only the value plane, so an
                // x or z constant would land as 0 (§10.4.2, §11.5.1); the
                // four-state VM stores its x and z bits.
                if xc[*r as usize].is_some() {
                    gate!("x-const nba range store");
                }
                if let Some(bit) = wfill[*r as usize] {
                    let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                    if high >= signal_widths[sig] {
                        gate!("fill range past dest");
                    }
                    side_effects = true;
                    out.push(TsInsn::RangeFillNbaW {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        bit,
                    });
                    continue;
                }
                let Some(cw) = rw[*r as usize] else {
                    gate!("untracked source (nba range store)");
                };
                let (low, high) = if hi >= lo { (*lo, *hi) } else { (*hi, *lo) };
                let w = high - low + 1;
                if signal_widths[sig] > 64 {
                    // Wide destination: a ≤64-bit window spliced into the
                    // pending value (the id_dp pipeline registers on c906).
                    if cw > 64 && cw <= 512 && w == cw && high < signal_widths[sig] {
                        side_effects = true;
                        out.push(TsInsn::WRangeStoreNba {
                            sig: sig as u32,
                            lo: low,
                            s: *r as u16,
                            w,
                        });
                        continue;
                    }
                    if cw > 64 || w > 64 || high >= signal_widths[sig] {
                        gate!("wide nba range shape");
                    }
                    if cw < w && mn!(*r) {
                        gate!("signed widening (nba range store)");
                    }
                    side_effects = true;
                    out.push(TsInsn::RangeStoreNbaW {
                        sig: sig as u32,
                        hi: high,
                        lo: low,
                        s: *r as u16,
                        mask: ts_mask(w),
                    });
                    continue;
                }
                if cw > 64 || high >= 64 {
                    gate!("wide source (nba range store)");
                }
                if cw < w && mn!(*r) {
                    gate!("signed widening (nba range store)");
                }
                side_effects = true;
                out.push(TsInsn::RangeStoreNba {
                    sig: sig as u32,
                    hi: high,
                    lo: low,
                    s: *r as u16,
                    mask: ts_mask(w),
                });
            }
            Insn::NbaAssign(sig, r, w) => {
                let sig = *sig as usize;
                if sig >= signal_widths.len() || signal_real[sig] {
                    gate!("nba dest oob/real");
                }
                if let Some((v, _)) = xfill[*r as usize] {
                    if signal_widths[sig] != *w || *w == 0 {
                        gate!("x-fill nba dest shape");
                    }
                    side_effects = true;
                    out.push(TsInsn::RangeFillNbaXW {
                        sig: sig as u32,
                        hi: *w - 1,
                        lo: 0,
                        v,
                    });
                    continue;
                }
                if let Some(bit) = wfill[*r as usize] {
                    if signal_widths[sig] != *w || *w == 0 {
                        gate!("fill dest shape");
                    }
                    side_effects = true;
                    out.push(TsInsn::RangeFillNbaW {
                        sig: sig as u32,
                        hi: *w - 1,
                        lo: 0,
                        bit,
                    });
                    continue;
                }
                let Some(cw) = rw[*r as usize] else {
                    gate!("untracked source (nba)");
                };
                if let Some((v, x)) = xc[*r as usize] {
                    if signal_widths[sig] != *w || *w == 0 || *w > 64 {
                        gate!("x-const nba dest shape");
                    }
                    let m = ts_mask(cw.min(*w));
                    side_effects = true;
                    out.push(TsInsn::ConstStoreNbaX(Box::new(TsRangeStoreX {
                        sig: sig as u32,
                        hi: *w - 1,
                        lo: 0,
                        v: v & m,
                        x: x & m,
                    })));
                    continue;
                }
                if *w > 64 {
                    if *w > 512 || cw != *w || signal_signed[sig] {
                        gate!("wide nba dest shape");
                    }
                    side_effects = true;
                    out.push(TsInsn::WStoreNba {
                        sig: sig as u32,
                        s: *r as u16,
                        w: *w,
                    });
                } else {
                    if cw > 64 {
                        gate!("bare bail at bytecode.rs:16281");
                    }
                    if cw < *w && mn!(*r) {
                        gate!("signed widening (nba store)");
                    }
                    side_effects = true;
                    out.push(TsInsn::StoreNba {
                        sig: sig as u32,
                        s: *r as u16,
                        w: *w,
                        mask: ts_mask(*w),
                    });
                }
            }
            Insn::LoadArrayElem(b_load_array_elem1) => {let (d, array, idx_reg) = (&b_load_array_elem1.dest, &b_load_array_elem1.array, &b_load_array_elem1.index_reg);
                // Every element shares the first one's shape. Wide elements
                // (65..=512 bits) load into the wide bank; narrow signed
                // elements (<= 64 bits) are tagged in `sg`; wide signed and
                // real elements stay on the four-state VM.
                let Some((first, lo, hi, ew, elem_signed)) = array_info(array) else {
                    gate!("array elements real/empty");
                };
                if elem_signed && ew > 64 {
                    gate!("array elements signed");
                }
                if ew > 512 {
                    gate!("array elements >512b");
                }
                let wide = ew > 64;
                let _ = side_effects;
                // A constant, in-range index names one element: that is a
                // plain signal load with the ordinary x-read contract, not an
                // abortable element read — so it stays admissible after a
                // store (`q <= mem[3][7:0]` behind a reset arm was 256 of
                // the c906 edge bails). Packed-arena ids stay on ElemLoad.
                if first < signal_widths.len()
                    && let Some(k) = rc[*idx_reg as usize]
                {
                    let ki = k as i64;
                    if ki < lo || ki > hi {
                        gate!("const element out of range");
                    }
                    let eid = first + (ki - lo) as usize;
                    if eid >= signal_widths.len()
                        || signal_widths[eid] != ew
                        || signal_signed[eid] != elem_signed
                        || signal_real[eid]
                    {
                        gate!("const element shape");
                    }
                    def!(rw, *d, ew);
                    sg[*d as usize] = elem_signed;
                    if wide {
                        let skip = !side_effects || stored.contains(&(eid as u32));
                        let s32 = eid as u32;
                        if let Some(e) = reads_wide.iter_mut().find(|(x, _)| *x == s32) {
                            e.1 &= skip;
                        } else {
                            reads_wide.push((s32, skip));
                        }
                        out.push(TsInsn::WLoadSig {
                            d: *d as u16,
                            sig: s32,
                        });
                    } else {
                        note_read(
                            eid,
                            0,
                            ew,
                            true,
                            stored.contains(&(eid as u32)),
                            &mut reads_whole,
                            &mut reads_slice,
                        );
                        out.push(TsInsn::LoadSig {
                            d: *d as u16,
                            sig: eid as u32,
                        });
                    }
                    continue;
                }
                // Abortable (X/out-of-range element read). Admissible after
                // side effects too: `ts_raw_hazard` proved the four-state
                // re-run reproduces every store made before the abort.
                narrow_reg!(rw, *idx_reg, "wide array index");
                def!(rw, *d, ew);
                sg[*d as usize] = elem_signed;
                let op = Box::new(TsElemOp {
                    first,
                    lo,
                    hi,
                    idx: *idx_reg as u16,
                    s: *d as u16,
                    w: ew,
                    mask: 0,
                    two_state: array.elem_two_state(),
                    journal: false,
                });
                out.push(if wide {
                    TsInsn::WElemLoad(op)
                } else {
                    TsInsn::ElemLoad(op)
                });
            }
            Insn::NbaAssignArray(d) => {
                let NbaAssignArrayData {
                    array,
                    index_reg: idx_reg,
                    value_reg: val_reg,
                    width: w,
                } = &**d;
                let (first, lo, hi, ew, elem_signed) = array_info(array)?;
                let vw = rw[*val_reg as usize]?;
                if ew != *w {
                    gate!("bare bail at bytecode.rs:16339");
                }
                if *w > 64 {
                    if *w > 512 || vw != *w || elem_signed {
                        gate!("wide array store shape");
                    }
                    side_effects = true;
                    if first < signal_widths.len()
                        && let Some(k) = rc[*idx_reg as usize]
                    {
                        let ki = k as i64;
                        if ki >= lo && ki <= hi {
                            let eid = first + (ki - lo) as usize;
                            out.push(TsInsn::WStoreNba {
                                sig: eid as u32,
                                s: *val_reg as u16,
                                w: *w,
                            });
                        }
                    } else {
                        narrow_reg!(rw, *idx_reg, "wide array index");
                        out.push(TsInsn::WElemStoreNba(Box::new(TsElemOp {
                            first,
                            lo,
                            hi,
                            idx: *idx_reg as u16,
                            s: *val_reg as u16,
                            w: *w,
                            mask: 0,
                            two_state: false,
                            journal: false,
                        })));
                    }
                    continue;
                }
                if vw > 64 {
                    gate!("wide store source");
                }
                if vw < *w && mn!(*val_reg) {
                    gate!("signed widening (array store)");
                }
                side_effects = true;
                if first < signal_widths.len()
                    && let Some(k) = rc[*idx_reg as usize]
                {
                    // Const index folds to a static element target (an
                    // out-of-range constant mirrors the silent 4-state drop
                    // by emitting nothing).
                    let ki = k as i64;
                    if ki >= lo && ki <= hi {
                        let eid = first + (ki - lo) as usize;
                        out.push(TsInsn::StoreNba {
                            sig: eid as u32,
                            s: *val_reg as u16,
                            w: *w,
                            mask: ts_mask(*w),
                        });
                    }
                } else {
                    narrow_reg!(rw, *idx_reg, "wide array index");
                    out.push(TsInsn::ElemStoreNba(Box::new(TsElemOp {
                        first,
                        lo,
                        hi,
                        idx: *idx_reg as u16,
                        s: *val_reg as u16,
                        w: *w,
                        mask: ts_mask(*w),
                        two_state: false,
                        journal: false,
                    })));
                }
            }
            Insn::BlockingAssignArray(d) => {
                let BlockingAssignArrayData {
                    array,
                    index_reg: idx_reg,
                    value_reg: val_reg,
                    width: w,
                } = &**d;
                let (first, lo, hi, ew, elem_signed) = array_info(array)?;
                let vw = rw[*val_reg as usize]?;
                if ew != *w {
                    gate!("bare bail at bytecode.rs:16376");
                }
                if *w > 64 {
                    if *w > 512 || vw != *w || elem_signed || journal_now {
                        gate!("wide array store shape");
                    }
                    side_effects = true;
                    if first < signal_widths.len()
                        && let Some(k) = rc[*idx_reg as usize]
                    {
                        let ki = k as i64;
                        if ki >= lo && ki <= hi {
                            let eid = first + (ki - lo) as usize;
                            out.push(TsInsn::WStore {
                                sig: eid as u32,
                                s: *val_reg as u16,
                            });
                        }
                    } else {
                        narrow_reg!(rw, *idx_reg, "wide array index");
                        out.push(TsInsn::WElemStore(Box::new(TsElemOp {
                            first,
                            lo,
                            hi,
                            idx: *idx_reg as u16,
                            s: *val_reg as u16,
                            w: *w,
                            mask: 0,
                            two_state: false,
                            journal: false,
                        })));
                    }
                    continue;
                }
                if vw > 64 {
                    gate!("wide store source");
                }
                let _ = array_span;
                if vw < *w && mn!(*val_reg) {
                    gate!("signed widening (array store)");
                }
                side_effects = true;
                if first < signal_widths.len()
                    && let Some(k) = rc[*idx_reg as usize]
                {
                    let ki = k as i64;
                    if ki >= lo && ki <= hi {
                        let eid = first + (ki - lo) as usize;
                        if journal_now {
                            out.push(TsInsn::SaveSig { sig: eid as u32 });
                        }
                        out.push(TsInsn::Store {
                            sig: eid as u32,
                            s: *val_reg as u16,
                            mask: ts_mask(*w),
                        });
                    }
                } else {
                    narrow_reg!(rw, *idx_reg, "wide array index");
                    out.push(TsInsn::ElemStore(Box::new(TsElemOp {
                        first,
                        lo,
                        hi,
                        idx: *idx_reg as u16,
                        s: *val_reg as u16,
                        w: *w,
                        mask: ts_mask(*w),
                        two_state: false,
                        journal: journal_now,
                    })));
                }
            }
            Insn::NbaAssignArrayRead(d) => {
                let NbaAssignArrayReadData {
                    dst_sig: dst,
                    array,
                    idx_sig,
                    width: w,
                } = &**d;
                let isig = *idx_sig as usize;
                let d = *dst as usize;
                if !sig_ok(isig) || d >= signal_widths.len() || signal_real[d] {
                    gate!("nba array read shape");
                }
                let Some((first, lo, hi, ew, elem_signed)) = array_info(array) else {
                    gate!("array elements signed/real");
                };
                if elem_signed && ew > 64 {
                    gate!("array elements signed/real");
                }
                if ew > 64 {
                    // Wide element: queue the element Value itself.
                    if *w != ew || signal_widths[d] != ew {
                        gate!("wide nba array read shape");
                    }
                    note_read(
                        isig,
                        0,
                        signal_widths[isig],
                        true,
                        stored.contains(&(isig as u32)),
                        &mut reads_whole,
                        &mut reads_slice,
                    );
                    side_effects = true;
                    out.push(TsInsn::WNbaFromElem(Box::new(TsNbaFromElem {
                        dst: *dst,
                        first,
                        lo,
                        hi,
                        idx_sig: isig as u32,
                        w: *w,
                        two_state: array.elem_two_state(),
                    })));
                    continue;
                }
                if *w > 64 {
                    gate!("nba array read width");
                }
                // Historically the read was ABORTABLE (X index, X data,
                // out-of-range), so it had to precede every side effect: a
                // mid-block bail replays the block 4-state, and queued NBAs
                // would double-apply. Two of the three abort sources are now
                // gone — X element DATA is queued as a 4-state Value (the NBA
                // queue holds Values; see the executor), and an X INDEX is
                // impossible when the guard covers `isig`. When the array
                // also spans the index's whole range (RAM with power-of-two
                // depth: lo == 0, hi >= 2^idx_w - 1), out-of-range is
                // statically impossible too — the read is then NON-abortable
                // and may follow side effects. Anything else keeps the old
                // ordering rule. c906: 536 edge blocks bailed here.
                let idx_w = signal_widths[isig];
                let statically_in_range = lo <= 0
                    && idx_w < 63
                    && hi >= (1i64 << idx_w) - 1
                    && !stored.contains(&(isig as u32));
                let _ = statically_in_range;
                if false {
                    gate!("bare bail at bytecode.rs:16435");
                }
                note_read(
                    isig,
                    0,
                    signal_widths[isig],
                    true,
                    stored.contains(&(isig as u32)),
                    &mut reads_whole,
                    &mut reads_slice,
                );
                side_effects = true;
                out.push(TsInsn::NbaFromElem(Box::new(TsNbaFromElem {
                    dst: *dst,
                    first,
                    lo,
                    hi,
                    idx_sig: isig as u32,
                    w: *w,
                    two_state: array.elem_two_state(),
                })));
            }
            Insn::Mul(d, a, b) => {
                let (wa, wb) = (rw[*a as usize]?, rw[*b as usize]?);
                if wa > 64 || wb > 64 {
                    gate!("bare bail at bytecode.rs:16451");
                }
                let w = wa.max(wb);
                let both_sg = sg[*a as usize] && sg[*b as usize];
                if both_sg && wa != wb && (if wa < wb { mn!(*a) } else { mn!(*b) }) {
                    gate!("signed widening (mul)");
                }
                def!(rw, *d, w);
                sg[*d as usize] = both_sg;
                if let (Some(ka), Some(kb)) = (rc[*a as usize], rc[*b as usize]) {
                    // Both operands are known constants (a genvar expression
                    // the compiler left unfolded): fold at lower time.
                    let v = ka.wrapping_mul(kb) & ts_mask(w);
                    rc[*d as usize] = Some(v);
                    out.push(TsInsn::Const { d: *d as u16, v });
                } else {
                    out.push(TsInsn::Mul {
                        d: *d as u16,
                        a: *a as u16,
                        b: *b as u16,
                        mask: ts_mask(w),
                    });
                }
            }
            Insn::Pow(d, a, b) => {
                // §11.8.1 Table 11-21/§11.4.3: the result takes the BASE's
                // width and signedness; the exponent is self-determined.
                // Only fold the constant-exponent, narrow case here; a
                // variable or wide exponent keeps the (correct) 4-state Pow
                // path via the gate below.
                let wa = rw[*a as usize]?;
                let wb = rw[*b as usize]?;
                if wa > 64 || wb > 64 {
                    gate!("power wide operand");
                }
                let (Some(ka), Some(kb)) = (rc[*a as usize], rc[*b as usize]) else {
                    gate!("power dynamic exponent");
                };
                let mut base = Value::from_u64(ka, wa);
                base.is_signed = sg[*a as usize];
                let mut expo = Value::from_u64(kb, wb);
                expo.is_signed = sg[*b as usize];
                let r = base.power(&expo);
                // §11.4.3 Table 11-4: `0 ** negative` has an all-x IEEE result
                // (e.g. `0 ** -1`). A 2-state Const cannot represent it;
                // to_u64() would x/z-mask it to `v: 0`. Keep the block on the
                // 4-state Pow path so the case stays correct.
                if r.has_xz() {
                    gate!("power x/z result");
                }
                def!(rw, *d, wa);
                sg[*d as usize] = sg[*a as usize];
                let v = r.to_u64().unwrap_or(0) & ts_mask(wa);
                rc[*d as usize] = Some(v);
                out.push(TsInsn::Const { d: *d as u16, v });
            }
            Insn::Replicate(d, src, n) => {
                let sw = rw[*src as usize]?;
                let n = *n;
                if n > 128 && sw == 1 && xc[*src as usize].is_none() {
                    if let Some(k) = rc[*src as usize] {
                        if k <= 1 {
                            def!(rw, *d, 1);
                            rw[*d as usize] = None;
                            wfill[*d as usize] = Some(k as u8);
                            continue;
                        }
                    }
                }
                if n == 0 || sw > 64 || n > 512 {
                    gate!("bare bail at bytecode.rs:16489");
                }
                let total = sw.saturating_mul(n);
                if let Some((v, x)) = xc[*src as usize] {
                    if total > 64 {
                        if sw != 1 || x & 1 == 0 {
                            gate!("x-const repl >64b");
                        }
                        def!(rw, *d, 1);
                        rw[*d as usize] = None;
                        xfill[*d as usize] = Some(((v & 1) as u8, 1));
                        continue;
                    }
                    let (mut rv, mut rx) = (0u64, 0u64);
                    for i in 0..n {
                        rv |= v << (i * sw);
                        rx |= x << (i * sw);
                    }
                    def!(rw, *d, total);
                    xc[*d as usize] = Some((rv, rx));
                    xc_live.push(*d);
                    continue;
                }
                if total == 0 || total > 512 {
                    gate!("concat total >512b");
                }
                def!(rw, *d, total);
                out.push(if total > 64 {
                    TsInsn::WRepl {
                        d: *d as u16,
                        s: *src as u16,
                        w: sw as u8,
                        count: n as u16,
                    }
                } else {
                    TsInsn::Repl {
                        d: *d as u16,
                        s: *src as u16,
                        w: sw as u8,
                        count: n as u8,
                    }
                });
            }
            Insn::StmtFallback(payload) => {
                // Run by the interpreter in place; its reads and writes go
                // through the four-state paths, so nothing here needs the
                // register model to know about it — unless it carries
                // register-backed locals, which live in the 4-state file.
                if !payload.2.is_empty() {
                    // A report on an error path (`$error` with the
                    // values of locals) leaves the run to the four-state
                    // re-run, when it is reached at all; any other
                    // statement keeps the block off the executors.
                    if !ts_is_report(&payload.0) {
                        gate!("fallback carries locals");
                    }
                    report_abort = true;
                    out.push(TsInsn::Abort);
                    continue;
                }
                side_effects = true;
                out.push(TsInsn::Fallback(payload.0.clone()));
            }
            // A task called for its effects (`t();`, the value unused) with
            // no register-backed locals: run in place like a statement
            // fallback.
            Insn::EvalExprFallback(b)
                if b.fallback.2.is_empty()
                    && matches!(b.fallback.0.kind, ExprKind::Call(..))
                    && !insns
                        .iter()
                        .any(|i| BytecodeCompiler::insn_reads_reg(i, b.dest)) =>
            {
                side_effects = true;
                let e = (*b.fallback.0).clone();
                let sp = e.span;
                out.push(TsInsn::Fallback(std::sync::Arc::new(
                    crate::ast::stmt::Statement::new(crate::ast::stmt::StatementKind::Expr(e), sp),
                )));
            }
            Insn::AssertImm(_, data) => {
                // #1920: the site tally and the failure report are
                // interpreter state, so the two-state executor re-runs the
                // statement exactly like a StmtFallback — wrapped in the
                // named-block chain, the same statement a fallback would
                // have carried (see `push_stmt_fallback`), so its report
                // names the same scope and the wrap label is lent again.
                // A predicate that reads register-backed locals cannot be
                // re-run (the interpreter would not see them), so its block
                // gates out of the lowering — the same rule a
                // locals-carrying fallback follows above.
                if data.reads_local_regs {
                    gate!("assertion reads local regs");
                }
                side_effects = true;
                let mut body = (*data.stmt).clone();
                for n in data.scope.iter().rev() {
                    let sp = body.span;
                    body = crate::ast::stmt::Statement::new(
                        crate::ast::stmt::StatementKind::SeqBlock {
                            name: Some(crate::ast::Identifier {
                                name: n.to_string(),
                                span: sp,
                            }),
                            stmts: vec![body].into(),
                        },
                        sp,
                    );
                }
                out.push(TsInsn::Fallback(std::sync::Arc::new(body)));
            }
            Insn::InitLocalColl(payload) => {
                // Declares empty local collection storage; its writes go
                // through the interpreter's signal paths.
                side_effects = true;
                out.push(TsInsn::Fallback(payload.0.clone()));
            }
            // A bail takes the report back, so neither is a side effect.
            Insn::QualViolation(d) => out.push(TsInsn::QualViolation(d.clone())),
            Insn::QualCheck(d) => {
                for &r in &d.regs {
                    narrow_reg!(rw, r, "wide qual check reg");
                }
                out.push(TsInsn::QualCheck(d.clone()));
            }
            // The executors note each count on the save list, so a bail takes
            // it back before the four-state re-run counts again.
            Insn::CovHit(c) => out.push(TsInsn::CovHit(*c)),
            // §9.4.5, §10.4.2: `lhs <= #(d) rhs`, scheduled out of line by
            // the VM's own call (`exec_compiled_delayed_nba`) on the values
            // the VM would hold: the registers' bits at their static width
            // and signedness. Before this, the instruction kept the whole
            // block on the four-state VM.
            Insn::NbaAssignDelayedReg(dn) => {
                if dn.signal_id as usize >= signal_widths.len() {
                    gate!("delayed nba dest oob");
                }
                let shape = |r: RegId| -> Option<(u16, u32, bool, bool)> {
                    let ru = r as usize;
                    let w = rw[ru]?;
                    if w == 0 || w > 64 || xc[ru].is_some() {
                        return None;
                    }
                    Some((r as u16, w, sg[ru], false))
                };
                let (Some(val), Some(delay)) = (shape(dn.value_reg), shape(dn.delay_reg)) else {
                    gate!("delayed nba operand shape");
                };
                side_effects = true;
                out.push(TsInsn::DelayNba(Box::new(TsDelayNba {
                    data: (**dn).clone(),
                    val,
                    delay,
                    strict: false,
                })));
            }
            _ => return None,
        }
    }
    idx_map.push(out.len() as u32);
    for &(pc, ix) in wait_resume_fix.iter() {
        if (pc as usize) < idx_map.len() {
            idx_map[pc as usize] = ix;
        }
    }
    // §21.2: output cannot be rolled back when a later X/Z read makes
    // the VM retry the block. Probe those inputs before the first effect.
    // LoadSig already performs that check in each two-state executor.
    // A wait resumes at a different entry, and dynamic reads have no
    // fixed signal to probe. Keep those cases on the four-state path.
    if let Some(first) = out.iter().position(|op| matches!(op, TsInsn::Fallback(..))) {
        let start = if back_branch { 0 } else { first + 1 };
        let mut probes = Vec::new();
        for op in &out[start..] {
            match op {
                TsInsn::Fallback(..) | TsInsn::CovHit(..) | TsInsn::RealTime { .. }
                | TsInsn::TimeInt { .. } | TsInsn::DelayNba(..) => continue,
                TsInsn::Abort => gate!("abort after a fallback"),
                _ => {}
            }
            let Some((reads, _)) = ts_read_masks(std::slice::from_ref(op), signal_widths) else {
                gate!("unbounded read after a fallback");
            };
            for (sig, _) in reads {
                if signal_real.get(sig as usize) == Some(&true) {
                    continue;
                }
                if has_wait || !sig_ok(sig as usize) {
                    gate!("unprobed read after a fallback");
                }
                probes.push(sig);
            }
        }
        if !probes.is_empty() {
            probes.sort_unstable();
            probes.dedup();
            scratch_used = true;
            for ix in &mut idx_map {
                *ix += probes.len() as u32;
            }
            out.splice(0..0, probes.into_iter().map(|sig| TsInsn::LoadSig { d: s0, sig }));
        }
    }
    // Fixup: branch targets were recorded as 4-state indices.
    for insn in out.iter_mut() {
        match insn {
            TsInsn::BrSigFalse { t, .. }
            | TsInsn::BrFalse { t, .. }
            | TsInsn::BrNz { t, .. }
            | TsInsn::Jmp { t } => {
                let old = *t as usize;
                if old >= idx_map.len() {
                    gate!("bare bail at bytecode.rs:16557");
                }
                *t = idx_map[old];
            }
            TsInsn::CaseMaskJmp { mj, .. } => {
                // `xz_path` is unreachable on X-free registers but is still
                // remapped: leaving a 4-state index in a lowered stream would
                // be a live landmine if the invariant ever weakened.
                let mj = &mut mj.mj;
                for t in mj.table.iter_mut().chain(std::iter::once(&mut mj.xz_path)) {
                    let old = *t as usize;
                    if old >= idx_map.len() {
                        gate!("bare bail at bytecode.rs:16569");
                    }
                    *t = idx_map[old];
                }
            }
            TsInsn::CaseJmp { cj, .. } => {
                for t in cj.table.iter_mut().chain(std::iter::once(&mut cj.default)) {
                    let old = *t as usize;
                    if old >= idx_map.len() {
                        gate!("bare bail at bytecode.rs:16578");
                    }
                    *t = idx_map[old];
                }
            }
            _ => {}
        }
    }
    // Process-FSM streams carry register snapshots for VM re-runs at wait
    // points (`wait_regs`), which know widths and signedness but not reals.
    if any_real && has_wait {
        gate!("real registers across a wait");
    }
    // §9.4.5: the executors make a run's delayed NBAs when it completes
    // (a bail drops them; the four-state re-run makes them), so nothing
    // after the first one in the stream may use the NBA queue. A loop
    // running one several times records them in order.
    // Only what a delayed NBA can reach counts: `if (d > 0) v <= #d x;
    // else v <= x;` queues on the other path.
    if out.iter().any(|i| matches!(i, TsInsn::DelayNba(..))) {
        let n = out.len();
        let mut seen = vec![false; n + 1];
        let mut work: Vec<usize> = Vec::new();
        let mut strict = vec![false; n];
        for start in 0..n {
            if !matches!(out[start], TsInsn::DelayNba(..)) {
                continue;
            }
            seen.iter_mut().for_each(|x| *x = false);
            work.push(start + 1);
            while let Some(i) = work.pop() {
                if i >= n || seen[i] {
                    continue;
                }
                seen[i] = true;
                if ts_insn_queues_nba(&out[i]) {
                    // A plain NBA: the delayed one aborts the run at a zero
                    // delay. An AST fallback or a wait may use the queue in
                    // ways this cannot see.
                    if matches!(
                        out[i],
                        TsInsn::Fallback(..) | TsInsn::WaitEdge { .. } | TsInsn::WaitDelayRaw { .. }
                    ) {
                        gate!("nba queue use after a delayed nba");
                    }
                    strict[start] = true;
                }
                work.extend(ts_successors(&out[i], i));
            }
        }
        for (i, ins) in out.iter_mut().enumerate() {
            if let TsInsn::DelayNba(p) = ins {
                p.strict = strict[i];
            }
        }
    }
    // A block that stores nothing is useless to run in 2-state.
    //
    // This list must name EVERY store opcode. It did not: the partial-range
    // and constant NBA stores were absent, so a block whose only side effect
    // was a range store lowered perfectly and was then discarded here as
    // "stores nothing". On the C906 SoC that silently rejected 176.4M
    // interpreter evaluations — 58.4% of all of them — in blocks of exactly
    // the shape `LoadSignalRange(r, wide, 127, 64); BlockingAssignRange(dst,
    // 63, 0, r)` (wide-bus word shuffles). Found by labelling the arm's own
    // gates and seeing that NONE of them fired: the bail was here, after the
    // instruction loop, with the stamp merely naming the last instruction
    // entered.
    if !out.iter().any(|i| {
        matches!(
            i,
            TsInsn::Store { .. }
                | TsInsn::StoreNba { .. }
                | TsInsn::ConstStoreNba { .. }
                | TsInsn::RangeStore { .. }
                | TsInsn::RangeStoreNba { .. }
                | TsInsn::BitStoreDyn { .. }
                | TsInsn::BitStoreNbaDyn { .. }
                | TsInsn::RangeStoreDyn { .. }
                | TsInsn::RangeStoreNbaDyn { .. }
                | TsInsn::RangeFillXW { .. }
                | TsInsn::RangeFillNbaXW { .. }
                | TsInsn::ConstStoreX { .. }
                | TsInsn::ConstStoreNbaX(..)
                | TsInsn::RangeStoreX(..)
                | TsInsn::RangeStoreW { .. }
                | TsInsn::RangeStoreNbaW { .. }
                | TsInsn::RangeFillW { .. }
                | TsInsn::RangeFillNbaW { .. }
                | TsInsn::WRangeStore { .. }
                | TsInsn::WRangeStoreNba { .. }
                | TsInsn::LogOrStore { .. }
                | TsInsn::OrRangeStore { .. }
                | TsInsn::RangeStoreXW(..)
                | TsInsn::ElemStore { .. }
                | TsInsn::ElemStoreNba { .. }
                | TsInsn::WElemStore { .. }
                | TsInsn::WElemStoreNba { .. }
                | TsInsn::ElemStoreNbaFromSig { .. }
                | TsInsn::NbaFromElem { .. }
                | TsInsn::WNbaFromElem { .. }
                | TsInsn::WStore { .. }
                | TsInsn::WStoreNba { .. }
                | TsInsn::FStore { .. }
                | TsInsn::FStoreNba { .. }
                | TsInsn::FElemStore(..)
                | TsInsn::DelayNba(..)
        )
    }) {
        gate!("bare bail at bytecode.rs:16633");
    }
    // 512-bit wide class, on by default (XEZIM_TS_WIDE512=0 disables). It
    // was opt-in while admitting the c906 vector-unit buses cost +5.4%:
    // entries that x-bailed on every evaluation and never demoted. Those now
    // sleep (see the executor's x-bail backoff), and with wide hazard saves,
    // wide selects and x-fill stores lowering as well the class measures
    // c906 memcpy -1.2% and C910 memcpy -2.5%, outputs identical.
    static WIDE512: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let wide512 =
        *WIDE512.get_or_init(|| std::env::var("XEZIM_TS_WIDE512").ok().as_deref() != Some("0"));
    if max_wide > 128 && !wide512 {
        gate!("bare bail at bytecode.rs:16643");
    }
    let has_wide = out.iter().any(|i| {
        matches!(
            i,
            TsInsn::WLoadSig { .. }
                | TsInsn::WRangeStore { .. }
                | TsInsn::WRangeStoreNba { .. }
                | TsInsn::WRedOr { .. }
                | TsInsn::WRedAnd { .. }
                | TsInsn::WConst { .. }
                | TsInsn::WXor { .. }
                | TsInsn::WAnd { .. }
                | TsInsn::WOr { .. }
                | TsInsn::WSel { .. }
                | TsInsn::WElemLoad(..)
                | TsInsn::WElemStore(..)
                | TsInsn::WElemStoreNba(..)
                | TsInsn::WNot { .. }
                | TsInsn::WRange { .. }
                | TsInsn::WAShr { .. }
                | TsInsn::RangeFromW { .. }
                | TsInsn::BitFromW { .. }
                | TsInsn::WConcat { .. }
                | TsInsn::WMask { .. }
                | TsInsn::WFromN { .. }
                | TsInsn::NFromW { .. }
                | TsInsn::WStore { .. }
                | TsInsn::WStoreNba { .. }
                | TsInsn::WRepl { .. }
                | TsInsn::WSigRange { .. }
        )
    });
    let has_ctrl = out.iter().any(|i| {
        matches!(
            i,
            TsInsn::BrSigFalse { .. }
                | TsInsn::BrFalse { .. }
                | TsInsn::BrNz { .. }
                | TsInsn::Jmp { .. }
                | TsInsn::CaseJmp { .. }
                | TsInsn::CaseMaskJmp { .. }
        )
    });
    let apply_skip = !has_ctrl;
    let reads_whole: Vec<u32> = reads_whole
        .into_iter()
        .filter(|&(_, sk)| !(apply_skip && sk))
        .map(|(x, _)| x)
        .collect();
    let reads_slice: Vec<(u32, u16, u16)> = reads_slice
        .into_iter()
        .filter(|&(_, _, _, sk)| !(apply_skip && sk))
        .map(|(a, b, c, _)| (a, b, c))
        .collect();
    let reads_wide: Vec<u32> = reads_wide
        .into_iter()
        .filter(|&(_, sk)| !(apply_skip && sk))
        .map(|(x, _)| x)
        .collect();
    let mut writes: Vec<u32> = Vec::new();
    let mut writes_span: Vec<(usize, u32)> = Vec::new();
    // §10.6.2: every store kind names its destination here — a block whose
    // write a force drops must leave the two-state executor, and a store
    // left out (a part-select `RangeStore`) kept writing a forced net.
    for i in out.iter() {
        match i {
            TsInsn::LogAndStore { sig, .. }
            | TsInsn::AndRangeStore { sig, .. }
            | TsInsn::LogOrStore { sig, .. }
            | TsInsn::OrRangeStore { sig, .. }
            | TsInsn::BitStoreDyn { sig, .. }
            | TsInsn::ConstStoreX { sig, .. }
            | TsInsn::ConstStoreNba { sig, .. }
            | TsInsn::RangeStore { sig, .. }
            | TsInsn::RangeStoreNba { sig, .. }
            | TsInsn::RangeStoreW { sig, .. }
            | TsInsn::Store { sig, .. }
            | TsInsn::StoreNba { sig, .. }
            | TsInsn::BitStoreNbaDyn { sig, .. }
            | TsInsn::RangeStoreDyn { sig, .. }
            | TsInsn::RangeStoreNbaDyn { sig, .. }
            | TsInsn::RangeFillXW { sig, .. }
            | TsInsn::RangeFillNbaXW { sig, .. }
            | TsInsn::RangeStoreNbaW { sig, .. }
            | TsInsn::RangeFillW { sig, .. }
            | TsInsn::RangeFillNbaW { sig, .. }
            | TsInsn::WRangeStore { sig, .. }
            | TsInsn::WRangeStoreNba { sig, .. }
            | TsInsn::WStore { sig, .. }
            | TsInsn::WStoreNba { sig, .. }
            | TsInsn::FStore { sig, .. }
            | TsInsn::FStoreNba { sig, .. } => writes.push(*sig),
            TsInsn::DelayNba(p) => writes.push(p.data.signal_id),
            TsInsn::RangeStoreX(p) | TsInsn::RangeStoreXW(p) | TsInsn::ConstStoreNbaX(p) => {
                writes.push(p.sig)
            }
            TsInsn::NbaFromElem(op) | TsInsn::WNbaFromElem(op) => writes.push(op.dst),
            TsInsn::ElemStoreNbaFromSig(f) => {
                let op = &f.op;
                writes_span.push((op.first, (op.hi - op.lo + 1).max(0) as u32));
            }
            TsInsn::ElemStore(op)
            | TsInsn::ElemStoreNba(op)
            | TsInsn::WElemStore(op)
            | TsInsn::WElemStoreNba(op)
            | TsInsn::FElemStore(op) => {
                if op.hi >= op.lo {
                    writes_span.push((op.first, (op.hi - op.lo + 1) as u32));
                }
            }
            _ => {}
        }
    }
    writes.sort_unstable();
    writes.dedup();
    writes_span.sort_unstable();
    writes_span.dedup();
    if xc_aborted && has_wait {
        // A resume point is not a branch target, so `xc_dead` cannot see it.
        gate!("x-const abort in a wait block");
    }
    if !has_wait {
        // Fusion re-indexes the stream; a wait-bearing stream keeps its
        // four-state index map exact instead.
        fuse_ts_pairs(out);
    }
    // Loop back-edges poll Ctrl-C (see `TsInsn::JmpPoll`). In place, so no
    // index moves; nothing after this point re-reads branch targets.
    for (i, insn) in out.iter_mut().enumerate() {
        if let TsInsn::Jmp { t } = *insn {
            if (t as usize) <= i {
                *insn = TsInsn::JmpPoll { t };
            }
        }
    }
    // A register defined with two widths or kinds (a real converted in
    // place, a reused temporary) in a block with a loop: every read must
    // follow a definition of that register in its own basic block, so it
    // sees that definition whatever path, around the loop or not, led
    // there. The walk above checked only the definitions before each read
    // in stream order.
    if back_branch && !wconf_list.is_empty() {
        let mut leader = is_tgt.clone();
        leader[0] = true;
        for (i, ins) in insns.iter().enumerate() {
            if ins.is_branch() {
                leader[i + 1] = true;
            }
        }
        for &r in &wconf_list {
            let mut have_def = false;
            for (i, ins) in insns.iter().enumerate() {
                if leader[i] {
                    have_def = false;
                }
                if !have_def && BytecodeCompiler::insn_reads_reg(ins, r) {
                    gate!("reg width phi (back edge)");
                }
                ts_for_each_reg_def(ins, |d| have_def |= d == r);
            }
        }
    }
    // §9.3.1, §21.2.1: a process state machine hands a failed segment back to
    // the VM, which runs it again from its resume point. The blocking signal
    // stores ahead of a report's abort are not journaled, so the re-run read
    // its own stores and ran them a second time (`g = f(g); $display(.., r)`
    // advanced `g` twice per pass). Such a stream stays on the VM.
    if has_wait && report_abort {
        gate!("report abort in a process state machine");
    }
    if track && std::env::var_os("XEZIM_TS_DUMP").is_some() {
        eprintln!("[TS-DUMP] {} insns:", out.len());
        for (i, ti) in out.iter().enumerate() {
            eprintln!("[TS-DUMP]   {i:>3} {ti:?}");
        }
    }
    // §6.24.1: `TsInsn::DropXz` scrubs any X/Z bits in the x-plane executor.
    // Reals stay off the x-plane executor: it has no real arms, and its
    // x/z handling of an integral operand converted to real is untested.
    let tsx = !has_wide
        && !any_real
        && !has_wait
        && !has_wild_case
        && !has_case_eq
        && !report_abort
        && out.iter().all(tsx_insn_ok);
    Some(TwoStateBlock {
        insns: std::mem::take(out),
        num_regs: cb.num_regs + if scratch_used { 2 } else { 0 },
        reads_whole: reads_whole.into_boxed_slice(),
        reads_slice: reads_slice.into_boxed_slice(),
        has_ctrl,
        has_wide,
        wide_words: if !has_wide {
            0
        } else if max_wide > 128 {
            8
        } else {
            2
        },
        has_wait,
        tsx,
        vm_to_ts: if has_wait {
            idx_map.clone().into_boxed_slice()
        } else {
            Box::new([])
        },
        wait_regs: std::mem::take(wait_regs).into_boxed_slice(),
        reads_wide: reads_wide.into_boxed_slice(),
        writes: writes.into_boxed_slice(),
        writes_span: writes_span.into_boxed_slice(),
    })
}
}
