//! Direct threaded dispatch for bytecode VM - Proof of Concept.
//!
//! This module demonstrates infrastructure for optimized instruction dispatch.
//! Full integration with Simulator is left for future work.

use super::bytecode::{BinOpConstKind, Insn};

/// Opcodes for each instruction variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Opcode {
    LoadConst = 0,
    LoadSignal,
    LoadSignalSigned,
    LoadProcessLocal,
    AppendStruct,
    NewSequence,
    ClassParameter,
    FlushChannels,
    Urandom,
    DynamicBits,
    InsideEq,
    BitQuery,
    LoadVifSignal,
    LoadProcessStatus,
    Resize,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    BitXnor,
    LogAnd,
    LogOr,
    Eq,
    Neq,
    CaseEq,
    CasezEq,
    CasexEq,
    Lt,
    Leq,
    Gt,
    Geq,
    Shl,
    Shr,
    AShr,
    BitNot,
    LogNot,
    Negate,
    ReduceAnd,
    ReduceOr,
    ReduceXor,
    BitSelect,
    BitSelectConst,
    RangeSelect,
    RangeSelectConst,
    Concat,
    Replicate,
    BranchIfFalse,
    Select,
    Jump,
    NbaAssign,
    NbaAssignRange,
    NbaAssignRangeDyn,
    NbaAssignBitDyn,
    BlockingAssign,
    BlockingAssignRange,
    BlockingAssignRangeDyn,
    BlockingAssignBitDyn,
    LoadArrayElem,
    NbaAssignArray,
    BlockingAssignArray,
    NbaAssignArrayRange,
    BlockingAssignArrayRange,
    Move,
    StmtFallback,
    SetSigned,
    Nop,
    LoadSignalRange,
    LoadSignalRangeDyn,
    LoadSignalBit,
    NbaAssignConst,
    BranchUnlessZero,
    BranchIfSignalFalse,
    ClearSigned,
    DropXz,
    RealToInt,
    Pow,
    NbaAssignArrayRead,
    BinOpConstAdd,
    BinOpConstEq,
    BinOpConstCaseEq,
    BinOpConstXor,
    BinOpConstAnd,
    BinOpConstOr,
    BinOpConstMul,
    BinOpConstSub,
    CmpBranch,
    MoveResize,
    WaitDelayReg,
    BinOpConstAdd2,
    WaitEdge,
    LoadClassMember,
    StoreClassMember,
    CallMethod,
    CallScopedMethod,
    LoadClassStatic,
    StoreClassStatic,
    LoadStaticLocal,
    StoreStaticLocal,
    MethodStaticUnset,
    LoadMethodStatic,
    StoreMethodStatic,
    ConstructObject,
    ShallowCopy,
    CallStaticScoped,
    CallFreeFunction,
    CallCollMethod,
    LoadCollElem,
    StoreCollElem,
    NbaMember,
    Cast,
    ForeachKeys,
    ForeachNext,
    CmpBranchConst,
    AssertImm,
    QualViolation,
    QualCheck,
}

