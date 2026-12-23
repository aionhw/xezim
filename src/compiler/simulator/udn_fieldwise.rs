//! §6.6.7: per-member slices of a compiled user-defined-nettype resolver.
//!
//! The nettype pass resolves a struct net one member at a time,
//! `n.m = res('{d0, d1, ...}).m`. When `res` compiles (it is then pure) and
//! every member of the result depends only on the same member of the
//! drivers, as in a field-wise sum, a write to `d0.j` cannot change `n.g`.
//! Each member's assign then keeps only the instructions that feed its
//! store and depends only on the driver members those instructions load,
//! so it runs only when one of them changes. A pure function's result is
//! fixed by its arguments, so skipping a call whose arguments for that
//! member did not change cannot be observed.
//!
//! Only straight-line programs over a fixed set of register-only
//! instructions are sliced; anything else (a branch, a call, a fallback, a
//! memory access) leaves the program whole.

use super::bytecode::Insn;
use std::collections::BTreeSet;

/// Registers an instruction writes and reads, for the instructions a slice
/// may contain. None for every other instruction.
fn def_use(insn: &Insn) -> Option<(Option<u16>, [Option<u16>; 2])> {
    use Insn as I;
    Some(match insn {
        I::LoadConst(d, _) => (Some(*d), [None, None]),
        I::LoadSignal(d, _) | I::LoadSignalSigned(d, _) => (Some(*d), [None, None]),
        I::Move(d, s) | I::MoveResize(d, s, _) => (Some(*d), [Some(*s), None]),
        I::Resize(r, _) => (Some(*r), [Some(*r), None]),
        I::BinOpConst(c) => (Some(c.dest), [Some(c.src), None]),
        I::Add(d, a, b) | I::Sub(d, a, b) | I::Mul(d, a, b) | I::Div(d, a, b) => {
            (Some(*d), [Some(*a), Some(*b)])
        }
        _ => return None,
    })
}

/// The signal a load instruction reads.
fn loaded(insn: &Insn) -> Option<usize> {
    match insn {
        Insn::LoadSignal(_, s) | Insn::LoadSignalSigned(_, s) => Some(*s as usize),
        _ => None,
    }
}

/// One store's slice: the stored signal, the instructions that compute it
/// (in program order, ending with the store), and the signals they load.
pub(crate) struct StoreSlice {
    pub sig: usize,
    pub insns: Vec<Insn>,
    pub loads: BTreeSet<usize>,
}

/// Slice a straight-line program at each of its `BlockingAssign`s. None
/// when the program holds an instruction outside the set above, a jump
/// other than to the next instruction, or a store whose value is read
/// before anything in the program writes it.
pub(crate) fn store_slices(prog: &[Insn]) -> Option<Vec<StoreSlice>> {
    let mut body: Vec<&Insn> = Vec::with_capacity(prog.len());
    for (i, insn) in prog.iter().enumerate() {
        match insn {
            Insn::Jump(t) if *t as usize == i + 1 => {}
            Insn::BlockingAssign(..) => body.push(insn),
            other => {
                def_use(other)?;
                body.push(other);
            }
        }
    }
    let mut out = Vec::new();
    for (k, store) in body.iter().enumerate() {
        let Insn::BlockingAssign(sig, reg, _) = store else {
            continue;
        };
        let mut need: BTreeSet<u16> = BTreeSet::from([*reg]);
        let mut keep: Vec<usize> = Vec::new();
        let mut loads = BTreeSet::new();
        for i in (0..k).rev() {
            let Some((Some(d), uses)) = def_use(body[i]) else {
                continue;
            };
            if !need.remove(&d) {
                continue;
            }
            keep.push(i);
            need.extend(uses.into_iter().flatten());
            if let Some(s) = loaded(body[i]) {
                loads.insert(s);
            }
        }
        if !need.is_empty() {
            return None;
        }
        keep.reverse();
        let mut insns: Vec<Insn> = keep.into_iter().map(|i| body[i].clone()).collect();
        insns.push((*store).clone());
        out.push(StoreSlice {
            sig: *sig as usize,
            insns,
            loads,
        });
    }
    Some(out)
}

/// True when no two slices load a common signal: each output depends on
/// inputs no other output reads.
pub(crate) fn disjoint(slices: &[StoreSlice]) -> bool {
    let mut seen = BTreeSet::new();
    slices
        .iter()
        .all(|s| s.loads.iter().all(|&l| seen.insert(l)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::bytecode::{BinOpConstData, BinOpConstKind};
    use xezim_core::value::Value;

    fn k(v: f64) -> Box<Value> {
        Box::new(Value::from_f64(v))
    }

    /// `g = a.g + b.g; j = a.j + b.j`: two slices, each loading its own
    /// members only.
    #[test]
    fn field_wise_sum_splits() {
        let prog = vec![
            Insn::LoadSignal(1, 10),
            Insn::LoadSignal(2, 11),
            Insn::LoadSignal(3, 20),
            Insn::LoadSignal(4, 21),
            Insn::Add(5, 1, 3),
            Insn::Add(6, 2, 4),
            Insn::Resize(6, 64),
            Insn::Jump(8),
            Insn::BlockingAssign(30, 5, 64),
            Insn::BlockingAssign(31, 6, 64),
        ];
        let s = store_slices(&prog).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].sig, 30);
        assert_eq!(s[0].loads, BTreeSet::from([10, 20]));
        assert_eq!(s[0].insns.len(), 4);
        assert_eq!(s[1].loads, BTreeSet::from([11, 21]));
        assert_eq!(s[1].insns.len(), 5);
        assert!(disjoint(&s));
    }

    /// `j = a.j + a.dj * k; dj = a.dj`: both read `a.dj`, so not disjoint.
    #[test]
    fn shared_input_is_not_disjoint() {
        let prog = vec![
            Insn::LoadSignal(1, 10),
            Insn::LoadSignal(2, 11),
            Insn::BinOpConst(BinOpConstData::boxed(3, 2, k(2.0), BinOpConstKind::Mul)),
            Insn::Add(4, 1, 3),
            Insn::BlockingAssign(30, 4, 64),
            Insn::BlockingAssign(31, 2, 64),
        ];
        let s = store_slices(&prog).unwrap();
        assert!(!disjoint(&s));
    }

    /// A branch keeps the program whole.
    #[test]
    fn branch_is_not_sliced() {
        let prog = vec![
            Insn::LoadSignal(1, 10),
            Insn::Jump(3),
            Insn::LoadSignal(1, 11),
            Insn::BlockingAssign(30, 1, 64),
        ];
        assert!(store_slices(&prog).is_none());
    }

    /// A register read before any write keeps the program whole.
    #[test]
    fn unset_register_is_not_sliced() {
        let prog = vec![Insn::Add(2, 1, 1), Insn::BlockingAssign(30, 2, 64)];
        assert!(store_slices(&prog).is_none());
    }
}
