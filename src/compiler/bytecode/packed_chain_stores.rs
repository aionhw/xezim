//! Stores through two or more selects into a register-backed packed local.

use super::*;

/// A select chain into a register-backed packed local of two or more
/// dimensions (`b[x][y][z]`, `b[x][y]`, `b[x][y][7:0]`, `p[x][3:0]`).
struct LocalPackedChain<'e> {
    reg: RegId,
    width: u32,
    /// Declared packed dimensions, outermost first.
    dims: Vec<(i64, i64)>,
    /// The index of each dimension the chain enters, outermost first.
    indices: Vec<&'e Expression>,
    /// A part-select of the next dimension, after the indices.
    slice: Option<(RangeKind, &'e Expression, &'e Expression)>,
    /// §6.11.1: a 2-state local keeps no x or z.
    two_state: bool,
}

/// Where an exact insert puts its field: a bit offset known now, or one in a
/// register that the caller has already checked.
#[derive(Clone, Copy)]
enum InsertAt {
    Const(u32),
    Reg(RegId),
}

impl<'a> BytecodeCompiler<'a> {
    /// The chain `lhs` selects through, when its root is a register-backed
    /// local whose packed type has two or more dimensions and the chain has
    /// two or more selects. One select keeps the existing paths.
    fn local_packed_chain<'e>(&self, lhs: &'e Expression) -> Option<LocalPackedChain<'e>> {
        let (chain, slice) = match &lhs.kind {
            ExprKind::RangeSelect(sel) => (
                sel.expr.as_ref(),
                Some((sel.kind, sel.left.as_ref(), sel.right.as_ref())),
            ),
            _ => (lhs, None),
        };
        let mut indices = Vec::new();
        let mut cur = chain;
        while let ExprKind::Index { expr, index } = &cur.kind {
            indices.push(index.as_ref());
            cur = expr;
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        if h.root.is_some() || h.module_scoped || h.path.len() != 1 {
            return None;
        }
        // Either parse shape: the leading selects may sit in the name.
        let seg = &h.path[0];
        indices.extend(seg.selects.iter().rev());
        indices.reverse();
        if indices.is_empty() || indices.len() + usize::from(slice.is_some()) < 2 {
            return None;
        }
        let name = seg.name.name.as_str();
        let &(reg, width) = self.local_var_regs.get(name)?;
        if width == 0
            || self.process_local_names.contains(name)
            || !matches!(
                self.local_kinds.get(&reg),
                None | Some(LocalKind::Int { .. })
            )
        {
            return None;
        }
        let dt = self.local_packed_types.get(&reg)?;
        let types = self.typedef_types?;
        // §7.4.1: a local declared signed as a whole is left to the other
        // arms; every other packed array is unsigned as a whole.
        if crate::compiler::elaborate::is_type_signed_resolved(dt, types) {
            return None;
        }
        let two_state = crate::compiler::elaborate::is_type_two_state_resolved(dt, types);
        let dims = crate::compiler::elaborate::packed_full_dims_chained(dt, self.params?, types)?;
        let total = dims
            .iter()
            .try_fold(1u64, |n, (l, r)| n.checked_mul(l.abs_diff(*r) + 1))?;
        // Descending ranges down to 0 only. An ascending or offset range is
        // left to the interpreter, as a function that selects one is
        // (`selects_offset_range_var`).
        if dims.len() < 2
            || dims.iter().any(|&(l, r)| l < r || r != 0)
            || total != u64::from(width)
            || indices.len() > dims.len()
            || (slice.is_some() && indices.len() == dims.len())
        {
            return None;
        }
        // The function's other selects of the local (`b[x]`) are sized by
        // its element width on file; without it they would compile as bit
        // selects once this store no longer sends the function to the
        // interpreter, so such a local (a function's result) is left there.
        let outer = Self::chain_elem_width(&dims, 0);
        if self.local_var_elem.get(name).map(|&ew| u64::from(ew)) != Some(outer) {
            return None;
        }
        Some(LocalPackedChain {
            reg,
            width,
            dims,
            indices,
            slice,
            two_state,
        })
    }

    /// A constant select value, or None for one that is not constant or is
    /// an x/z literal (the run-time check then writes nothing).
    fn chain_const(&self, e: &Expression) -> Option<i64> {
        if self.is_xz_literal(e) {
            return None;
        }
        self.fold_const(e).and_then(|v| v.to_i64())
    }

    /// Bit width of each element of dimension `k` (the product of the counts
    /// of the dimensions inside it).
    fn chain_elem_width(dims: &[(i64, i64)], k: usize) -> u64 {
        dims[k + 1..]
            .iter()
            .map(|(l, r)| l.abs_diff(*r) + 1)
            .product()
    }

    /// The labels `(low, high)` a constant trailing part-select covers in
    /// its (descending) dimension. A reversed or non-constant range, or a
    /// non-positive width, is not handled here.
    fn chain_slice_labels(
        &self,
        dim: (i64, i64),
        slice: (RangeKind, &Expression, &Expression),
    ) -> Option<(i64, i64)> {
        if dim.0 < dim.1 {
            return None;
        }
        let (kind, left, right) = slice;
        let (lo, hi) = match kind {
            RangeKind::Constant => {
                let (a, b) = (self.chain_const(left)?, self.chain_const(right)?);
                if a < b {
                    return None;
                }
                (b, a)
            }
            RangeKind::IndexedUp | RangeKind::IndexedDown => {
                let base = self.chain_const(left)?;
                let n = self.chain_const(right).filter(|&n| n > 0)?;
                if matches!(kind, RangeKind::IndexedUp) {
                    (base, base.checked_add(n - 1)?)
                } else {
                    (base.checked_sub(n - 1)?, base)
                }
            }
        };
        Some((lo, hi))
    }

    /// §7.4.1, §11.6.1: the width of the element or slice that two or more
    /// selects pick out of a register-backed packed local, the context of the
    /// right-hand side stored there.
    pub(super) fn local_packed_chain_width(&self, lhs: &Expression) -> Option<u32> {
        let c = self.local_packed_chain(lhs)?;
        let k = c.indices.len();
        let w = match c.slice {
            None => Self::chain_elem_width(&c.dims, k - 1),
            Some(slice) => {
                let (lo, hi) = self.chain_slice_labels(c.dims[k], slice)?;
                u64::try_from(hi - lo + 1)
                    .ok()?
                    .checked_mul(Self::chain_elem_width(&c.dims, k))?
            }
        };
        u32::try_from(w).ok().filter(|&w| w > 0)
    }

    /// `base` (`bw` bits) with the `fw` bits at `at` replaced by `val` (`fw`
    /// bits), every other bit copied as it is, x and z included. A bitwise
    /// AND/OR merge would turn a z in the kept bits into x. A register offset
    /// must already be checked to lie in `0..=bw - fw`: the base is rotated
    /// right by it, its low field replaced, and rotated back.
    fn emit_exact_insert(
        &mut self,
        base: RegId,
        bw: u32,
        at: InsertAt,
        val: RegId,
        fw: u32,
    ) -> RegId {
        let dest = self.alloc_reg();
        if fw >= bw {
            self.emit(Insn::Move(dest, val));
            return dest;
        }
        match at {
            InsertAt::Const(lo) => {
                let mut parts = Vec::with_capacity(3);
                if lo + fw < bw {
                    let hi = self.alloc_reg();
                    self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                        hi,
                        base,
                        bw - 1,
                        lo + fw,
                    )));
                    parts.push(hi);
                }
                parts.push(val);
                if lo > 0 {
                    let low = self.alloc_reg();
                    self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                        low,
                        base,
                        lo - 1,
                        0,
                    )));
                    parts.push(low);
                }
                self.emit(Insn::Concat(dest, Box::new(parts)));
            }
            InsertAt::Reg(pos) => {
                let twice = self.alloc_reg();
                self.emit(Insn::Concat(twice, Box::new(vec![base, base])));
                let rotated = self.alloc_reg();
                self.emit(Insn::RangeSelectW(RangeSelectWData::boxed(
                    rotated, twice, pos, bw, true,
                )));
                let kept = self.alloc_reg();
                self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                    kept,
                    rotated,
                    bw - 1,
                    fw,
                )));
                let placed = self.alloc_reg();
                self.emit(Insn::Concat(placed, Box::new(vec![kept, val])));
                let twice2 = self.alloc_reg();
                self.emit(Insn::Concat(twice2, Box::new(vec![placed, placed])));
                let full = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    full,
                    Box::new(Value::from_u64(u64::from(bw), 64)),
                ));
                let back = self.alloc_reg();
                self.emit(Insn::Sub(back, full, pos));
                self.emit(Insn::RangeSelectW(RangeSelectWData::boxed(
                    dest, twice2, back, bw, true,
                )));
            }
        }
        dest
    }

    /// Write the merged value back to the local: unsigned as a whole, and
    /// with x and z made 0 in a 2-state one (§6.11.1).
    fn emit_chain_fit(&mut self, yreg: RegId, merged: RegId, yw: u32, two_state: bool) {
        self.emit(Insn::MoveResize(yreg, merged, yw));
        self.emit(Insn::ClearSigned(yreg));
        if two_state {
            self.emit(Insn::DropXz(yreg));
        }
    }

    /// §7.4.1, §11.5.1: a blocking store through two or more selects into a
    /// register-backed packed local of two or more dimensions
    /// (`b[x][y][z] = v`, `r[x][y] = lane`, `r[x][y][7:0] = v`). Each index
    /// is checked against its own dimension, as a signed value of its full
    /// width: one out of range, negative, x or z writes nothing, so an inner
    /// index never reaches the neighbouring row. A constant trailing
    /// part-select writes only its bits inside the selected element. The
    /// other bits of the local keep their values exactly, z included.
    ///
    /// None leaves the target to the other arms: an index wider than 64 bits
    /// or with a side effect, a run-time part-select base, and the locals
    /// `local_packed_chain` declines.
    pub(super) fn compile_local_packed_chain_store(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
    ) -> Option<bool> {
        let c = self.local_packed_chain(lhs)?;
        let k = c.indices.len();
        let slice_bounds = c.slice.iter().flat_map(|&(_, l, r)| [l, r]);
        if !c
            .indices
            .iter()
            .copied()
            .chain(slice_bounds)
            .all(Self::incdec_operand_pure)
            || c.indices.iter().any(|e| self.expr_max_width(e) > 64)
        {
            return None;
        }
        let fw = self.local_packed_chain_width(lhs)?;
        // The selected element's offset in the local relative to the chain's
        // element, and the part of the value that lands there.
        let (elem_rel, elem_fw, val_lo) = match c.slice {
            None => (0u32, fw, 0u32),
            Some(slice) => {
                let dim = c.dims[k];
                let esz = Self::chain_elem_width(&c.dims, k);
                let (lo, hi) = self.chain_slice_labels(dim, slice)?;
                let (lo_b, hi_b) = (dim.1, dim.0);
                let (s_lo, s_hi) = (lo.max(lo_b), hi.min(hi_b));
                if s_lo > s_hi {
                    // §11.5.1: a part-select wholly outside its element writes
                    // nothing.
                    return Some(true);
                }
                let rel = u64::try_from(s_lo - lo_b).ok()?.checked_mul(esz)?;
                let w = u64::try_from(s_hi - s_lo + 1).ok()?.checked_mul(esz)?;
                let vlo = u64::try_from(s_lo - lo).ok()?.checked_mul(esz)?;
                (
                    u32::try_from(rel).ok()?,
                    u32::try_from(w).ok()?,
                    u32::try_from(vlo).ok()?,
                )
            }
        };
        let (yreg, yw) = (c.reg, c.width);
        let vex = self.alloc_reg();
        self.emit(Insn::MoveResize(vex, val_reg, fw));
        let field = if elem_fw == fw {
            vex
        } else {
            let part = self.alloc_reg();
            self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                part,
                vex,
                val_lo + elem_fw - 1,
                val_lo,
            )));
            part
        };
        let consts: Option<Vec<i64>> = c.indices.iter().map(|e| self.chain_const(e)).collect();
        let merged = if let Some(consts) = consts {
            let Some((off, _)) = Self::packed_chain_offset(&c.dims, &consts) else {
                // §11.5.1: an index out of its dimension writes nothing.
                return Some(true);
            };
            self.emit_exact_insert(yreg, yw, InsertAt::Const(off + elem_rel), field, elem_fw)
        } else {
            // A constant index out of its dimension writes nothing; settle
            // that before any guard is laid down.
            if c.indices.iter().zip(&c.dims).any(|(e, &(left, right))| {
                self.chain_const(e)
                    .is_some_and(|v| v < left.min(right) || v > left.max(right))
            }) {
                return Some(true);
            }
            let mut regs: Vec<(&Expression, RegId)> = Vec::with_capacity(k);
            let mut guards = Vec::new();
            for (e, &(left, right)) in c.indices.iter().zip(&c.dims) {
                if let Some(v) = self.chain_const(e) {
                    let r = self.alloc_reg();
                    self.emit(Insn::LoadConst(r, Box::new(Value::from_u64(v as u64, 64))));
                    regs.push((*e, r));
                    continue;
                }
                let Some(reg) = self.compile_expr(e, 0) else {
                    self.bail("local_chain_index");
                    return Some(false);
                };
                let iw = if self.expr_max_width(e) >= 64 { 65 } else { 64 };
                let idx = self.alloc_reg();
                self.emit(Insn::Move(idx, reg));
                self.emit(Insn::Resize(idx, iw));
                self.emit(Insn::SetSigned(idx));
                for (kind, bound) in [
                    (CmpKind::Geq, left.min(right)),
                    (CmpKind::Leq, left.max(right)),
                ] {
                    let mut v = Value::from_u64(bound as u64, 64);
                    v.is_signed = true;
                    let constant = self.alloc_reg();
                    self.emit(Insn::LoadConst(constant, Box::new(v.resize(iw))));
                    let tmp = self.alloc_reg();
                    guards.push(self.insns.len());
                    self.emit(Insn::CmpBranch(CmpBranchData::boxed(
                        kind, idx, constant, tmp, 0,
                    )));
                }
                regs.push((*e, reg));
            }
            // The guards above branch around an index outside its dimension.
            let Some(mut off) = self.emit_packed_chain_offset(&c.dims, regs, true) else {
                self.bail("local_chain_offset");
                return Some(false);
            };
            if elem_rel > 0 {
                let rel = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    rel,
                    Box::new(Value::from_u64(u64::from(elem_rel), 64)),
                ));
                let sum = self.alloc_reg();
                self.emit(Insn::Add(sum, off, rel));
                off = sum;
            }
            let merged = self.emit_exact_insert(yreg, yw, InsertAt::Reg(off), field, elem_fw);
            self.emit_chain_fit(yreg, merged, yw, c.two_state);
            let end = self.insns.len() as u32;
            for guard in guards {
                if let Insn::CmpBranch(b) = &mut self.insns[guard] {
                    b.target = end;
                }
            }
            return Some(true);
        };
        self.emit_chain_fit(yreg, merged, yw, c.two_state);
        Some(true)
    }
}