impl Opcode {
    #[inline]
    pub fn from_insn(insn: &Insn) -> Self {
        match insn {
            Insn::LoadConst(_, _) => Self::LoadConst,
            Insn::LoadSignal(_, _) => Self::LoadSignal,
            Insn::LoadSignalSigned(_, _) => Self::LoadSignalSigned,
            Insn::LoadProcessLocal(..) => Self::LoadProcessLocal,
            Insn::AppendStruct(..) => Self::AppendStruct,
            Insn::NewSequence(..) => Self::NewSequence,
            Insn::ClassParameter(..) => Self::ClassParameter,
            Insn::FlushChannels(..) => Self::FlushChannels,
            Insn::Urandom(..) => Self::Urandom,
            Insn::DynamicBits(..) => Self::DynamicBits,
            Insn::InsideEq(..) => Self::InsideEq,
            Insn::BitQuery(..) => Self::BitQuery,
            Insn::LoadVifSignal(..) => Self::LoadVifSignal,
            Insn::LoadProcessStatus(_, _) => Self::LoadProcessStatus,
            Insn::Resize(_, _) => Self::Resize,
            Insn::Add(_, _, _) => Self::Add,
            Insn::Sub(_, _, _) => Self::Sub,
            Insn::Mul(_, _, _) => Self::Mul,
            Insn::Div(_, _, _) => Self::Div,
            Insn::Mod(_, _, _) => Self::Mod,
            Insn::BitAnd(_, _, _) => Self::BitAnd,
            Insn::BitOr(_, _, _) => Self::BitOr,
            Insn::BitXor(_, _, _) => Self::BitXor,
            Insn::BitXnor(_, _, _) => Self::BitXnor,
            Insn::LogAnd(_, _, _) => Self::LogAnd,
            Insn::LogOr(_, _, _) => Self::LogOr,
            Insn::Eq(_, _, _) => Self::Eq,
            Insn::Neq(_, _, _) => Self::Neq,
            Insn::CaseEq(_, _, _) => Self::CaseEq,
            // Reuse the fallback-style slow path bucket: dispatch tables only
            // need SOME opcode; CaseLut executes through the generic match.
            Insn::CaseLut(b_case_lut) => { let (_, _, _, _) = (&b_case_lut.dest, &b_case_lut.base, &b_case_lut.table, &b_case_lut.default); Self::CaseEq},
            Insn::CaseJump(_, _) => Self::Jump,
            Insn::CaseMaskJump(_, _) => Self::Jump,
            Insn::Format(_, _) => Self::CaseEq,
            Insn::StrOp(b_str_op) => { let (_, _, _) = (&b_str_op.dest, &b_str_op.kind, &b_str_op.args); Self::CaseEq},
            Insn::BlockingAssignString(_, _) => Self::BlockingAssign,
            Insn::CasezEq(_, _, _) => Self::CasezEq,
            Insn::CasexEq(_, _, _) => Self::CasexEq,
            Insn::Lt(_, _, _) => Self::Lt,
            Insn::Leq(_, _, _) => Self::Leq,
            Insn::Gt(_, _, _) => Self::Gt,
            Insn::Geq(_, _, _) => Self::Geq,
            Insn::Shl(_, _, _) => Self::Shl,
            Insn::Shr(_, _, _) => Self::Shr,
            Insn::AShr(_, _, _) => Self::AShr,
            Insn::BitNot(_, _) => Self::BitNot,
            Insn::LogNot(_, _) => Self::LogNot,
            Insn::Negate(_, _) => Self::Negate,
            Insn::ReduceAnd(_, _) => Self::ReduceAnd,
            Insn::ReduceOr(_, _) => Self::ReduceOr,
            Insn::ReduceXor(_, _) => Self::ReduceXor,
            Insn::BitSelect(_, _, _) => Self::BitSelect,
            Insn::BitSelectConst(_, _, _) => Self::BitSelectConst,
            Insn::RangeSelect(b_range_select) => { let (_, _, _, _) = (&b_range_select.dest, &b_range_select.base, &b_range_select.left, &b_range_select.right); Self::RangeSelect},
            Insn::RangeSelectW(b_range_select_w) => { let (_, _, _, _, _) = (&b_range_select_w.dest, &b_range_select_w.base, &b_range_select_w.idx, &b_range_select_w.width, &b_range_select_w.up); Self::RangeSelect},
            Insn::RangeSelectConst(b_range_select_const) => { let (_, _, _, _) = (&b_range_select_const.dest, &b_range_select_const.base, &b_range_select_const.left, &b_range_select_const.right); Self::RangeSelectConst},
            Insn::Concat(_, _) => Self::Concat,
            Insn::Replicate(_, _, _) => Self::Replicate,
            Insn::BranchIfFalse(_, _) => Self::BranchIfFalse,
            Insn::Select(b_select) => { let (_, _, _, _) = (&b_select.dest, &b_select.cond, &b_select.r#then, &b_select.r#else); Self::Select},
            Insn::Jump(_) => Self::Jump,
            Insn::NbaAssign(_, _, _) => Self::NbaAssign,
            Insn::NbaAssignRange(b_nba_assign_range) => { let (_, _, _, _) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); Self::NbaAssignRange},
            Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (_, _, _, _) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); Self::NbaAssignRangeDyn},
            Insn::NbaAssignBitDyn(_, _, _) => Self::NbaAssignBitDyn,
            Insn::BlockingAssign(_, _, _) => Self::BlockingAssign,
            Insn::BlockingAssignDelayed(..) => Self::BlockingAssign, // census counts the store; isolated exec guards it
            Insn::BlockingAssignDelayedReg(..) => Self::BlockingAssign,
            Insn::BlockingAssignDelayedSliceReg(..) => Self::BlockingAssign,
            Insn::BlockingAssignRange(b_blocking_assign_range) => { let (_, _, _, _) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg); Self::BlockingAssignRange},
            Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (_, _, _, _) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); Self::BlockingAssignRangeDyn},
            Insn::BlockingAssignBitDyn(_, _, _) => Self::BlockingAssignBitDyn,
            Insn::LoadArrayElem(b_load_array_elem) => { let (_, _, _) = (&b_load_array_elem.dest, &b_load_array_elem.array, &b_load_array_elem.index_reg); Self::LoadArrayElem},
            Insn::LoadDynElem(..) => Self::LoadArrayElem,
            Insn::NbaAssignArray(..) => Self::NbaAssignArray,
            Insn::BlockingAssignArray(..) => Self::BlockingAssignArray,
            Insn::NbaAssignArrayRange(..) => Self::NbaAssignArrayRange,
            Insn::BlockingAssignArrayRange(..) => Self::BlockingAssignArrayRange,
            Insn::Move(_, _) => Self::Move,
            Insn::StmtFallback(_) => Self::StmtFallback,
            Insn::InitLocalColl(_) => Self::StmtFallback,
            Insn::FrameArray(_) => Self::StmtFallback,
            Insn::EvalExprFallback(..)
            | Insn::QueuePop(..)
            | Insn::StoreDynElem(..)
            | Insn::TimeRead(..)
            | Insn::FormatWrite(..) => Self::StmtFallback,
            // Census classes only: a real math call is counted with `Pow`
            // (the other real-valued arithmetic opcode) and a delayed NBA
            // with `NbaAssign`; `insn_opcode_name` names them exactly.
            Insn::RealMath(..) => Self::Pow,
            Insn::NbaAssignDelayedReg(..) => Self::NbaAssign,
            Insn::SetSigned(_) => Self::SetSigned,
            Insn::ClearSigned(_) => Self::ClearSigned,
            Insn::DropXz(_) => Self::DropXz,
            Insn::RealToInt(_) => Self::RealToInt,
            Insn::Pow(_, _, _) => Self::Pow,
            Insn::Nop | Insn::CovHit(_) => Self::Nop,
            Insn::AssertImm(..) => Self::AssertImm,
            Insn::QualViolation(..) => Self::QualViolation,
            Insn::QualCheck(..) => Self::QualCheck,
            Insn::LoadSignalRange(b_load_signal_range) => { let (_, _, _, _) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right); Self::LoadSignalRange},
            Insn::LoadSignalRangeDyn(b_load_signal_range_dyn) => { let (_, _, _, _) = (&b_load_signal_range_dyn.dest, &b_load_signal_range_dyn.signal_id, &b_load_signal_range_dyn.lo_reg, &b_load_signal_range_dyn.width); Self::LoadSignalRangeDyn},
            Insn::LoadSignalBit(_, _, _) => Self::LoadSignalBit,
            Insn::NbaAssignConst(..) => Self::NbaAssignConst,
            Insn::BranchUnlessZero(_, _) => Self::BranchUnlessZero,
            Insn::BranchIfSignalFalse(_, _, _) => Self::BranchIfSignalFalse,
            Insn::NbaAssignArrayRead(..) => Self::NbaAssignArrayRead,
            // One `Insn` variant, three census buckets: the kind is what
            // makes the pair-census readable, and `Opcode` is census-only.
            Insn::BinOpConst(b_bin_op_const) => { let (_, _, _, k) = (&b_bin_op_const.dest, &b_bin_op_const.src, &b_bin_op_const.val, &b_bin_op_const.kind); match k {
                BinOpConstKind::Add => Self::BinOpConstAdd,
                BinOpConstKind::Eq => Self::BinOpConstEq,
                BinOpConstKind::CaseEq => Self::BinOpConstCaseEq,
                BinOpConstKind::Xor => Self::BinOpConstXor,
                BinOpConstKind::And => Self::BinOpConstAnd,
                BinOpConstKind::Or => Self::BinOpConstOr,
                BinOpConstKind::Mul => Self::BinOpConstMul,
                BinOpConstKind::Sub => Self::BinOpConstSub,
            }},
            Insn::CmpBranch(..) => Self::CmpBranch,
            Insn::CmpBranchConst(..) => Self::CmpBranchConst,
            Insn::MoveResize(..) => Self::MoveResize,
            Insn::WaitDelayReg(..) => Self::WaitDelayReg,
            Insn::BinOpConstAdd2(..) => Self::BinOpConstAdd2,
            Insn::WaitEdge(..) => Self::WaitEdge,
            Insn::LoadClassMember(..) => Self::LoadClassMember,
            Insn::StoreClassMember(..) => Self::StoreClassMember,
            Insn::CallMethod(..) => Self::CallMethod,
            Insn::CallScopedMethod(..) => Self::CallScopedMethod,
            Insn::LoadClassStatic(..) => Self::LoadClassStatic,
            Insn::StoreClassStatic(..) => Self::StoreClassStatic,
            Insn::LoadStaticLocal(..) => Self::LoadStaticLocal,
            Insn::StoreStaticLocal(..) => Self::StoreStaticLocal,
            Insn::MethodStaticUnset(..) => Self::MethodStaticUnset,
            Insn::LoadMethodStatic(..) => Self::LoadMethodStatic,
            Insn::StoreMethodStatic(..) => Self::StoreMethodStatic,
            Insn::ConstructObject(..) => Self::ConstructObject,
            Insn::ShallowCopy(..) => Self::ShallowCopy,
            Insn::CallStaticScoped(..) => Self::CallStaticScoped,
            Insn::CallFreeFunction(..) => Self::CallFreeFunction,
            Insn::CallCollMethod(..) => Self::CallCollMethod,
            Insn::LoadCollElem(..) => Self::LoadCollElem,
            Insn::StoreCollElem(..) => Self::StoreCollElem,
            Insn::NbaMember(..) => Self::NbaMember,
            Insn::Cast(..) => Self::Cast,
            Insn::ForeachKeys(..) => Self::ForeachKeys,
            Insn::ForeachNext(..) => Self::ForeachNext,
            Insn::RetCollection(..)
            | Insn::CopyLocalQueue(..)
            | Insn::TriggerMember(..)
            | Insn::ConcatMemberQueues(..)
            | Insn::ScopedTime(..) => Self::Nop, // census: no register ops
            Insn::AssignPendingColl(..) => Self::Nop, // census only; exec via generic match
        }
    }

    #[inline]
    pub fn as_usize(self) -> usize {
        self as usize
    }
}

