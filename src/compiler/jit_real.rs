//! Static real typing of a bytecode block for the native code generator.
//!
//! The four-state VM decides real arithmetic at run time: `Value::add` and
//! its siblings take the `f64` path when either operand carries `is_real`
//! (§11.3.1, §6.12). Native code has no such tag, so before a block that
//! touches a real value is compiled, every register read is given a static
//! type, real or integral, by a forward data-flow pass over the block's
//! control-flow graph. The type of a register changes only where the VM's
//! would: at a definition, and at the in-place conversions the compiler
//! emits (`Resize(r, w)` of a real to a w-bit integer, §6.12.2; `r = r *
//! 1.0` of an integer to a real, `emit_to_real`). Where two paths meet with
//! different types the register has none, and reading it keeps the block on
//! the VM. So does any instruction that would see a real operand but has no
//! real lowering.
//!
//! The analysis can only refuse a block the VM would run; it never types a
//! register differently from the `Value` the VM would hold there.

use super::bytecode::{BinOpConstKind, BytecodeCompiler, CmpKind, Insn, SelectKind, TimeReadKind};
use std::collections::BTreeMap;

/// The type of a register at one program point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    /// Not defined on any path yet (reads as the zero integer natively).
    Unset,
    Int,
    Real,
    /// Integral on one incoming path, real on another.
    Conflict,
}

impl Ty {
    fn merge(self, o: Ty) -> Ty {
        match (self, o) {
            (Ty::Unset, x) | (x, Ty::Unset) => x,
            (a, b) if a == b => a,
            _ => Ty::Conflict,
        }
    }
    pub fn is_real(self) -> bool {
        self == Ty::Real
    }
}

/// The real typing of one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealTyping {
    /// Register types on entry to each basic block that starts at a branch
    /// target or after a branch (pc 0 included). Within a block the types
    /// follow from [`transfer`].
    pub entry: BTreeMap<usize, Vec<Ty>>,
    /// `insn[i]`: instruction `i` must take the real-aware lowering, because
    /// it reads or writes a real, or is one of the time, real math and
    /// delayed-assignment instructions only that lowering emits.
    pub insn: Vec<bool>,
}

impl RealTyping {
    /// No instruction needs the real-aware lowering.
    pub fn is_trivial(&self) -> bool {
        !self.insn.iter().any(|&b| b)
    }
}

/// The array an array instruction reads or writes.
fn array_operand(insn: &Insn) -> Option<&super::bytecode::ArrayOperand> {
    match insn {
        Insn::LoadArrayElem(d) => Some(d.array.as_ref()),
        Insn::BlockingAssignArray(d) => Some(d.array.as_ref()),
        Insn::NbaAssignArray(d) => Some(d.array.as_ref()),
        Insn::NbaAssignArrayRange(d) => Some(d.array.as_ref()),
        Insn::NbaAssignArrayRead(d) => Some(d.array.as_ref()),
        _ => None,
    }
}

fn is_real_sig(sig_real: &[bool], id: usize) -> bool {
    sig_real.get(id).copied().unwrap_or(false)
}

