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
    ConstructObject,
    ShallowCopy,
    CallStaticScoped,
    CallFreeFunction,
    CallCollMethod,
    LoadCollElem,
    StoreCollElem,
    Cast,
    ForeachKeys,
    ForeachNext,
    CmpBranchConst,
    AssertImm,
}

impl Opcode {
    #[inline]
    pub fn from_insn(insn: &Insn) -> Self {
        match insn {
            Insn::LoadConst(_, _) => Self::LoadConst,
            Insn::LoadSignal(_, _) => Self::LoadSignal,
            Insn::LoadSignalSigned(_, _) => Self::LoadSignalSigned,
            Insn::LoadProcessLocal(..) => Self::LoadProcessLocal,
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
            Insn::CaseLut(__bx0) => { let (_, _, _, _) = (&__bx0.dest, &__bx0.base, &__bx0.table, &__bx0.default); Self::CaseEq},
            Insn::CaseJump(_, _) => Self::Jump,
            Insn::CaseMaskJump(_, _) => Self::Jump,
            Insn::Format(_, _) => Self::CaseEq,
            Insn::StrOp(__bx1) => { let (_, _, _) = (&__bx1.dest, &__bx1.kind, &__bx1.args); Self::CaseEq},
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
            Insn::RangeSelect(__bx2) => { let (_, _, _, _) = (&__bx2.dest, &__bx2.base, &__bx2.left, &__bx2.right); Self::RangeSelect},
            Insn::RangeSelectW(__bx3) => { let (_, _, _, _, _) = (&__bx3.dest, &__bx3.base, &__bx3.idx, &__bx3.width, &__bx3.up); Self::RangeSelect},
            Insn::RangeSelectConst(__bx4) => { let (_, _, _, _) = (&__bx4.dest, &__bx4.base, &__bx4.left, &__bx4.right); Self::RangeSelectConst},
            Insn::Concat(_, _) => Self::Concat,
            Insn::Replicate(_, _, _) => Self::Replicate,
            Insn::BranchIfFalse(_, _) => Self::BranchIfFalse,
            Insn::Select(__bx5) => { let (_, _, _, _) = (&__bx5.dest, &__bx5.cond, &__bx5.r#then, &__bx5.r#else); Self::Select},
            Insn::Jump(_) => Self::Jump,
            Insn::NbaAssign(_, _, _) => Self::NbaAssign,
            Insn::NbaAssignRange(__bx6) => { let (_, _, _, _) = (&__bx6.signal_id, &__bx6.hi, &__bx6.lo, &__bx6.value_reg); Self::NbaAssignRange},
            Insn::NbaAssignRangeDyn(__bx7) => { let (_, _, _, _) = (&__bx7.signal_id, &__bx7.hi_reg, &__bx7.lo_reg, &__bx7.value_reg); Self::NbaAssignRangeDyn},
            Insn::NbaAssignBitDyn(_, _, _) => Self::NbaAssignBitDyn,
            Insn::BlockingAssign(_, _, _) => Self::BlockingAssign,
            Insn::BlockingAssignDelayed(..) => Self::BlockingAssign, // census counts the store; isolated exec guards it
            Insn::BlockingAssignRange(__bx8) => { let (_, _, _, _) = (&__bx8.signal_id, &__bx8.hi, &__bx8.lo, &__bx8.value_reg); Self::BlockingAssignRange},
            Insn::BlockingAssignRangeDyn(__bx9) => { let (_, _, _, _) = (&__bx9.signal_id, &__bx9.hi_reg, &__bx9.lo_reg, &__bx9.value_reg); Self::BlockingAssignRangeDyn},
            Insn::BlockingAssignBitDyn(_, _, _) => Self::BlockingAssignBitDyn,
            Insn::LoadArrayElem(__bx10) => { let (_, _, _) = (&__bx10.dest, &__bx10.array, &__bx10.index_reg); Self::LoadArrayElem},
            Insn::LoadDynElem(..) => Self::LoadArrayElem,
            Insn::NbaAssignArray(..) => Self::NbaAssignArray,
            Insn::BlockingAssignArray(..) => Self::BlockingAssignArray,
            Insn::NbaAssignArrayRange(..) => Self::NbaAssignArrayRange,
            Insn::BlockingAssignArrayRange(..) => Self::BlockingAssignArrayRange,
            Insn::Move(_, _) => Self::Move,
            Insn::StmtFallback(_) => Self::StmtFallback,
            Insn::InitLocalColl(_) => Self::StmtFallback,
            Insn::EvalExprFallback(..) | Insn::QueuePop(..) | Insn::StoreDynElem(..) => {
                Self::StmtFallback
            }
            Insn::SetSigned(_) => Self::SetSigned,
            Insn::ClearSigned(_) => Self::ClearSigned,
            Insn::DropXz(_) => Self::DropXz,
            Insn::RealToInt(_) => Self::RealToInt,
            Insn::Pow(_, _, _) => Self::Pow,
            Insn::Nop | Insn::CovHit(_) => Self::Nop,
            Insn::AssertImm(..) => Self::AssertImm,
            Insn::LoadSignalRange(__bx11) => { let (_, _, _, _) = (&__bx11.dest, &__bx11.signal_id, &__bx11.left, &__bx11.right); Self::LoadSignalRange},
            Insn::LoadSignalRangeDyn(__bx12) => { let (_, _, _, _) = (&__bx12.dest, &__bx12.signal_id, &__bx12.lo_reg, &__bx12.width); Self::LoadSignalRangeDyn},
            Insn::LoadSignalBit(_, _, _) => Self::LoadSignalBit,
            Insn::NbaAssignConst(..) => Self::NbaAssignConst,
            Insn::BranchUnlessZero(_, _) => Self::BranchUnlessZero,
            Insn::BranchIfSignalFalse(_, _, _) => Self::BranchIfSignalFalse,
            Insn::NbaAssignArrayRead(..) => Self::NbaAssignArrayRead,
            // One `Insn` variant, three census buckets: the kind is what
            // makes the pair-census readable, and `Opcode` is census-only.
            Insn::BinOpConst(__bx13) => { let (_, _, _, k) = (&__bx13.dest, &__bx13.src, &__bx13.val, &__bx13.kind); match k {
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
            Insn::ConstructObject(..) => Self::ConstructObject,
            Insn::ShallowCopy(..) => Self::ShallowCopy,
            Insn::CallStaticScoped(..) => Self::CallStaticScoped,
            Insn::CallFreeFunction(..) => Self::CallFreeFunction,
            Insn::CallCollMethod(..) => Self::CallCollMethod,
            Insn::LoadCollElem(..) => Self::LoadCollElem,
            Insn::StoreCollElem(..) => Self::StoreCollElem,
            Insn::Cast(..) => Self::Cast,
            Insn::ForeachKeys(..) => Self::ForeachKeys,
            Insn::ForeachNext(..) => Self::ForeachNext,
            Insn::RetCollection(..) => Self::Nop, // census: no register ops
            Insn::AssignPendingColl(..) => Self::Nop, // census only; exec via generic match
        }
    }

    #[inline]
    pub fn as_usize(self) -> usize {
        self as usize
    }
}

pub const NUM_OPCODES: usize = 105;

/// Sizes the opcode-census arrays, which are indexed by `Opcode as usize`. A
/// stale value panics at run time under `XEZIM_OPCODE_CENSUS=1`, so pin it to
/// the last discriminant at compile time instead.
const _: () = assert!(NUM_OPCODES == Opcode::AssertImm as usize + 1);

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
