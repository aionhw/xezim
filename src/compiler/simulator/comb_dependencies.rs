//! Ephemeral static ordering facts. These are NOT event subscriptions or the
//! runtime's (possibly chunked) sensitivity masks. No facts survive permutation.
use super::super::bytecode::{Insn, RegId};
use super::{BinaryOp, ExprKind, Expression, NumberBase, NumberLiteral, UnaryOp};
use super::{BitRef, CombEntry, CombItem, FusedGate, Simulator, Value};
use std::ops::Range;
use xezim_core::hasher::HashMap;

/// The legacy constructor's own dense-compression contract, shared so the
/// precise path can decline exactly the nets the legacy route joins (§10.3,
/// §11.5.1). These are compatibility constants, not a new analysis budget:
/// they decide only which construction a design keeps, never whether an
/// admitted relation is complete.
pub(super) const MAX_WRITERS_PER_NET: usize = 1024;
pub(super) const TOPO_JOIN_MIN_EDGES: usize = 1 << 14;
#[path = "comb_dependency_metrics.rs"]
pub(super) mod metrics;
use metrics::{Key, Profile, Usage, WriterMap, add};
macro_rules! count {
    ($field:ident, $n:expr) => {
        Profile::<COUNT>::count(|c| add(&mut c.$field, $n as u64))
    };
}
fn storage_scratch<const COUNT: bool>(s: &AnalysisScratch<COUNT>) {
    if Profile::<COUNT>::enabled() {
        Profile::<COUNT>::storage(
            7,
            Usage::vector(&s.reads)
                .plus(Usage::vector(&s.writes))
                .plus(Usage::map(&s.known)),
        );
    }
}
fn storage_writers<const COUNT: bool>(w: &WriterMap<COUNT>) {
    if Profile::<COUNT>::enabled() {
        let u = w
            .values()
            .fold(Usage::map(w), |u, v| u.plus(Usage::buffer(v)));
        Profile::<COUNT>::storage(6, u);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Reason {
    SingleWriter,
    Opaque,
    Scheduled,
    ObservableOrStateful,
    UnsupportedEntry,
    InvalidExtent,
    MetadataMismatch,
    ResourceLimit,
    DenseWholeReaders,
}

pub(super) enum BuildOutcome {
    Built(StaticGraph),
    PreserveLegacy(Reason),
}

pub(super) struct StaticGraph {
    pub(super) offsets: Vec<u32>,
    pub(super) successors: Vec<u32>,
    pub(super) indegrees: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Bits { sid: u32, lo: u32, hi: u64 },
    Whole { sid: u32 },
    SidRange { first: u32, end: u64 },
}

#[derive(Clone, Copy)]
enum Precision {
    Exact,
    Conservative(ConservativeReason),
}

#[derive(Clone, Copy)]
enum ConservativeReason {
    DynamicIndex,
    UnexplainedMetadata,
    UnpackedSidRange,
}

struct EntryAccess {
    reads: Range<u32>,
    precision: Precision,
}

#[derive(Default)]
struct AnalysisScratch<const COUNT: bool> {
    reads: Vec<Region>,
    writes: Vec<Region>,
    known: HashMap<Key<RegId, false, COUNT>, u32>,
    poisoned: bool,
}

fn reserve<T>(v: &mut Vec<T>, additional: usize) -> Result<(), Reason> {
    if v.len()
        .checked_add(additional)
        .is_none_or(|n| n > u32::MAX as usize)
    {
        return Err(Reason::ResourceLimit);
    }
    v.try_reserve(additional).map_err(|_| Reason::ResourceLimit)
}

fn push<T>(v: &mut Vec<T>, value: T) -> Result<(), Reason> {
    reserve(v, 1)?;
    v.push(value);
    Ok(())
}

fn sid(id: impl TryInto<u32>) -> Result<u32, Reason> {
    id.try_into().map_err(|_| Reason::InvalidExtent)
}

fn bits(id: usize, left: u32, right: u32, widths: &[u32]) -> Result<Region, Reason> {
    let hi = u64::from(left.max(right)) + 1;
    let width = *widths.get(id).ok_or(Reason::InvalidExtent)?;
    if hi > u64::from(width) {
        // Do not turn an OOB executor operation into an empty access.
        return Err(Reason::InvalidExtent);
    }
    Ok(Region::Bits {
        sid: sid(id)?,
        lo: left.min(right),
        hi,
    })
}

impl Simulator {
    /// Only evaluate a small, side-effect-free constant grammar. In particular
    /// a signal or a call cannot become a constant merely because its current
    /// value happens to be known. Use the language evaluator for sizing/signing.
    ///
    /// Every bare identifier is bound through [`resolve_index_param`], so the
    /// value comes from the entry's own scope, then each enclosing scope, then
    /// the module table (§23.9). A name that is not a parameter at that scope,
    /// or that a signal of the same scope shadows, refuses the whole index: an
    /// index fact derived from another scope's parameter would be a wrong
    /// EXACT access fact, which is worse than the conservative refusal.
    fn static_index_env(
        &self,
        expr: &Expression,
        scope: Option<&str>,
        env: &mut HashMap<String, Value>,
    ) -> bool {
        match &expr.kind {
            ExprKind::Number(num) => matches!(num.as_ref(), NumberLiteral::Integer { .. }),
            ExprKind::Paren(inner) => self.static_index_env(inner, scope, env),
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                let Some(value) = resolve_index_param(
                    &self.module.parameters,
                    &|key: &str| self.module.signals.contains_key(key),
                    scope,
                    name,
                ) else {
                    return false;
                };
                env.insert(name.to_string(), value.clone());
                true
            }
            ExprKind::Binary {
                op: BinaryOp::Add | BinaryOp::Sub,
                left,
                right,
            } => {
                self.static_index_env(left, scope, env) && self.static_index_env(right, scope, env)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.static_index_env(condition, scope, env)
                    && self.static_index_env(then_expr, scope, env)
                    && self.static_index_env(else_expr, scope, env)
            }
            _ => false,
        }
    }

    /// Resolve the AST interpreter's declared index through the SAME existing
    /// packed-dimension mapper as a resolved gate (§7.4.1, §11.5.1). The clone
    /// belongs only to analysis; the executable AST and its subscriptions stay
    /// untouched. Unknown/OOB expressions cannot yield a precise fact.
    pub(super) fn static_bit_ref(&self, expr: &Expression, scope: Option<&str>) -> Option<BitRef> {
        if let Some(bit) = self.try_resolve_bit_ref(expr, scope) {
            return Some(bit);
        }
        if let ExprKind::Paren(inner) = &expr.kind {
            return self.static_bit_ref(inner, scope);
        }
        let ExprKind::Index { expr: base, index } = &expr.kind else {
            return None;
        };
        let mut env = HashMap::default();
        if !self.static_index_env(index, scope, &mut env) {
            return None;
        }
        let value = super::super::elaborate::eval_const_expr_val_env(index, &env);
        if value.has_xz() || value.is_real || value.width > 64 {
            return None;
        }
        let label = value.to_index()?;
        if label < 0 {
            return None;
        }
        let mut fixed = (**index).clone();
        fixed.kind = ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: Some(64),
            signed: false,
            base: NumberBase::Decimal,
            value: label.to_string(),
            cached_val: Default::default(),
        }));
        let mut selected = expr.clone();
        selected.kind = ExprKind::Index {
            expr: base.clone(),
            index: Box::new(fixed),
        };
        self.try_resolve_bit_ref(&selected, scope)
    }
}