pub const NUM_OPCODES: usize = 120;

/// Sizes the opcode-census arrays, which are indexed by `Opcode as usize`. A
/// stale value panics at run time under `XEZIM_OPCODE_CENSUS=1`, so pin it to
/// the last discriminant at compile time instead.
const _: () = assert!(NUM_OPCODES == Opcode::QualCheck as usize + 1);

/// Dispatch table - proof of concept.
#[derive(Debug, Clone)]
pub struct DispatchTable {
    pub opcode_count: usize,
}

impl DispatchTable {
    pub fn new() -> Self {
        Self {
            opcode_count: NUM_OPCODES,
        }
    }

    #[inline]
    pub fn opcode_from_insn(&self, insn: &Insn) -> Opcode {
        Opcode::from_insn(insn)
    }
}

static DISPATCH_TABLE: once_cell::sync::OnceCell<DispatchTable> = once_cell::sync::OnceCell::new();

pub fn get_dispatch_table() -> &'static DispatchTable {
    DISPATCH_TABLE.get_or_init(|| DispatchTable::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_opcode_from_insn() {
        let insn = Insn::Add(0, 1, 2);
        assert_eq!(Opcode::from_insn(&insn), Opcode::Add);

        let insn = Insn::Nop;
        assert_eq!(Opcode::from_insn(&insn), Opcode::Nop);
    }

    #[test]
    fn test_dispatch_table() {
        let table = DispatchTable::new();
        assert_eq!(table.opcode_count, NUM_OPCODES);
    }
}