/// Whether the register `insn` defines holds a real, given the types of
/// its operands. Mirrors the `is_real` of the VM's `Value` result.
fn def_is_real(insn: &Insn, st: &[Ty], sig_real: &[bool]) -> bool {
    use Insn::*;
    let r = |x: &u16| st.get(*x as usize).is_some_and(|t| t.is_real());
    match insn {
        LoadConst(_, v) => v.is_real,
        LoadSignal(_, s) | LoadSignalSigned(_, s) => is_real_sig(sig_real, *s as usize),
        Move(_, s) | Negate(_, s) => r(s),
        // `Value::resize_for_assign(64)` keeps a real; a narrower width
        // converts it to an integer (§6.12.2).
        MoveResize(_, s, w) => r(s) && *w == 64,
        Add(_, a, b) | Sub(_, a, b) | Mul(_, a, b) | Div(_, a, b) | Pow(_, a, b) => {
            r(a) || r(b)
        }
        BinOpConst(b) => {
            matches!(
                b.kind,
                BinOpConstKind::Add | BinOpConstKind::Sub | BinOpConstKind::Mul
            ) && (r(&b.src) || b.val.is_real)
        }
        Select(s) => r(&s.r#then) || r(&s.r#else),
        RealMath(_, _, _, op) => op.result_is_real(),
        TimeRead(_, k) => *k == TimeReadKind::RealTime,
        _ => false,
    }
}

/// Apply `insn` to the register types `st` (types after the instruction).
pub fn transfer(insn: &Insn, st: &mut [Ty], sig_real: &[bool]) {
    // §6.12.2: an in-place resize of a real to fewer than 64 bits converts
    // it to an integer (`Value::resize` -> `from_real_wrapped`).
    if let Insn::Resize(x, w) = insn {
        if let Some(t) = st.get_mut(*x as usize)
            && t.is_real()
            && *w != 64
        {
            *t = Ty::Int;
        }
        return;
    }
    // `real_to_int_reg`: a real register becomes `from_real_wrapped(f, 64)`
    // in place (an in-place register, not a destination).
    if let Insn::RealToInt(x) = insn {
        if let Some(t) = st.get_mut(*x as usize)
            && t.is_real()
        {
            *t = Ty::Int;
        }
        return;
    }
    if let Some(d) = BytecodeCompiler::dest_reg(insn) {
        let real = def_is_real(insn, st, sig_real);
        if let Some(t) = st.get_mut(d as usize) {
            *t = if real { Ty::Real } else { Ty::Int };
        }
    }
}

/// Branch targets of `insn`, and whether control can fall through it. The
/// same edges the code generator builds (`codegen_block`).
fn successors(insn: &Insn) -> (Vec<usize>, bool) {
    match insn {
        Insn::BranchIfFalse(_, t) | Insn::BranchUnlessZero(_, t) => (vec![*t as usize], true),
        Insn::BranchIfSignalFalse(_, t, _) => (vec![*t as usize], true),
        Insn::CmpBranch(b) => (vec![b.target as usize], true),
        Insn::CmpBranchConst(b) => (vec![b.target as usize], true),
        Insn::Jump(t) => (vec![*t as usize], false),
        Insn::CaseJump(_, cj) => {
            let mut v: Vec<usize> = cj.table.iter().map(|&t| t as usize).collect();
            v.push(cj.default as usize);
            (v, false)
        }
        _ => (Vec::new(), true),
    }
}

/// Type `insns`. `Err` (naming the first refusing instruction) when the
/// block reads a register of conflicting type or uses a real where native
/// code has no lowering for it.
pub fn analyze(insns: &[Insn], num_regs: u32, sig_real: &[bool]) -> Result<RealTyping, String> {
    let name = |i: usize| super::bytecode::insn_opcode_name(&insns[i]);
    let n = insns.len();
    let n_regs = num_regs as usize;
    let mut insn_flags = vec![false; n];
    // A block that names no real anywhere is integral throughout; skip the
    // data flow.
    let mentions_real = insns.iter().any(|insn| match insn {
        Insn::LoadConst(_, v) => v.is_real,
        Insn::LoadSignal(_, s) | Insn::LoadSignalSigned(_, s) => is_real_sig(sig_real, *s as usize),
        Insn::BlockingAssign(s, ..) | Insn::NbaAssign(s, ..) => is_real_sig(sig_real, *s as usize),
        Insn::BinOpConst(b) => b.val.is_real,
        Insn::CmpBranchConst(b) => b.val.is_real,
        Insn::NbaAssignConst(b) => b.val.is_real,
        Insn::TimeRead(..) | Insn::RealMath(..) | Insn::NbaAssignDelayedReg(..) => true,
        _ => false,
    });
    // An array access gives no static type for its element: the typing
    // would take a real element (a `real` array, or an interconnect array
    // whose elements adopt a real port type, §6.6.8) for an integer and
    // convert its bit pattern. Such a block stays on the VM, as does any
    // array access in a block with real values whose elements cannot be
    // checked here (a named array).
    if let Some(i) = insns.iter().position(|insn| match array_operand(insn) {
        Some(super::bytecode::ArrayOperand::Dense { first_id, lo, hi, .. }) => {
            let len = (*hi - *lo).unsigned_abs() as usize + 1;
            (*first_id..first_id.saturating_add(len)).any(|id| is_real_sig(sig_real, id))
        }
        Some(super::bytecode::ArrayOperand::Named(_)) => mentions_real,
        None => false,
    }) {
        return Err(format!("pc {i} {}: an array access with real elements", name(i)));
    }
    if !mentions_real || n == 0 {
        return Ok(RealTyping {
            entry: BTreeMap::new(),
            insn: insn_flags,
        });
    }
    for insn in insns {
        if let Some(d) = BytecodeCompiler::dest_reg(insn)
            && d as usize >= n_regs
        {
            return Err(format!("register {d} out of range"));
        }
    }
    // Basic-block entries: pc 0, branch targets, and the pc after a branch.
    let mut leader = vec![false; n];
    leader[0] = true;
    for (i, insn) in insns.iter().enumerate() {
        let (ts, _) = successors(insn);
        if !ts.is_empty() {
            for t in ts {
                if t < n {
                    leader[t] = true;
                }
            }
            if i + 1 < n {
                leader[i + 1] = true;
            }
        }
    }
    let mut entry: BTreeMap<usize, Vec<Ty>> = BTreeMap::new();
    for (i, &l) in leader.iter().enumerate() {
        if l {
            entry.insert(i, vec![Ty::Unset; n_regs]);
        }
    }
    let merge_into = |entry: &mut BTreeMap<usize, Vec<Ty>>, t: usize, st: &[Ty]| -> bool {
        let Some(e) = entry.get_mut(&t) else {
            return false;
        };
        let mut changed = false;
        for (a, b) in e.iter_mut().zip(st) {
            let m = a.merge(*b);
            if m != *a {
                *a = m;
                changed = true;
            }
        }
        changed
    };
    // Forward data flow to a fixed point: types only move up the lattice
    // Unset < Int, Real < Conflict, so the sweeps terminate.
    loop {
        let mut changed = false;
        let mut st: Vec<Ty> = vec![Ty::Unset; n_regs];
        let mut live = true;
        for (i, insn) in insns.iter().enumerate() {
            if leader[i] {
                if live && i != 0 {
                    changed |= merge_into(&mut entry, i, &st);
                }
                st.clone_from(&entry[&i]);
                live = true;
            }
            if !live {
                continue;
            }
            transfer(insn, &mut st, sig_real);
            let (ts, falls) = successors(insn);
            for t in ts {
                changed |= merge_into(&mut entry, t, &st);
            }
            live = falls;
        }
        if !changed {
            break;
        }
    }
    // Check every instruction against the types it sees.
    let mut st: Vec<Ty> = vec![Ty::Unset; n_regs];
    for (i, insn) in insns.iter().enumerate() {
        if let Some(e) = entry.get(&i) {
            st.clone_from(e);
        }
        let ty = |x: u16| st.get(x as usize).copied().unwrap_or(Ty::Unset);
        let mut reads_real = false;
        let mut conflict = false;
        let exact = BytecodeCompiler::insn_read_regs(insn, &mut |x| {
            reads_real |= ty(x).is_real();
            conflict |= ty(x) == Ty::Conflict;
        });
        if conflict {
            return Err(format!("pc {i} {}: reads a register of two types", name(i)));
        }
        if !exact && st.iter().any(|t| t.is_real()) {
            // An opaque instruction may read any register; only a fallback
            // statement, which reads none in native code, is let through.
            if !matches!(insn, Insn::StmtFallback(..)) {
                return Err(format!("pc {i} {}: opaque beside real registers", name(i)));
            }
        }
        let defines_real =
            BytecodeCompiler::dest_reg(insn).is_some() && def_is_real(insn, &st, sig_real);
        let real_const = match insn {
            Insn::BinOpConst(b) => b.val.is_real,
            Insn::CmpBranchConst(b) => b.val.is_real,
            Insn::NbaAssignConst(b) => b.val.is_real,
            _ => false,
        };
        let real_target = match insn {
            Insn::BlockingAssign(s, ..) | Insn::NbaAssign(s, ..) => {
                is_real_sig(sig_real, *s as usize)
            }
            _ => false,
        };
        let always = matches!(
            insn,
            Insn::TimeRead(..) | Insn::RealMath(..) | Insn::NbaAssignDelayedReg(..)
        );
        if reads_real || defines_real || real_const || real_target || always {
            use Insn::*;
            let r = |x: &u16| ty(*x).is_real();
            let ok = match insn {
                LoadConst(..) | LoadSignal(..) | LoadSignalSigned(..) | Move(..) | Negate(..) => {
                    true
                }
                // `%` with a real operand is illegal (§11.3.1) and never
                // reaches bytecode; a real `Mod` keeps the block on the VM.
                Add(..) | Sub(..) | Mul(..) | Div(..) | Pow(..) => true,
                Lt(..) | Leq(..) | Gt(..) | Geq(..) | Eq(..) | Neq(..) => true,
                // Width 64 keeps a real; 1..63 is the §6.12.2 conversion.
                Resize(_, w) => (1..=64).contains(w),
                // 64 keeps a real; 1..63 is the §6.12.2 conversion.
                MoveResize(_, _, w) => (1..=64).contains(w),
                // Flags every real operation lowered here ignores.
                SetSigned(..) | ClearSigned(..) => true,
                BinOpConst(b) => matches!(
                    b.kind,
                    BinOpConstKind::Add
                        | BinOpConstKind::Sub
                        | BinOpConstKind::Mul
                        | BinOpConstKind::Eq
                ),
                CmpBranch(b) => !matches!(b.kind, CmpKind::CaseEq),
                // `==` against a constant (`Value::is_equal`); `===` on a
                // real compares bit patterns and stays on the VM.
                CmpBranchConst(b) => b.kind == BinOpConstKind::Eq,
                // `v <= expr` (§10.4.2): the value is rebuilt from its
                // static type and queued as the VM queues it.
                NbaAssign(..) => true,
                // A real condition, or arms of two types (whose result type
                // the VM picks at run time), stay on the VM.
                Select(s) => {
                    s.kind == SelectKind::Bits && !r(&s.cond) && r(&s.r#then) == r(&s.r#else)
                }
                BranchIfFalse(..) => true,
                BlockingAssign(..) => true,
                RealToInt(..) => true,
                TimeRead(..) | RealMath(..) | NbaAssignDelayedReg(..) => true,
                _ => false,
            };
            if !ok {
                return Err(format!("pc {i} {}: no real lowering", name(i)));
            }
            insn_flags[i] = true;
        }
        transfer(insn, &mut st, sig_real);
    }
    Ok(RealTyping {
        entry,
        insn: insn_flags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::bytecode::{BinOpConstData, SelectData};
    use xezim_core::Value;

    fn real(f: f64) -> Box<Value> {
        Box::new(Value::from_f64(f))
    }

    fn int(v: u64, w: u32) -> Box<Value> {
        Box::new(Value::from_u64(v, w))
    }

    #[test]
    fn integral_block_is_trivial() {
        let insns = [
            Insn::LoadSignal(0, 0),
            Insn::LoadConst(1, int(1, 8)),
            Insn::Add(2, 0, 1),
            Insn::BlockingAssign(0, 2, 8),
        ];
        let t = analyze(&insns, 3, &[false]).unwrap();
        assert!(t.is_trivial());
    }

    #[test]
    fn real_arithmetic_propagates() {
        // s1 = s0 * 2.0 + 1 (s0 real), plus an integral counter.
        let insns = [
            Insn::LoadSignalSigned(0, 0),
            Insn::BinOpConst(BinOpConstData::boxed(1, 0, real(2.0), BinOpConstKind::Mul)),
            Insn::LoadConst(2, int(1, 32)),
            Insn::Add(3, 1, 2),
            Insn::BlockingAssign(1, 3, 64),
            Insn::LoadSignal(4, 2),
            Insn::Add(5, 4, 2),
            Insn::BlockingAssign(2, 5, 32),
        ];
        let t = analyze(&insns, 6, &[true, true, false]).unwrap();
        assert_eq!(
            t.insn,
            vec![true, true, false, true, true, false, false, false]
        );
    }

    #[test]
    fn in_place_conversions_change_the_type() {
        // i = r * 3.0, then the same register converted back to a real
        // (`emit_to_real`) and stored to a real.
        let insns = [
            Insn::LoadSignalSigned(0, 0),
            Insn::BinOpConst(BinOpConstData::boxed(1, 0, real(3.0), BinOpConstKind::Mul)),
            Insn::Resize(1, 32),
            Insn::BlockingAssign(1, 1, 32),
            Insn::BinOpConst(BinOpConstData::boxed(1, 1, real(1.0), BinOpConstKind::Mul)),
            Insn::BlockingAssign(0, 1, 64),
        ];
        let t = analyze(&insns, 2, &[true, false]).unwrap();
        // The integral store reads an integer and takes the integer path.
        assert_eq!(t.insn, vec![true, true, true, false, true, true]);
    }

    #[test]
    fn paths_meeting_with_two_types_are_refused() {
        // if (c) r1 = 1.0; else r1 = 1;  then a read of r1.
        let insns = [
            Insn::LoadSignal(0, 0),
            Insn::BranchIfFalse(0, 4),
            Insn::LoadConst(1, real(1.0)),
            Insn::Jump(5),
            Insn::LoadConst(1, int(1, 32)),
            Insn::BlockingAssign(1, 1, 64),
        ];
        assert!(analyze(&insns, 2, &[false, true]).is_err());
        // The same shape with one type on both paths compiles.
        let insns = [
            Insn::LoadSignal(0, 0),
            Insn::BranchIfFalse(0, 4),
            Insn::LoadConst(1, real(1.0)),
            Insn::Jump(5),
            Insn::LoadConst(1, real(2.0)),
            Insn::BlockingAssign(1, 1, 64),
        ];
        let t = analyze(&insns, 2, &[false, true]).unwrap();
        assert!(t.entry[&5][1].is_real());
    }

    #[test]
    fn unsupported_real_operand_is_refused() {
        // A bitwise operator on a real has no lowering.
        let insns = [Insn::LoadConst(0, real(1.0)), Insn::BitAnd(1, 0, 0)];
        assert!(analyze(&insns, 2, &[]).is_err());
        // Nor does a real modulus, which never reaches bytecode (§11.3.1).
        let insns = [Insn::LoadConst(0, real(1.0)), Insn::Mod(1, 0, 0)];
        assert!(analyze(&insns, 2, &[]).is_err());
        // A resizing move to a wider integer is not a §6.12.2 conversion
        // native code makes.
        let insns = [Insn::LoadConst(0, real(1.0)), Insn::MoveResize(1, 0, 65)];
        assert!(analyze(&insns, 2, &[]).is_err());
    }

    #[test]
    fn narrowing_move_and_real_to_int_make_an_integer() {
        // §6.12.2: `MoveResize(d, r, w < 64)` and `RealToInt(r)` of a real
        // define an integer; `MoveResize(d, r, 64)` keeps the real.
        let insns = [
            Insn::LoadConst(0, real(1.5)),
            Insn::MoveResize(1, 0, 8),
            Insn::MoveResize(2, 0, 64),
            Insn::RealToInt(0),
            Insn::BlockingAssign(0, 1, 8),
            Insn::BlockingAssign(1, 2, 64),
            Insn::BlockingAssign(2, 0, 64),
        ];
        let t = analyze(&insns, 3, &[false, true, false]).unwrap();
        assert!(t.insn[1] && t.insn[2] && t.insn[3]);
        let mut st = vec![Ty::Unset; 3];
        for insn in &insns[..4] {
            transfer(insn, &mut st, &[false, true, false]);
        }
        assert_eq!(st, vec![Ty::Int, Ty::Int, Ty::Real]);
    }

    #[test]
    fn select_arms_must_share_a_type() {
        let sel = |d, c, t, e| {
            Insn::Select(Box::new(SelectData {
                dest: d,
                cond: c,
                r#then: t,
                r#else: e,
                kind: SelectKind::Bits,
            }))
        };
        let insns = [
            Insn::LoadConst(0, int(1, 1)),
            Insn::LoadConst(1, real(1.0)),
            Insn::LoadConst(2, int(2, 32)),
            sel(3, 0, 1, 2),
        ];
        assert!(analyze(&insns, 4, &[]).is_err());
        let insns = [
            Insn::LoadConst(0, int(1, 1)),
            Insn::LoadConst(1, real(1.0)),
            Insn::LoadConst(2, real(2.0)),
            sel(3, 0, 1, 2),
        ];
        let t = analyze(&insns, 4, &[]).unwrap();
        assert!(t.insn[3]);
    }
}