/// The keys a bare identifier can name, innermost scope first: the entry's
/// own scope, then each enclosing scope, then the module's own table (§23.9).
fn scoped_param_keys(scope: Option<&str>, name: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut current = scope;
    while let Some(scope) = current {
        keys.push(format!("{scope}.{name}"));
        current = scope.rsplit_once('.').map(|(parent, _)| parent);
    }
    keys.push(name.to_string());
    keys
}

/// The parameter a bare index identifier names at `scope`, or `None` when it
/// is not a compile-time constant there. A signal of the same name in the same
/// scope hides an outer parameter and refuses the index.
fn resolve_index_param<'a>(
    params: &'a HashMap<String, Value>,
    is_signal: &dyn Fn(&str) -> bool,
    scope: Option<&str>,
    name: &str,
) -> Option<&'a Value> {
    for key in scoped_param_keys(scope, name) {
        if is_signal(&key) {
            return None;
        }
        if let Some(value) = params.get(&key) {
            return Some(value);
        }
    }
    None
}

/// True for an instruction that can make the following instructions run
/// conditionally. The scan below is linear over the instruction array, so a
/// branch invalidates every later constant fact, not only the current one.
fn is_control_flow(insn: &Insn) -> bool {
    matches!(
        insn,
        Insn::Jump(..)
            | Insn::BranchIfFalse(..)
            | Insn::BranchUnlessZero(..)
            | Insn::BranchIfSignalFalse(..)
            | Insn::CmpBranch(..)
            | Insn::CmpBranchConst(..)
            | Insn::CaseJump(..)
            | Insn::CaseMaskJump(..)
    )
}

// A deliberately local constant fact: only runs of known LoadConst/Select
// instructions retain values. Every other instruction clears the facts, so an
// overwrite, stateful call or unreviewed opcode cannot leak a stale index.
//
// Clearing at a branch is NOT enough on its own: a `LoadConst` inside a region
// the branch skipped would still be recorded and folded into the state after
// the join, asserting an exact bit the taken path never wrote. The entry
// therefore stops tracking constants for the remainder of the entry once any
// branch or jump is seen, and a dynamic index there degrades to the
// conservative whole-signal access instead of a wrong exact one.
fn update_constants<const COUNT: bool>(
    insn: &Insn,
    known: &mut HashMap<Key<RegId, false, COUNT>, u32>,
    poisoned: &mut bool,
) {
    if is_control_flow(insn) {
        known.clear();
        *poisoned = true;
        return;
    }
    if *poisoned {
        known.clear();
        return;
    }
    match insn {
        Insn::LoadConst(dst, value) => {
            known.remove(&Key(*dst));
            if !value.has_xz() && !value.is_real && value.width <= 64 {
                if let Some(index) = value.to_index().and_then(|n| u32::try_from(n).ok()) {
                    known.insert(Key(*dst), index);
                }
            }
        }
        Insn::Select(select) => {
            let result = known
                .get(&Key(select.cond))
                .and_then(|&c| known.get(&Key(if c == 0 { select.r#else } else { select.r#then })))
                .copied();
            known.remove(&Key(select.dest));
            if let Some(value) = result {
                known.insert(Key(select.dest), value);
            }
        }
        _ => known.clear(),
    }
}

// Exhaustive by design: adding an instruction requires an access/effect decision.
// In particular !carries_sig_id() is NOT evidence of no signal access.
fn instruction<const COUNT: bool>(
    insn: &Insn,
    widths: &[u32],
    reads: &mut Vec<Region>,
    writes: &mut Vec<Region>,
    precision: &mut Precision,
    known: &HashMap<Key<RegId, false, COUNT>, u32>,
) -> Result<(), Reason> {
    use Insn::*;
    match insn {
        MethodStaticUnset(..) | LoadMethodStatic(..) | StoreMethodStatic(..) => {
            return Err(Reason::ObservableOrStateful);
        }
        LoadSignal(_, s) | LoadSignalSigned(_, s) => push(reads, Region::Whole { sid: sid(*s)? })?,
        LoadSignalBit(_, s, b) => push(reads, bits(*s as usize, *b, *b, widths)?)?,
        LoadSignalRange(range) => push(
            reads,
            bits(range.signal_id as usize, range.left, range.right, widths)?,
        )?,
        BranchIfSignalFalse(s, _, b) => {
            push(
                reads,
                if *b == u32::MAX {
                    Region::Whole { sid: sid(*s)? }
                } else {
                    bits(*s as usize, *b, *b, widths)?
                },
            )?;
        }
        LoadSignalRangeDyn(range) => {
            *precision = Precision::Conservative(ConservativeReason::DynamicIndex);
            push(reads, Region::Whole { sid: range.signal_id })?;
        }
        BlockingAssign(s, _, _) => push(writes, Region::Whole { sid: sid(*s)? })?,
        BlockingAssignRange(range) => {
            // §10.3 / §11.5.1: preserving the other destination bits is VM
            // bookkeeping, not a value input of this assignment.
            push(writes, bits(range.signal_id as usize, range.hi, range.lo, widths)?)?;
        }
        BlockingAssignBitDyn(s, index, _) if known.contains_key(&Key(*index)) => {
            let bit = known[&Key(*index)];
            push(writes, bits(*s as usize, bit, bit, widths)?)?;
        }
        BlockingAssignBitDyn(s, ..) => {
            *precision = Precision::Conservative(ConservativeReason::DynamicIndex);
            push(writes, Region::Whole { sid: sid(*s)? })?;
        }
        BlockingAssignRangeDyn(range) => {
            *precision = Precision::Conservative(ConservativeReason::DynamicIndex);
            push(writes, Region::Whole { sid: range.signal_id })?;
        }
        NbaAssign(..)
        | NbaAssignRange(..)
        | NbaAssignRangeDyn(..)
        | NbaAssignBitDyn(..)
        | NbaAssignConst(..)
        | NbaAssignArrayRead(..)
        | NbaAssignArray(..)
        | NbaAssignArrayRange(..)
        | BlockingAssignDelayed(..)
        | BlockingAssignDelayedReg(..)
        | BlockingAssignDelayedSliceReg(..) => return Err(Reason::Scheduled),
        LoadArrayElem(..)
        | BlockingAssignArray(..)
        | BlockingAssignArrayRange(..)
        | StmtFallback(..)
        | EvalExprFallback(..)
        | LoadDynElem(..)
        | StoreDynElem(..)
        | FrameArray(..) => return Err(Reason::Opaque),
        LoadProcessLocal(..)
        | LoadStaticLocal(..)
        | StoreStaticLocal(..)
        | AppendStruct(..)
        | NewSequence(..)
        | ClassParameter(..)
        | FlushChannels(..)
        | Urandom(..)
        | DynamicBits(..)
        | InsideEq(..)
        | BitQuery(..)
        | LoadVifSignal(..)
        | LoadProcessStatus(..)
        | Format(..)
        | StrOp(..)
        | BlockingAssignString(..)
        | InitLocalColl(..)
        | AssertImm(..)
        | QualViolation(..)
        | QualCheck(..)
        | LoadClassMember(..)
        | StoreClassMember(..)
        | CallMethod(..)
        | CallScopedMethod(..)
        | CallFreeFunction(..)
        | LoadClassStatic(..)
        | StoreClassStatic(..)
        | ConstructObject(..)
        | ShallowCopy(..)
        | CallStaticScoped(..)
        | CallCollMethod(..)
        | LoadCollElem(..)
        | NbaMember(..)
        | StoreCollElem(..)
        | Cast(..)
        | ForeachKeys(..)
        | ForeachNext(..)
        | RetCollection(..)
        | CopyLocalQueue(..) | TriggerMember(..) | ConcatMemberQueues(..) | ScopedTime(..)
        | AssignPendingColl(..)
        | WaitDelayReg(..)
        | WaitEdge(..)
        | CovHit(..)
        | QueuePop(..)
        | TimeRead(..)
        | RealMath(..)
        | NbaAssignDelayedReg(..)
        | FormatWrite(..) => return Err(Reason::ObservableOrStateful),
        LoadConst(..) | Resize(..) | Add(..) | Sub(..) | Mul(..) | Div(..) | Mod(..)
        | BitAnd(..) | BitOr(..) | BitXor(..) | BitXnor(..) | LogAnd(..) | LogOr(..) | Eq(..)
        | Neq(..) | CaseEq(..) | CaseLut(..) | CaseJump(..) | CaseMaskJump(..) | CmpBranch(..)
        | MoveResize(..) | CasezEq(..) | CasexEq(..) | Lt(..) | Leq(..) | Gt(..) | Geq(..)
        | Shl(..) | Shr(..) | AShr(..) | BitNot(..) | LogNot(..) | Negate(..) | ReduceAnd(..)
        | ReduceOr(..) | ReduceXor(..) | BitSelect(..) | BitSelectConst(..) | RangeSelect(..)
        | RangeSelectW(..) | RangeSelectConst(..) | Concat(..) | Replicate(..)
        | BranchIfFalse(..) | Select(..) | Jump(..) | Move(..) | SetSigned(..)
        | ClearSigned(..) | DropXz(..) | RealToInt(..) | Pow(..) | Nop | BranchUnlessZero(..)
        | BinOpConst(..) | BinOpConstAdd2(..) | CmpBranchConst(..) => {}
    }
    Ok(())
}

fn region_sid(r: &Region) -> Option<u32> {
    match *r {
        Region::Bits { sid, .. } | Region::Whole { sid } => Some(sid),
        Region::SidRange { .. } => None,
    }
}

fn normalize<const COUNT: bool>(regions: &mut Vec<Region>, widths: &[u32]) -> Result<(), Reason> {
    // Keep Whole explicit in the arena; convert only when indexing/querying.
    for r in regions.iter() {
        count!(normalization_work, 1);
        match *r {
            Region::Bits { sid, lo, hi } => {
                if hi <= u64::from(lo)
                    || hi > u64::from(*widths.get(sid as usize).ok_or(Reason::InvalidExtent)?)
                {
                    return Err(Reason::InvalidExtent);
                }
            }
            Region::Whole { sid } => {
                if widths.get(sid as usize).copied().unwrap_or(0) == 0 {
                    return Err(Reason::InvalidExtent);
                }
            }
            Region::SidRange { first, end } => {
                if end <= u64::from(first) || end > widths.len() as u64 {
                    return Err(Reason::InvalidExtent);
                }
            }
        }
    }
    let key = |r: &Region| match *r {
        Region::Whole { sid } => (sid, 0, 0, 0),
        Region::Bits { sid, lo, hi } => (sid, 1, lo, hi),
        Region::SidRange { first, end } => (first, 2, 0, end),
    };
    regions.sort_unstable_by(|a, b| {
        count!(normalization_work, 1);
        key(a).cmp(&key(b))
    });
    regions.dedup_by(|a, b| {
        count!(normalization_work, 1);
        a == b
    });
    let mut out = 0;
    for i in 0..regions.len() {
        count!(normalization_work, 1);
        let r = regions[i];
        if let Region::Bits { sid, lo, hi } = r {
            if out > 0 {
                if matches!(regions[out - 1], Region::Whole { sid: prev_sid } if prev_sid == sid) {
                    continue;
                }
                if let Region::Bits {
                    sid: prev_sid,
                    hi: prev_hi,
                    ..
                } = &mut regions[out - 1]
                {
                    if *prev_sid == sid && u64::from(lo) <= *prev_hi {
                        *prev_hi = (*prev_hi).max(hi);
                        continue;
                    }
                }
            }
        }
        regions[out] = r;
        out += 1;
    }
    regions.truncate(out);
    Ok(())
}

fn analyze<const COUNT: bool>(
    entry: &CombEntry,
    widths: &[u32],
    arena: &mut Vec<Region>,
    scratch: &mut AnalysisScratch<COUNT>,
    resolve_bit: &impl Fn(&Expression, Option<&str>) -> Option<BitRef>,
) -> Result<EntryAccess, Reason> {
    if entry.has_unresolved_reads || !entry.cold.read_packed_segs.is_empty() {
        return Err(Reason::Opaque);
    }
    // Each entry starts with empty facts, but reuses the same allocations.
    let AnalysisScratch {
        reads,
        writes,
        known,
        poisoned,
    } = scratch;
    reads.clear();
    writes.clear();
    known.clear();
    *poisoned = false;
    let mut precision = Precision::Exact;
    match &entry.item {
        CombItem::Noop => {}
        CombItem::DirectCopy { src_id, dst_id, .. }
        | CombItem::FastDirectCopy { src_id, dst_id } => {
            push(reads, Region::Whole { sid: sid(*src_id)? })?;
            push(writes, Region::Whole { sid: sid(*dst_id)? })?;
        }
        CombItem::CompiledContAssign { compiled } => {
            for insn in &compiled.instructions {
                count!(analysis_instructions, 1);
                instruction(insn, widths, reads, writes, &mut precision, known)?;
                update_constants(insn, known, poisoned);
                if Profile::<COUNT>::enabled() {
                    Profile::<COUNT>::storage(
                        7,
                        Usage::vector(reads)
                            .plus(Usage::vector(writes))
                            .plus(Usage::map(known)),
                    );
                }
            }
        }
        CombItem::ContAssign {
            lhs,
            rhs,
            delay: 0,
            delay_target: None,
            delay_exprs: None,
            hdl_delay: false,
        } => {
            let scope = entry.cold.scope_hint.as_deref();
            let dst = resolve_bit(lhs, scope).ok_or(Reason::UnsupportedEntry)?;
            let mut input = &**rhs;
            while let ExprKind::Paren(inner) = &input.kind {
                input = inner;
            }
            if let ExprKind::Unary {
                op: UnaryOp::BitNot,
                operand,
            } = &input.kind
            {
                input = operand;
            }
            while let ExprKind::Paren(inner) = &input.kind {
                input = inner;
            }
            match &input.kind {
                ExprKind::Number(num)
                    if matches!(num.as_ref(), NumberLiteral::Integer { .. } | NumberLiteral::UnbasedUnsized(_)) =>
                {}
                _ => {
                    let src = resolve_bit(input, scope).ok_or(Reason::Opaque)?;
                    push(reads, bits(src.sig_id as usize, src.bit, src.bit, widths)?)?;
                }
            }
            push(writes, bits(dst.sig_id as usize, dst.bit, dst.bit, widths)?)?;
        }
        CombItem::FusedGate { op } => match *op {
            // The fixed-bit inverter/copy chain can select this adapter before
            // topology. Other resolved gates have a separate rollout ticket.
            FusedGate::Buf1 { dst, src, .. } => {
                push(reads, bits(src.sig_id as usize, src.bit, src.bit, widths)?)?;
                push(writes, bits(dst.sig_id as usize, dst.bit, dst.bit, widths)?)?;
            }
            FusedGate::UdpCombLut { dst, ref inputs, .. } => {
                for input in inputs.iter() {
                    push(reads, bits(input.sig_id as usize, input.bit, input.bit, widths)?)?;
                }
                push(writes, bits(dst.sig_id as usize, dst.bit, dst.bit, widths)?)?;
            }
            FusedGate::Bin2 { .. } | FusedGate::Mux2 { .. } | FusedGate::UdpLut3 { .. } => {
                return Err(Reason::UnsupportedEntry);
            }
        },
        CombItem::ContAssign { .. }
        | CombItem::AlwaysBlock { .. }
        | CombItem::CompiledAlwaysBlock { .. }
        | CombItem::NetDelay { .. }
        | CombItem::FastDirectFanout { .. }
        | CombItem::FusedBufFanout { .. }
        | CombItem::FusedAndFanout { .. }
        | CombItem::VectorGate { .. }
        | CombItem::ScatterGate { .. }
        | CombItem::GateRegion { .. }
        | CombItem::Udp { .. }
        | CombItem::UdpBatch { .. }
        | CombItem::TimingCheck { .. }
        | CombItem::CtlGate { .. }
        | CombItem::BulkArrayCopy { .. } => return Err(Reason::UnsupportedEntry),
    }
    // Refuse unexplained extra bytecode facts rather than silently overwriting
    // sensitivity metadata (ordinary processes need their own admission rule).
    for (facts, metadata) in [
        (&mut *reads, &entry.cold.read_signal_ids),
        (&mut *writes, &entry.cold.write_signal_ids),
    ] {
        if facts.iter().filter_map(region_sid).any(|s| {
            !metadata.iter().any(|m| {
                count!(analysis_metadata_tests, 1);
                *m == s
            })
        }) {
            return Err(Reason::MetadataMismatch);
        }
        for &s in metadata {
            if !facts.iter().any(|r| {
                count!(analysis_metadata_tests, 1);
                region_sid(r) == Some(s)
            }) {
                precision = Precision::Conservative(ConservativeReason::UnexplainedMetadata);
                push(facts, Region::Whole { sid: s })?;
            }
        }
    }
    for &(first, end) in &entry.cold.read_sig_ranges {
        push(
            reads,
            Region::SidRange {
                first: sid(first)?,
                end: end as u64,
            },
        )?;
        precision = Precision::Conservative(ConservativeReason::UnpackedSidRange);
    }
    if Profile::<COUNT>::enabled() {
        Profile::<COUNT>::count(|c| {
            for (facts, read) in [(&*reads, true), (&*writes, false)] {
                for r in facts {
                    let slot = match (read, r) {
                        (true, Region::Whole { .. }) => &mut c.read_whole,
                        (true, Region::Bits { .. }) => &mut c.read_fixed,
                        (true, Region::SidRange { .. }) => &mut c.read_sid_range,
                        (false, Region::Whole { .. }) => &mut c.write_whole,
                        (false, Region::Bits { .. }) => &mut c.write_fixed,
                        (false, Region::SidRange { .. }) => &mut c.write_sid_range,
                    };
                    add(slot, 1);
                }
            }
            add(&mut c.read_occurrences, reads.len() as u64);
            add(&mut c.write_occurrences, writes.len() as u64);
            c.raw_access_records_peak = c
                .raw_access_records_peak
                .max((reads.len() + writes.len()) as u64);
        });
        Profile::<COUNT>::storage(
            7,
            Usage::vector(reads)
                .plus(Usage::vector(writes))
                .plus(Usage::map(known)),
        );
    }
    normalize::<COUNT>(reads, widths)?;
    normalize::<COUNT>(writes, widths)?;
    count!(normalized_access_records, reads.len() + writes.len());
    let start = arena.len();
    reserve(arena, reads.len())?;
    arena.extend_from_slice(reads);
    // Writer facts are consumed from scratch immediately by the index builder.
    // Only reader facts must survive until queries; do not retain a second
    // copy of every write (including Whole) in the access arena.
    Ok(EntryAccess {
        reads: start as u32..arena.len() as u32,
        precision,
    })
}

#[derive(Clone, Copy)]
struct Interval {
    lo: u32,
    hi: u64,
    entry: u32,
}

struct Node {
    center: u64,
    left: u32,
    right: u32,
    start: u32,
    count: u32,
}

// Each crossing list queries just one endpoint and the actual writer ID.
// Store the inclusive last coordinate in the high list: unlike a narrowed hi,
// this still represents the widened exclusive endpoint u32::MAX + 1.
struct Endpoint {
    bound: u32,
    entry: u32,
}

#[derive(Default)]
struct Index {
    nodes: Vec<Node>,
    intervals: Vec<Endpoint>,
}

impl Index {
    fn build<const COUNT: bool>(
        &mut self,
        intervals: &mut [Interval],
    ) -> Result<Option<usize>, Reason> {
        if intervals.is_empty() {
            return Ok(None);
        }
        let middle = intervals.len() / 2;
        // Linear median selection at each level, not sorting every descendant.
        // Algorithmic work: partition visits, comparison callbacks, and explicit
        // occurrence/projection/node writes (including partition exchanges).
        // Standard-library selection/sort rearrangements are paid for by their
        // comparison units; this is not a CPU memory-store/instruction counter.
        count!(index_partition_visits, intervals.len());
        intervals.select_nth_unstable_by(middle, |a, b| {
            count!(index_comparisons, 1);
            ((u64::from(a.lo) + a.hi) / 2).cmp(&((u64::from(b.lo) + b.hi) / 2))
        });
        let center = (u64::from(intervals[middle].lo) + intervals[middle].hi) / 2;
        // Partition the owned occurrence buffer in place. Recursively creating
        // three Vecs per node caused thousands of short-lived allocations.
        // Each occurrence is still tested
        // exactly once at this level; crossing-list ordering is unchanged.
        let (mut left_end, mut next, mut right_start) = (0, 0, intervals.len());
        while next < right_start {
            if intervals[next].hi <= center {
                intervals.swap(next, left_end);
                count!(index_record_writes, 2);
                left_end += 1;
                next += 1;
            } else if u64::from(intervals[next].lo) > center {
                right_start -= 1;
                intervals.swap(next, right_start);
                count!(index_record_writes, 2);
            } else {
                next += 1;
            }
        }
        let (left, rest) = intervals.split_at_mut(left_end);
        let (crossing, right) = rest.split_at_mut(right_start - left_end);
        crossing.sort_unstable_by(|a, b| {
            count!(index_comparisons, 1);
            (a.lo, a.entry, a.hi).cmp(&(b.lo, b.entry, b.hi))
        });
        let start = self.intervals.len();
        reserve(&mut self.intervals, crossing.len())?;
        self.intervals.extend(crossing.iter().map(|i| Endpoint {
            bound: i.lo,
            entry: i.entry,
        }));
        crossing.sort_unstable_by(|a, b| {
            count!(index_comparisons, 1);
            (std::cmp::Reverse(a.hi), a.entry, a.lo).cmp(&(std::cmp::Reverse(b.hi), b.entry, b.lo))
        });
        reserve(&mut self.intervals, crossing.len())?;
        for i in crossing.iter() {
            self.intervals.push(Endpoint {
                bound: u32::try_from(i.hi - 1).map_err(|_| Reason::ResourceLimit)?,
                entry: i.entry,
            });
        }
        count!(index_record_writes, crossing.len().saturating_mul(2));
        let left = self.build::<COUNT>(left)?;
        let right = self.build::<COUNT>(right)?;
        let root = self.nodes.len();
        push(
            &mut self.nodes,
            Node {
                center,
                left: left.map_or(u32::MAX, |id| id as u32),
                right: right.map_or(u32::MAX, |id| id as u32),
                start: start as u32,
                count: crossing.len() as u32,
            },
        )?;
        count!(index_record_writes, 1);
        Ok(Some(root))
    }

    fn query<const COUNT: bool>(
        &self,
        root: Option<usize>,
        lo: u32,
        hi: u64,
        found: &mut Vec<u32>,
    ) -> Result<(), Reason> {
        let Some(root) = root else {
            return Ok(());
        };
        count!(intersection_probes, 1);
        let node = &self.nodes[root];
        let start = node.start as usize;
        let mid = start + node.count as usize;
        let end = mid + node.count as usize;
        let left = (node.left != u32::MAX).then_some(node.left as usize);
        let right = (node.right != u32::MAX).then_some(node.right as usize);
        if hi <= node.center {
            for i in &self.intervals[start..mid] {
                count!(intersection_probes, 1);
                if u64::from(i.bound) >= hi {
                    break;
                }
                push(found, i.entry)?;
                count!(query_matches, 1);
            }
            self.query::<COUNT>(left, lo, hi, found)?;
        } else if u64::from(lo) > node.center {
            for i in &self.intervals[mid..end] {
                count!(intersection_probes, 1);
                if i.bound < lo {
                    break;
                }
                push(found, i.entry)?;
                count!(query_matches, 1);
            }
            self.query::<COUNT>(right, lo, hi, found)?;
        } else {
            for i in &self.intervals[start..mid] {
                push(found, i.entry)?;
                count!(query_matches, 1);
            }
            self.query::<COUNT>(left, lo, hi, found)?;
            self.query::<COUNT>(right, lo, hi, found)?;
        }
        Ok(())
    }
}

fn extent(r: Region, widths: &[u32]) -> Result<(u32, u32, u64), Reason> {
    match r {
        Region::Bits { sid, lo, hi } => Ok((sid, lo, hi)),
        Region::Whole { sid } => Ok((
            sid,
            0,
            u64::from(*widths.get(sid as usize).ok_or(Reason::InvalidExtent)?),
        )),
        Region::SidRange { .. } => Err(Reason::InvalidExtent),
    }
}

/// Build a complete static relation or discard all scratch and preserve the
/// compatibility construction. Refusal makes NO finite-settle-budget promise.
/// SDF-delayed designs must be declined by the caller before entering here.
pub(super) fn build_static_graph<const COUNT: bool>(
    entries: &[CombEntry],
    widths: &[u32],
    writers: &WriterMap<COUNT>,
    topo_join_on: bool,
    resolve_bit: impl Fn(&Expression, Option<&str>) -> Option<BitRef>,
) -> BuildOutcome {
    match build(entries, widths, writers, topo_join_on, &resolve_bit) {
        Ok(graph) => BuildOutcome::Built(graph),
        Err(reason) => BuildOutcome::PreserveLegacy(reason),
    }
}

fn build<const COUNT: bool>(
    entries: &[CombEntry],
    widths: &[u32],
    writers: &WriterMap<COUNT>,
    topo_join_on: bool,
    resolve_bit: &impl Fn(&Expression, Option<&str>) -> Option<BitRef>,
) -> Result<StaticGraph, Reason> {
    let n = entries.len();
    storage_writers(writers);
    if n >= u32::MAX as usize {
        return Err(Reason::ResourceLimit);
    }
    for e in entries {
        for &s in &e.cold.write_signal_ids {
            count!(analysis_metadata_tests, 1);
            if s as usize >= widths.len() {
                return Err(Reason::InvalidExtent);
            }
        }
    }
    // Caller lists are in entry order and also serve the raw driver census.
    // Repeated metadata for one entry must not turn it into multiple writers.
    if writers.values().all(|ws| {
        count!(writer_map_visits, 1);
        ws.first() == ws.last()
    }) {
        // Preserve the existing cheap single-writer path: no bytecode scan,
        // arena or interval index solely for these relations.
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::count(|c| {
                for e in entries {
                    add(
                        &mut c.read_occurrences,
                        (e.cold.read_signal_ids.len() + e.cold.read_sig_ranges.len()) as u64,
                    );
                    add(
                        &mut c.write_occurrences,
                        e.cold.write_signal_ids.len() as u64,
                    );
                    add(&mut c.read_whole, e.cold.read_signal_ids.len() as u64);
                    add(&mut c.read_sid_range, e.cold.read_sig_ranges.len() as u64);
                    add(&mut c.write_whole, e.cold.write_signal_ids.len() as u64);
                }
            });
        }
        return Err(Reason::SingleWriter);
    }
    let (mut arena, mut accesses) = (Vec::new(), Vec::new());
    let mut scratch = AnalysisScratch::<COUNT>::default();
    let mut occurrences: HashMap<Key<u32, false, COUNT>, Vec<Interval>> = HashMap::default();
    let mut occurrence_usage = Usage::default();
    let mut access_regions = 0usize;
    for (e, entry) in entries.iter().enumerate() {
        // Once a multiwriter refinement is possible, audit each entry once:
        // an opaque operation can alias it even when legacy metadata cannot.
        push(
            &mut accesses,
            analyze(entry, widths, &mut arena, &mut scratch, resolve_bit)?,
        )?;
        access_regions = access_regions
            .checked_add(scratch.reads.len())
            .and_then(|n| n.checked_add(scratch.writes.len()))
            .ok_or(Reason::ResourceLimit)?;
        if Profile::<COUNT>::enabled() {
            storage_scratch(&scratch);
            Profile::<COUNT>::storage(0, Usage::vector(&arena).plus(Usage::vector(&accesses)));
        }
        for &r in &scratch.writes {
            let (sid, lo, hi) = extent(r, widths)?;
            if writers
                .get(&Key(sid as usize))
                .is_some_and(|ws| ws.first() != ws.last())
            {
                occurrences
                    .try_reserve(1)
                    .map_err(|_| Reason::ResourceLimit)?;
                let intervals = occurrences.entry(Key(sid)).or_default();
                let before = if COUNT {
                    Usage::buffer(intervals)
                } else {
                    Usage::default()
                };
                push(
                    intervals,
                    Interval {
                        lo,
                        hi,
                        entry: e as u32,
                    },
                )?;
                count!(index_record_writes, 1);
                if Profile::<COUNT>::enabled() {
                    occurrence_usage = occurrence_usage
                        .minus(before)
                        .plus(Usage::buffer(intervals));
                    Profile::<COUNT>::storage(1, occurrence_usage.plus(Usage::map(&occurrences)));
                }
            }
        }
    }
    drop(scratch);
    Profile::<COUNT>::storage(7, Usage::default());
    // §10.3, §11.5.1: a net written bit by bit and read WHOLE by many entries
    // has a real W x R relation, but the legacy constructor carried it with one
    // join node (W + R edges). The precise graph has no join nodes, so
    // materializing the product here would regress a design the legacy route
    // already compressed. Decline exactly the nets the legacy constructor
    // joins, before any quadratic materialization, and let the transactional
    // legacy route keep its join. The constants are the legacy ones; this is a
    // compatibility boundary, not a new analysis budget.
    let mut whole_readers: HashMap<u32, usize> = HashMap::default();
    for access in &accesses {
        for &r in &arena[access.reads.start as usize..access.reads.end as usize] {
            if let Region::Whole { sid } = r {
                *whole_readers.entry(sid).or_default() += 1;
            }
        }
    }
    if !whole_readers.is_empty() {
        let mut legacy_counts: HashMap<u32, (usize, usize)> = HashMap::default();
        for e in entries {
            for &s in &e.cold.write_signal_ids {
                if (s as usize) < widths.len() {
                    legacy_counts.entry(s).or_insert((0, 0)).0 += 1;
                }
            }
        }
        for e in entries {
            for &s in &e.cold.read_signal_ids {
                if let Some(counts) = legacy_counts.get_mut(&s) {
                    counts.1 += 1;
                }
            }
        }
        for (&sid, &readers) in &whole_readers {
            let Some(&(writers_of_sid, legacy_readers)) = legacy_counts.get(&sid) else {
                continue;
            };
            let exceeds_writer_cap = writers_of_sid > MAX_WRITERS_PER_NET;
            let dense = writers_of_sid.saturating_mul(legacy_readers) >= TOPO_JOIN_MIN_EDGES;
            if writers_of_sid < 2
                || legacy_readers == 0
                || !(if exceeds_writer_cap { topo_join_on } else { dense })
            {
                continue;
            }
            // A Whole read overlaps every writer occurrence of the signal, so
            // the precise relation for it is exactly writers x whole readers.
            let direct = (writers_of_sid as u64).saturating_mul(readers as u64);
            let joined = (writers_of_sid as u64).saturating_add(legacy_readers as u64);
            if direct > joined {
                return Err(Reason::DenseWholeReaders);
            }
        }
    }
    let mut sids = Vec::new();
    reserve(&mut sids, writers.len())?;
    sids.extend(writers.keys().map(|s| {
        count!(populated_sid_range_work, 1);
        s.0 as u32
    }));
    sids.sort_unstable_by(|a, b| {
        count!(populated_sid_range_work, 1);
        a.cmp(b)
    });
    let mut index = Index::default();
    let mut roots = HashMap::default();
    roots
        .try_reserve(occurrences.len())
        .map_err(|_| Reason::ResourceLimit)?;
    for &s in &sids {
        count!(populated_sid_range_work, 1);
        if let Some(mut intervals) = occurrences.remove(&Key(s)) {
            roots.insert(
                Key::<u32, false, COUNT>(s),
                index.build::<COUNT>(&mut intervals)?,
            );
            count!(index_record_writes, 1);
            if Profile::<COUNT>::enabled() {
                // Detached input is still live throughout recursive construction.
                Profile::<COUNT>::storage(
                    1,
                    occurrence_usage
                        .plus(Usage {
                            records: 0,
                            bytes: std::mem::size_of::<Vec<Interval>>() as u64,
                        })
                        .plus(Usage::map(&occurrences))
                        .plus(Usage::vector(&index.nodes))
                        .plus(Usage::vector(&index.intervals)),
                );
                Profile::<COUNT>::storage(2, Usage::vector(&sids).plus(Usage::map(&roots)));
                occurrence_usage = occurrence_usage.minus(Usage::buffer(&intervals));
            }
        }
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::storage(
                1,
                occurrence_usage
                    .plus(Usage::map(&occurrences))
                    .plus(Usage::vector(&index.nodes))
                    .plus(Usage::vector(&index.intervals)),
            );
        }
    }
    drop(occurrences);
    if Profile::<COUNT>::enabled() {
        Profile::<COUNT>::storage(
            1,
            Usage::vector(&index.nodes).plus(Usage::vector(&index.intervals)),
        );
        Profile::<COUNT>::storage(2, Usage::vector(&sids).plus(Usage::map(&roots)));
    }
    let (mut edges, mut found) = (Vec::new(), Vec::new());
    let mut reported_matches = 0u64;
    let mut conservative_counts = [0usize; 3];
    for (b, access) in accesses.iter().enumerate() {
        found.clear();
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::storage(3, Usage::vector(&found));
        }
        // Exact and conservative regions use the same intersection relation;
        // Whole remains a superset, never an absent fact.
        match access.precision {
            Precision::Exact => {}
            Precision::Conservative(ConservativeReason::DynamicIndex) => {
                conservative_counts[0] += 1
            }
            Precision::Conservative(ConservativeReason::UnexplainedMetadata) => {
                conservative_counts[1] += 1
            }
            Precision::Conservative(ConservativeReason::UnpackedSidRange) => {
                conservative_counts[2] += 1
            }
        }
        for &r in &arena[access.reads.start as usize..access.reads.end as usize] {
            if let Region::SidRange { first, end } = r {
                count!(distinct_query_requests, 1);
                let start = sids.partition_point(|&s| {
                    count!(populated_sid_range_work, 1);
                    s < first
                });
                for &s in &sids[start..] {
                    count!(populated_sid_range_work, 1);
                    if u64::from(s) >= end {
                        break;
                    }
                    let mut previous = None;
                    for &w in writers.get(&Key(s as usize)).map_or(&[][..], |ws| ws) {
                        count!(dedup_work, 1);
                        if previous != Some(w) {
                            count!(sid_range_matches, 1);
                            push(&mut found, w as u32)?;
                        }
                        previous = Some(w);
                    }
                }
            } else {
                let (s, lo, hi) = extent(r, widths)?;
                if let Some(ws) = writers.get(&Key(s as usize)) {
                    if ws.first() == ws.last() {
                        count!(single_writer_sid_references, 1);
                        count!(direct_matches, 1);
                        if ws[0] == b {
                            count!(single_writer_self_exclusions, 1);
                        } else {
                            count!(single_writer_conservative_relations, 1);
                        }
                        push(&mut found, ws[0] as u32)?;
                    } else {
                        count!(distinct_query_requests, 1);
                        match roots.get(&Key::<u32, false, COUNT>(s)) {
                            Some(root) => index.query::<COUNT>(*root, lo, hi, &mut found)?,
                            None => {
                                // The writer census reports this signal as
                                // multi-writer but no occurrence was indexed
                                // for it, so every one of its writers is
                                // unexplained here. Take the whole-SID
                                // superset instead of panicking on an implicit
                                // invariant; a conservative edge beats a
                                // process abort on user input.
                                for &w in writers
                                    .get(&Key(s as usize))
                                    .map_or(&[][..], |ws| ws)
                                {
                                    count!(dedup_work, 1);
                                    push(&mut found, w as u32)?;
                                }
                            }
                        }
                    }
                }
            }
        }
        reported_matches = reported_matches
            .checked_add(found.len() as u64)
            .ok_or(Reason::ResourceLimit)?;
        count!(raw_matches, found.len());
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::storage(3, Usage::vector(&found));
        }
        found.sort_unstable_by(|a, b| {
            count!(dedup_work, 1);
            a.cmp(b)
        });
        found.dedup_by(|a, b| {
            count!(dedup_work, 1);
            a == b
        });
        for &a in &found {
            count!(self_exclusion_tests, 1);
            if a != b as u32 {
                count!(distinct_predecessors, 1);
                push(&mut edges, (a, b as u32))?;
            } else {
                count!(self_exclusions, 1);
            }
        }
        if Profile::<COUNT>::enabled() {
            Profile::<COUNT>::storage(3, Usage::vector(&found));
            Profile::<COUNT>::storage(4, Usage::vector(&edges));
        }
    }
    let interval_records = index.intervals.len();
    let index_nodes = index.nodes.len();
    let mut index_build_work = 0;
    let mut query_probes = 0;
    Profile::<COUNT>::count(|c| {
        index_build_work = c
            .index_partition_visits
            .saturating_add(c.index_comparisons)
            .saturating_add(c.index_record_writes);
        query_probes = c.intersection_probes;
    });
    drop((index, roots, arena, accesses, found, sids));
    for category in [0, 1, 2, 3] {
        Profile::<COUNT>::storage(category, Usage::default());
    }
    let mut offsets = Vec::new();
    reserve(&mut offsets, n + 1)?;
    offsets.resize(n + 1, 0u32);
    let mut indegrees = Vec::new();
    reserve(&mut indegrees, n)?;
    indegrees.resize(n, 0usize);
    for &(a, b) in &edges {
        offsets[a as usize + 1] = offsets[a as usize + 1]
            .checked_add(1)
            .ok_or(Reason::ResourceLimit)?;
        indegrees[b as usize] = indegrees[b as usize]
            .checked_add(1)
            .ok_or(Reason::ResourceLimit)?;
    }
    for i in 1..offsets.len() {
        offsets[i] = offsets[i]
            .checked_add(offsets[i - 1])
            .ok_or(Reason::ResourceLimit)?;
    }
    let mut successors = Vec::new();
    reserve(&mut successors, edges.len())?;
    successors.resize(edges.len(), 0);
    let mut cursor = Vec::new();
    reserve(&mut cursor, n)?;
    cursor.extend_from_slice(&offsets[..n]);
    count!(graph_nodes, n);
    count!(graph_edges, edges.len());
    count!(logical_nonself_relations, edges.len());
    if Profile::<COUNT>::enabled() {
        Profile::<COUNT>::storage(
            5,
            Usage::vector(&offsets)
                .plus(Usage::vector(&indegrees))
                .plus(Usage::vector(&successors))
                .plus(Usage::vector(&cursor)),
        );
        // The interval/analysis arena is already gone. Count both edge pairs
        // and final CSR plus the fill cursor while conversion duplicates data.
        let csr_scratch_bytes = edges
            .capacity()
            .checked_mul(8)
            .and_then(|v| v.checked_add(offsets.capacity().checked_mul(4)?))
            .and_then(|v| v.checked_add(successors.capacity().checked_mul(4)?))
            .and_then(|v| v.checked_add(cursor.capacity().checked_mul(4)?))
            .and_then(|v| {
                v.checked_add(
                    indegrees
                        .capacity()
                        .checked_mul(std::mem::size_of::<usize>())?,
                )
            })
            .ok_or(Reason::ResourceLimit)?;
        eprintln!(
            "[COMPILE-PHASE]   static dependencies: built ({access_regions} regions, {interval_records} interval records, {index_nodes} index nodes, {reported_matches} reported matches, {index_build_work} index build work, {query_probes} query probes, {csr_scratch_bytes} CSR conversion bytes)"
        );
        eprintln!(
            "[COMPILE-PHASE]   static dependencies: conservative entries dynamic/metadata/sid-range = {conservative_counts:?}"
        );
        eprintln!(
            "[COMPILE-PHASE]   topo-order graph: {} entries, 0 join nodes, {} edges ({:.1} MB)",
            n,
            edges.len(),
            edges.capacity() as f64 * 8.0 / 1048576.0
        );
    }
    for (a, b) in edges {
        successors[cursor[a as usize] as usize] = b;
        cursor[a as usize] += 1;
    }
    Ok(StaticGraph {
        offsets,
        successors,
        indegrees,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(pairs: &[(&str, u64)]) -> HashMap<String, Value> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), Value::from_u64(*value, 32)))
            .collect()
    }

    fn index_of(
        params: &HashMap<String, Value>,
        scope: Option<&str>,
        name: &str,
    ) -> Option<u64> {
        let no_signal = |_: &str| false;
        resolve_index_param(params, &no_signal, scope, name).and_then(|v| v.to_u64())
    }

    /// §23.9: a bare index parameter is the entry's own, then the enclosing
    /// scopes, then the module table — never another scope's value.
    #[test]
    fn index_parameter_resolves_from_the_entry_scope_outwards() {
        let params = table(&[("IDX", 1), ("g[0].IDX", 3), ("g[0].sub.IDX", 5)]);
        assert_eq!(index_of(&params, None, "IDX"), Some(1));
        assert_eq!(index_of(&params, Some("g[0]"), "IDX"), Some(3));
        assert_eq!(index_of(&params, Some("g[0].sub"), "IDX"), Some(5));
        // A scope that does not declare it keeps the module's value.
        assert_eq!(index_of(&params, Some("g[1]"), "IDX"), Some(1));
        // A name that is no parameter at any visible scope is not a constant.
        assert_eq!(index_of(&params, Some("g[0]"), "OTHER"), None);
    }

    /// §23.9: a signal of the same scope hides an outer parameter, so the
    /// index is not a compile-time constant there.
    #[test]
    fn index_parameter_refuses_a_shadowing_signal() {
        let params = table(&[("IDX", 1), ("g[0].IDX", 3)]);
        let is_signal = |key: &str| key == "g[0].IDX";
        assert!(resolve_index_param(&params, &is_signal, Some("g[0]"), "IDX").is_none());
        assert_eq!(
            resolve_index_param(&params, &is_signal, None, "IDX").and_then(|v| v.to_u64()),
            Some(1)
        );
    }

    /// §10.3 / §11.5.1: a constant fact recorded inside a region a branch
    /// skipped must not survive the join as an exact bit index.
    #[test]
    fn a_branch_stops_constant_facts_for_the_rest_of_the_entry() {
        let mut known: HashMap<Key<RegId, false, false>, u32> = HashMap::default();
        let mut poisoned = false;
        update_constants::<false>(
            &Insn::LoadConst(0, Box::new(Value::from_u64(5, 32))),
            &mut known,
            &mut poisoned,
        );
        assert_eq!(known.get(&Key(0)).copied(), Some(5));
        update_constants::<false>(&Insn::Jump(0), &mut known, &mut poisoned);
        update_constants::<false>(
            &Insn::LoadConst(0, Box::new(Value::from_u64(7, 32))),
            &mut known,
            &mut poisoned,
        );
        assert!(
            known.is_empty(),
            "a skipped LoadConst leaked {} facts",
            known.len()
        );
        assert!(poisoned);
    }

    /// The branch-free run this slice actually analyses keeps its facts.
    #[test]
    fn branch_free_runs_keep_their_constant_facts() {
        let mut known: HashMap<Key<RegId, false, false>, u32> = HashMap::default();
        let mut poisoned = false;
        update_constants::<false>(
            &Insn::LoadConst(0, Box::new(Value::from_u64(5, 32))),
            &mut known,
            &mut poisoned,
        );
        update_constants::<false>(
            &Insn::LoadConst(1, Box::new(Value::from_u64(7, 32))),
            &mut known,
            &mut poisoned,
        );
        assert_eq!(known.get(&Key(0)).copied(), Some(5));
        assert_eq!(known.get(&Key(1)).copied(), Some(7));
        assert!(!poisoned);
        update_constants::<false>(&Insn::Move(2, 0), &mut known, &mut poisoned);
        assert!(known.is_empty());
        assert!(!poisoned);
    }
}
