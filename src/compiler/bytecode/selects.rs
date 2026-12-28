//! Index chains, element selects and part-selects.

use super::instructions::{RangeSelectData, SelectData};
use super::*;

/// A packed dimension a select takes (`BytecodeCompiler::local_select_dim`):
/// its element count, the width of one element and whether it is written
/// `[n-1:0]`; `None` for bits; or the bail site.
type LocalDim = Result<Option<(i64, u32, bool)>, &'static str>;

impl<'a> BytecodeCompiler<'a> {
    /// §11.5.1: a packed element has to exist before its index can be
    /// converted to a bit offset. A 32-bit offset alone can wrap to zero.
    /// Returns a register that is true when the run-time index `idx`,
    /// compiled from `index`, lies in `lo..lo + lanes` (`lo <= 0`), and the
    /// index as the offset arithmetic that follows should take it. A signed
    /// index is first widened with its sign past its own width: compared at
    /// its own width against an unsigned limit, a narrow signed index
    /// (`logic signed [2:0] k = -1`) read as 7, a valid element.
    pub(super) fn local_lane_in_bounds(
        &mut self,
        index: &Expression,
        idx: RegId,
        lo: i64,
        lanes: u64,
    ) -> (RegId, RegId) {
        let limit = self.alloc_reg();
        let valid = self.alloc_reg();
        if self.expr_signedness(index) == Some(false) {
            // An unsigned index is never below `lo`.
            let bound = lanes.saturating_add_signed(lo);
            let w = self.expr_max_width(index).max(64);
            self.emit(Insn::LoadConst(limit, Box::new(Value::from_u64(bound, w))));
            self.emit(Insn::Lt(valid, idx, limit));
            return (valid, idx);
        }
        // Two bits past the wider of the index and the 33 bits that `lanes`
        // and `lo` take: the biased value of a negative index stays apart
        // from every in-range one once it is read as unsigned.
        let w = self.expr_max_width(index).max(33).saturating_add(2);
        // `Resize` extends a signed index with its sign.
        let wide = self.alloc_reg();
        self.emit(Insn::Move(wide, idx));
        self.emit(Insn::Resize(wide, w));
        let biased = if lo < 0 {
            let bias = self.alloc_reg();
            self.emit(Insn::LoadConst(
                bias,
                Box::new(Value::from_u64(lo.unsigned_abs(), w)),
            ));
            let biased = self.alloc_reg();
            self.emit(Insn::Add(biased, wide, bias));
            self.emit(Insn::Resize(biased, w));
            biased
        } else {
            wide
        };
        // A negative index is now a large unsigned one.
        self.emit(Insn::ClearSigned(biased));
        self.emit(Insn::LoadConst(limit, Box::new(Value::from_u64(lanes, w))));
        self.emit(Insn::Lt(valid, biased, limit));
        (valid, wide)
    }

    /// Walk a chain of `Index` nodes down to its root identifier. Returns the
    /// root and the index EXPRESSIONS outermost-first; indices need not be
    /// constant.
    pub(super) fn flatten_index_chain_exprs<'e>(
        &self,
        base: &'e Expression,
        index: &'e Expression,
    ) -> Option<(&'e HierarchicalIdentifier, Vec<&'e Expression>)> {
        let mut idxs: Vec<&Expression> = vec![index];
        let mut cur = base;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    idxs.push(index);
                    cur = expr.as_ref();
                }
                ExprKind::Ident(h) => {
                    idxs.reverse();
                    return Some((h, idxs));
                }
                _ => return None,
            }
        }
    }

    /// Width of a chained select `d[i][j]...` on a multi-D packed signal: the
    /// product of the dimensions the chain leaves unconsumed. The indices may
    /// be dynamic — the selected width depends only on how many levels are
    /// indexed. `packed_full_dims_of` lists every packed dimension down to the
    /// bit (element types included), so the product of them all must equal
    /// the signal's width; any other layout, and every unpacked, associative
    /// or collection root, answers None and keeps its existing path.
    pub(super) fn chained_packed_select_width(&self, lhs: &Expression) -> Option<u32> {
        let ExprKind::Index { expr, index } = &lhs.kind else {
            return None;
        };
        let (hier, idxs) = self.flatten_index_chain_exprs(expr, index)?;
        if idxs.len() < 2
            || self.lookup_array_name(hier).is_some()
            || self.is_multi_dim_array(hier)
            || self.is_assoc_target(hier)
        {
            return None;
        }
        let id = self.lookup_signal_id(hier)?;
        let dims = self.packed_full_dims_of(hier)?;
        if dims.len() < idxs.len() {
            return None;
        }
        let counts: Vec<u64> = dims
            .iter()
            .map(|&(l, r)| (l.max(r) - l.min(r) + 1) as u64)
            .collect();
        if counts.iter().product::<u64>() != self.signal_widths[id] as u64 {
            return None;
        }
        u32::try_from(counts[idxs.len()..].iter().product::<u64>()).ok()
    }

    /// Walk a chain of constant `Index` nodes down to its root identifier.
    /// Returns the root and the indices outermost-first.
    fn flatten_const_index_chain<'e>(
        &self,
        base: &'e Expression,
        index: &Expression,
    ) -> Option<(&'e HierarchicalIdentifier, Vec<i64>)> {
        let mut idxs = vec![i64::from(self.eval_const_self(index)?)];
        let mut cur = base;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    idxs.push(i64::from(self.eval_const_self(index)?));
                    cur = expr.as_ref();
                }
                ExprKind::Ident(h) => {
                    idxs.reverse();
                    return Some((h, idxs));
                }
                _ => return None,
            }
        }
    }

    /// Declared dimensions of a chain's root, if registered.
    fn chain_root_dims(&self, hier: &HierarchicalIdentifier) -> Option<Vec<(i64, i64)>> {
        self.packed_full_dims_of(hier).map(|d| d.to_vec())
    }

    /// Emit a chained packed element select whose indices are NOT all
    /// constant — `a[i][j][3]` inside a loop. The selected WIDTH is still
    /// static (it depends only on how many dimensions were consumed), so only
    /// the offset needs computing at run time:
    /// `off = Σ slot_k * (product of the counts below level k)`.
    ///
    /// Without this, a dynamic chain fell through to the plain bit-select path
    /// and read x — the shape a `for (i) for (j) vld[i][j][0]` checker loop
    /// produces, which is why such loops had to be hand-unrolled to work.
    pub(super) fn emit_chained_packed_slice_dyn(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<RegId> {
        let (hier, idx_exprs) = self.flatten_index_chain_exprs(base, index)?;
        if idx_exprs.len() < 2 || self.is_unpacked_chain_root(hier) {
            return None;
        }
        let dims = self.chain_root_dims(hier)?;
        if dims.len() < idx_exprs.len() {
            return None;
        }
        let counts: Vec<i64> = dims.iter().map(|(l, r)| (l - r).abs() + 1).collect();
        let width: i64 = counts[idx_exprs.len()..].iter().product();
        if width <= 0 {
            return None;
        }
        // Compile every index first; bail before emitting any accumulation if
        // one of them cannot be compiled.
        let mut idx_regs = Vec::with_capacity(idx_exprs.len());
        for e in &idx_exprs {
            idx_regs.push((*e, self.compile_expr(e, 0)?));
        }
        let root_sig = self.lookup_signal_id(hier);
        let lo_reg = self.emit_packed_chain_offset(&dims, idx_regs, false)?;
        // A signal root is sliced IN PLACE. `compile_expr_root_of` copied
        // the whole vector into a register first, so a loop reading one
        // byte of a 512-bit table cloned all 512 bits on every iteration —
        // the copy, not the select, was the cost.
        if let Some(sig) = root_sig {
            let dest = self.alloc_reg();
            self.emit(Insn::LoadSignalRangeDyn(LoadSignalRangeDynData::boxed(
                dest,
                as_sig_id(sig),
                lo_reg,
                width as u32,
            )));
            return Some(dest);
        }
        let root = self.compile_expr_root_of(base)?;
        Some(self.emit_dyn_slice(root, lo_reg, width as u32))
    }

    /// `src[lo +: width]` with a run-time `lo`. §11.5.1: an x/z index reads
    /// x at the element's width; a computed upper bound is x as well and
    /// lost it (`00x` for `s.f0[i][j]` of 3-bit elements).
    pub(super) fn emit_dyn_slice(&mut self, src: RegId, lo_reg: RegId, width: u32) -> RegId {
        let dest = self.alloc_reg();
        self.emit(Insn::RangeSelectW(RangeSelectWData::boxed(dest, src, lo_reg, width, true)));
        dest
    }

    /// Run-time bit offset of the packed element that the indices `idx`
    /// (outermost first, each compiled into its register) select out of a
    /// vector with packed dimensions `dims`:
    /// `off = Σ slot_k * (product of the counts below level k)`.
    ///
    /// §11.5.1: an index outside its own dimension selects no element, so a
    /// read through the offset is x and a write is dropped. Summed into one
    /// offset unchecked, `pv[1][i]` with `i` -3 read a bit of `pv[0]`. A
    /// signed index is sign-extended to the slot arithmetic's width
    /// (`emit_label_slot`): taken unsigned, a 3-bit -1 named slot 7. An
    /// index whose every value lies inside its dimension (an unsigned
    /// `[2:0]` one on `[7:0]`, a constant-count loop's on its range) emits
    /// no check. The offset of no element is 2^30, past any vector
    /// (`oob_range_select`, `oob_write_discard`), rather than x: an x
    /// constant kept the block off the two-state lowering, which instead
    /// bails at run time when such an index occurs.
    /// `guarded` is set by a caller that has already branched around an
    /// index outside its dimension.
    /// `None` for an index wider than 64 bits or of unknown width, and for
    /// an unsigned 64-bit one on a dimension with a negative label.
    pub(super) fn emit_packed_chain_offset(
        &mut self,
        dims: &[(i64, i64)],
        idx: Vec<(&Expression, RegId)>,
        guarded: bool,
    ) -> Option<RegId> {
        let counts: Vec<i64> = dims.iter().map(|(l, r)| (l - r).abs() + 1).collect();
        let mut off_reg: Option<RegId> = None;
        let mut inside: Option<RegId> = None;
        let mut wide = false;
        for (k, (e, idx_reg)) in idx.into_iter().enumerate() {
            let (l, r) = dims[k];
            let (lo_b, hi_b) = (l.min(r), l.max(r));
            let elem_w: i64 = counts[k + 1..].iter().product();
            let iw = self.lrm_self_width(e);
            let signed = self.expr_signedness(e);
            if iw == 0 || iw > 64 || (iw == 64 && signed != Some(true) && lo_b < 0) {
                return None;
            }
            // The values the index can take: those of a constant-count loop
            // (`for (int j = 0; j < 4; j++)`), else those of its type.
            let (vmin, vmax) = match self.packed_index_bounds(e) {
                Some((a, b)) => (i128::from(a), i128::from(b)),
                None if signed == Some(false) => (0, (1i128 << iw) - 1),
                None => (-(1i128 << (iw - 1)), (1i128 << (iw - 1)) - 1),
            };
            let fits = i128::from(lo_b) <= vmin && vmax <= i128::from(hi_b);
            // §7.4.1: descending labels the LEFT bound most-significant, so the
            // slot counts up from the low bound; ascending reverses it. An
            // index that is never negative needs no sign extension.
            let plain = fits && (signed == Some(false) || vmin >= 0);
            wide |= iw > 32 || (!plain && lo_b < 0);
            let slot = if plain {
                if l >= r && lo_b == 0 {
                    idx_reg
                } else {
                    let c = self.alloc_reg();
                    let b = if l >= r { lo_b } else { hi_b };
                    self.emit(Insn::LoadConst(c, Box::new(Value::from_u64(b as u64, 32))));
                    let d = self.alloc_reg();
                    self.emit(if l >= r {
                        Insn::Sub(d, idx_reg, c)
                    } else {
                        Insn::Sub(d, c, idx_reg)
                    });
                    d
                }
            } else {
                self.emit_label_slot((l, r), e, idx_reg)
            };
            if !fits && !guarded {
                // Unsigned, a slot below 0 is past the count too.
                let c = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    c,
                    Box::new(Value::from_u64(counts[k] as u64, 32)),
                ));
                let ok = self.alloc_reg();
                self.emit(Insn::Lt(ok, slot, c));
                inside = Some(match inside {
                    None => ok,
                    Some(acc) => {
                        let a = self.alloc_reg();
                        self.emit(Insn::BitAnd(a, acc, ok));
                        a
                    }
                });
            }
            let term = if elem_w == 1 {
                slot
            } else {
                let w = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    w,
                    Box::new(Value::from_u64(elem_w as u64, 32)),
                ));
                let t = self.alloc_reg();
                self.emit(Insn::Mul(t, slot, w));
                t
            };
            off_reg = Some(match off_reg {
                None => term,
                Some(acc) => {
                    let a = self.alloc_reg();
                    self.emit(Insn::Add(a, acc, term));
                    a
                }
            });
        }
        let off = off_reg?;
        let Some(ok) = inside else {
            return Some(off);
        };
        // A checked slot is at least 32 bits wide; an element's offset fits
        // in 32 (`emit_label_slot` takes some at 64).
        let off = if wide {
            let narrow = self.alloc_reg();
            self.emit(Insn::MoveResize(narrow, off, 32));
            narrow
        } else {
            off
        };
        let none = self.alloc_reg();
        self.emit(Insn::LoadConst(
            none,
            Box::new(Value::from_u64(1 << 30, 32)),
        ));
        let out = self.alloc_reg();
        self.emit(Insn::Select(SelectData::boxed(out, ok, off, none)));
        Some(out)
    }

    /// `(lsb, width)` of a chained packed element select, from the root's
    /// declared dimensions. None unless there are at least TWO indices and the
    /// root has enough registered dimensions — a single-level select keeps its
    /// existing, separately-tested path.
    pub(super) fn chained_packed_slice(
        &self,
        base: &Expression,
        index: &Expression,
    ) -> Option<(u32, u32)> {
        let (hier, idxs) = self.flatten_const_index_chain(base, index)?;
        if idxs.len() < 2 || self.is_unpacked_chain_root(hier) {
            return None;
        }
        let dims: Vec<(i64, i64)> = self.chain_root_dims(hier)?;
        if dims.len() < idxs.len() {
            return None;
        }
        Self::packed_chain_offset(&dims, &idxs)
    }

    /// `(lsb, width)` of the packed element that the constant `idxs`
    /// (outermost first) select out of a vector with packed dimensions
    /// `dims`; None when an index is outside its declared range.
    pub(super) fn packed_chain_offset(dims: &[(i64, i64)], idxs: &[i64]) -> Option<(u32, u32)> {
        let counts: Vec<i64> = dims.iter().map(|(l, r)| (l - r).abs() + 1).collect();
        let mut off: i64 = 0;
        for (k, &d) in idxs.iter().enumerate() {
            let (l, r) = dims[k];
            let (lo_b, hi_b) = (l.min(r), l.max(r));
            if d < lo_b || d > hi_b {
                return None;
            }
            // §7.4.1: a descending range labels the LEFT bound as the most
            // significant element; an ascending one reverses the slot order.
            let slot = if l >= r { d - lo_b } else { hi_b - d };
            let elem_w: i64 = counts[k + 1..].iter().product();
            off = off.checked_add(slot.checked_mul(elem_w)?)?;
        }
        let width: i64 = counts[idxs.len()..].iter().product();
        Some((u32::try_from(off).ok()?, u32::try_from(width).ok()?))
    }

    /// Compile the ROOT identifier of an index chain (the whole backing
    /// vector), so a chained slice can be taken out of it.
    pub(super) fn compile_expr_root_of(&mut self, e: &Expression) -> Option<RegId> {
        let mut cur = e;
        while let ExprKind::Index { expr, .. } = &cur.kind {
            cur = expr.as_ref();
        }
        let root = cur.clone();
        self.compile_expr(&root, 0)
    }

    /// True when a chain's root is an unpacked array (one-, two- or
    /// more-dimensional): its first indices address elements, never the
    /// packed dimensions `packed_full_dims` lists for the element.
    fn is_unpacked_chain_root(&self, hier: &HierarchicalIdentifier) -> bool {
        self.lookup_array_name(hier).is_some() || self.is_multi_dim_array(hier)
    }

    /// §7.4.1, §7.4.5: how many indices of the chain `base[index]` address
    /// the root's UNPACKED dimensions, when the indices after them select into
    /// a multi-dimensional packed element (`d[1][0]` on
    /// `logic [1:0][7:0] d [2]`, `b[0][1]` on `le_t [1:0] b [2]` with `le_t`
    /// a packed struct): 2 for a two-dimensional array, the length of the
    /// constant prefix naming a stored element for a deeper one, 1 for a
    /// one-dimensional array; with the element's packed dimensions. None for
    /// any other chain. The flag is false when the element's packed range
    /// labels are not known here (see `elem_packed_dims`).
    pub(super) fn unpacked_elem_select_depth(
        &self,
        base: &Expression,
        index: &Expression,
    ) -> Option<(usize, ElemPackedDims)> {
        let (hier, idxs) = self.flatten_index_chain_exprs(base, index)?;
        let n = idxs.len();
        if self.local_array_elem(hier).is_some() {
            let (dims, labelled) = self.local_array_elem_dims(hier)?;
            return (n > 1 && n - 1 <= dims.len()).then_some((1, (dims, labelled)));
        }
        if self.is_assoc_target(hier) {
            return None;
        }
        let (depth, elem_w) = if let Some((_, shape)) = self.arrays_2d_entry(hier) {
            (2, Some(shape.2))
        } else if self.is_multi_dim_array(hier) {
            (1..n).find_map(|k| match Self::chain_prefix(base, n - 1 - k) {
                Some(Expression {
                    kind: ExprKind::Index { expr, index },
                    ..
                }) => self
                    .multi_dim_elem_signal_id(expr, index)
                    .map(|id| (k, self.signal_widths.get(id).copied())),
                _ => None,
            })?
        } else {
            let name = self.lookup_array_name(hier)?;
            (1, self.arrays.get(&name).map(|&(_, _, w)| w))
        };
        let (dims, labelled) = self.elem_packed_dims(hier, elem_w)?;
        (dims.len() >= 2 && n > depth && n - depth <= dims.len())
            .then_some((depth, (dims, labelled)))
    }

    /// The first register and the element width of the local unpacked array
    /// `h`: one the compiled body declares, or an array formal. It hides a
    /// design array of its name.
    fn local_array_elem(&self, h: &HierarchicalIdentifier) -> Option<(RegId, u32)> {
        if h.root.is_some() || h.module_scoped {
            return None;
        }
        let [seg] = h.path.as_slice() else {
            return None;
        };
        if !seg.selects.is_empty() {
            return None;
        }
        let name = seg.name.name.as_str();
        if let Some(a) = self.local_var_array.get(name) {
            return Some((*a.regs.first()?, a.elem_w));
        }
        // A two-dimensional bank has no one-index element (`cols`).
        self.local_array_regs
            .get(name)
            .filter(|b| b.cols.is_none())
            .map(|b| (b.base, b.width))
    }

    /// §7.4.1: the packed dimensions of an element of the local unpacked
    /// array `h` that a select into it must place, as `elem_packed_dims`
    /// gives them for a design array. None for an element whose selects are
    /// plain bit positions: a `[n-1:0]` vector, a packed struct, an enum.
    /// The labels of a single range (`logic [0:7] q [2]`) are not known here.
    fn local_array_elem_dims(&self, h: &HierarchicalIdentifier) -> Option<ElemPackedDims> {
        let (first, width) = self.local_array_elem(h)?;
        let dt = self.local_array_types.get(&first)?;
        if let Some(dims) = crate::compiler::elaborate::packed_full_dims_chained(
            dt,
            self.params?,
            self.typedef_types?,
        ) && dims
            .iter()
            .try_fold(1u64, |n, (l, r)| n.checked_mul(l.abs_diff(*r) + 1))
            == Some(u64::from(width))
        {
            // §7.4.1: the interpreter reads the sign of a named signed type.
            let signed = signed_named_packed_elem_depth(dt, self.typedef_types?);
            return Some((dims, signed.is_none()));
        }
        if self.decl_elem_width(dt).is_none_or(|ew| ew <= 1) && self.decl_has_offset_range(dt) {
            return Some((vec![(i64::from(width) - 1, 0)], false));
        }
        // An array of packed structs or enums: the widths, not the labels.
        let ew = self.decl_elem_width(dt).filter(|&ew| ew > 1 && ew < width)?;
        width
            .is_multiple_of(ew)
            .then(|| (vec![(i64::from(width / ew) - 1, 0), (i64::from(ew) - 1, 0)], false))
    }

    /// §7.4.5, §11.6.1: the width of an element of a local unpacked array of
    /// an integral type.
    pub(super) fn local_array_elem_width(&self, h: &HierarchicalIdentifier) -> Option<u32> {
        let (first, width) = self.local_array_elem(h)?;
        let dt = self.local_array_types.get(&first)?;
        (width > 0 && !self.decl_is_real(dt, None) && !self.decl_is_string(dt, None))
            .then_some(width)
    }

    /// §7.4.1, §11.6.1: the width of the packed element that `base[index]`
    /// selects inside an element of an unpacked array (`d[0][1]` on
    /// `logic [1:0][8:0] d [2]` is 9 bits).
    pub(super) fn unpacked_elem_select_width(
        &self,
        base: &Expression,
        index: &Expression,
    ) -> Option<u32> {
        let (depth, (dims, _)) = self.unpacked_elem_select_depth(base, index)?;
        let (_, idxs) = self.flatten_index_chain_exprs(base, index)?;
        let bits: i64 = dims[idxs.len() - depth..]
            .iter()
            .map(|(l, r)| (l - r).abs() + 1)
            .product();
        u32::try_from(bits).ok()
    }

    /// §7.4.1: the packed dimensions of an element of the unpacked array
    /// `hier`, outermost first, down to single bits, and whether their range
    /// labels are the declared ones. `packed_full_dims` lists the packed
    /// ARRAY dimensions; a packed struct element adds none, so when the
    /// element (`elem_w` bits) is wider than their product the rest is one
    /// more dimension of that width. When no dimensions are recorded (a
    /// single `[N-1:0]` range, or any range of a typedef-named struct type)
    /// the packed element width still gives the shape, but not whether the
    /// range is `[N-1:0]`, `[0:N-1]` or offset, so the labels are not known.
    fn elem_packed_dims(
        &self,
        hier: &HierarchicalIdentifier,
        elem_w: Option<u32>,
    ) -> Option<ElemPackedDims> {
        let (mut dims, labelled) = match self.packed_full_dims_of(hier) {
            Some(d) => (d.to_vec(), true),
            None => {
                let (ew, w) = (self.packed_elem_width_of(hier)?, elem_w?);
                if ew <= 1 || w <= ew || !w.is_multiple_of(ew) {
                    return None;
                }
                (vec![(i64::from(w / ew) - 1, 0)], false)
            }
        };
        if let Some(w) = elem_w.map(i64::from) {
            let count: i64 = dims.iter().map(|(l, r)| (l - r).abs() + 1).product();
            if count > 0 && w > count && w % count == 0 {
                dims.push((w / count - 1, 0));
            }
        }
        Some((dims, labelled))
    }

    /// True for a chain `base[index]` over an unpacked array of three or
    /// more dimensions where no constant prefix of the indices names a
    /// stored element (`a3[i][j][k]`, `a3[i][j][k][b]`): elements are
    /// separate signals reached by their flat names, and a run-time index
    /// has none.
    pub(super) fn nd_chain_names_no_element(&self, base: &Expression, index: &Expression) -> bool {
        let Some((hier, idxs)) = self.flatten_index_chain_exprs(base, index) else {
            return false;
        };
        let n = idxs.len();
        if n < 2 || !self.is_multi_dim_array(hier) || self.arrays_2d_entry(hier).is_some() {
            return false;
        }
        if self.multi_dim_elem_signal_id(base, index).is_some() {
            return false;
        }
        !(1..n).any(|k| match Self::chain_prefix(base, n - 1 - k) {
            Some(Expression {
                kind: ExprKind::Index { expr, index },
                ..
            }) => self.multi_dim_elem_signal_id(expr, index).is_some(),
            _ => false,
        })
    }

    /// A literal with x or z bits (`'x`, `2'b1z`), possibly parenthesized.
    pub(super) fn is_xz_literal(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(n) => self.eval_number_static(n).is_some_and(|v| v.has_xz()),
            ExprKind::Paren(i) => self.is_xz_literal(i),
            _ => false,
        }
    }

    /// The node `strip` `Index` levels below `e` (`e` itself for 0).
    fn chain_prefix(e: &Expression, strip: usize) -> Option<&Expression> {
        let mut cur = e;
        for _ in 0..strip {
            let ExprKind::Index { expr, .. } = &cur.kind else {
                return None;
            };
            cur = expr;
        }
        Some(cur)
    }

    /// Read `base[index]` whose first `depth` indices name an unpacked
    /// element and the rest select a packed element inside it: the element
    /// through its own read path, then a constant or run-time slice of it.
    pub(super) fn compile_unpacked_elem_packed_select(
        &mut self,
        base: &Expression,
        index: &Expression,
        depth: usize,
        dims: &[(i64, i64)],
    ) -> Option<RegId> {
        let (_, idxs) = self.flatten_index_chain_exprs(base, index)?;
        let packed_idxs = &idxs[depth..];
        let counts: Vec<i64> = dims.iter().map(|(l, r)| (l - r).abs() + 1).collect();
        let width = u32::try_from(counts[packed_idxs.len()..].iter().product::<i64>()).ok()?;
        let elem_expr = Self::chain_prefix(base, idxs.len() - depth - 1)?;
        let elem = self.compile_expr(elem_expr, 0)?;
        // §11.5.1: an x/z index reads x. `eval_const_expr` folds an x/z
        // literal to 0, so such an index is never taken as a constant; the
        // run-time path below carries the x through the offset.
        let consts: Option<Vec<i64>> = packed_idxs
            .iter()
            .map(|e| {
                (!self.is_xz_literal(e))
                    .then(|| self.eval_const_self(e).map(i64::from))
                    .flatten()
            })
            .collect();
        if let Some(consts) = consts {
            let dest = self.alloc_reg();
            match Self::packed_chain_offset(dims, &consts) {
                Some((lo, w)) => self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(dest, elem, lo + w - 1, lo))),
                // §11.5.1: an index outside the declared range reads x.
                None => self.emit(Insn::LoadConst(dest, Box::new(Value::new(width)))),
            }
            return Some(dest);
        }
        let mut idx_regs = Vec::with_capacity(packed_idxs.len());
        for e in packed_idxs {
            idx_regs.push((*e, self.compile_expr(e, 0)?));
        }
        let lo_reg = self.emit_packed_chain_offset(dims, idx_regs, false)?;
        Some(self.emit_dyn_slice(elem, lo_reg, width))
    }

    /// The base's registered packed ELEMENT width (>1), if it is a
    /// multi-dimensional packed vector (`logic [3:0][7:0] x`).
    /// True when `hier` names a packed MULTI-DIMENSIONAL signal, regardless of
    /// its element width. `packed_elem_width_of` answers "how wide is an
    /// element, if that width changes codegen" and so drops unit-width
    /// elements; callers that need "is this a packed array at all" — where a
    /// further select indexes INSIDE an element — must use this instead.
    pub(super) fn is_packed_multi_dim(&self, hier: &HierarchicalIdentifier) -> bool {
        if self.names_inlined_local(hier) {
            return false;
        }
        let raw = Self::hier_raw_name(hier);
        self.packed_elem_widths
            .and_then(|m| {
                self.packed_shape_at(m, &raw).copied().or_else(|| {
                    hier.path
                        .last()
                        .and_then(|s| m.get(s.name.name.as_str()).copied())
                })
            })
            .is_some()
    }

    /// §13.4, §13.5: a bare name that an inlined subroutine binds to one of
    /// its own formals or locals (a VM register) names that variable, not
    /// the design signal of the same name, so the design's packed-geometry
    /// tables do not describe it. Top-level signals are keyed by their bare
    /// name, so without this check `key_out[66:62]` on a function's
    /// `logic [127:0] key_out` took the element layout of a top-level
    /// `logic [1:0][3:0][127:0] key_out` and selected whole elements. A
    /// local's own packed layout is on file in `local_var_elem` and
    /// `local_packed_types`.
    pub(super) fn names_inlined_local(&self, hier: &HierarchicalIdentifier) -> bool {
        !self.inlining_stack.is_empty()
            && hier.root.is_none()
            && hier.path.len() == 1
            && self
                .local_var_regs
                .contains_key(hier.path[0].name.name.as_str())
    }

    /// §7.4.1: the dimension that a select of `base` (`t[..]`, `t3[1][..]`)
    /// indexes, when `base` roots in a register-backed local, with the
    /// local's register. `Ok(None)` when the select is of bits (a vector, or
    /// below the last dimension), else the dimension as
    /// `packed_type_range_shape` gives it, or the bail site when the local's
    /// type does not say. The outermost dimension is `[n-1:0]` wherever a
    /// local's element width is recorded (each site bails otherwise).
    fn local_select_dim(&self, base: &Expression) -> Option<(RegId, LocalDim)> {
        let mut root = base;
        let mut layers = 0usize;
        while let ExprKind::Index { expr, .. } = &root.kind {
            root = expr;
            layers += 1;
        }
        let ExprKind::Ident(h) = &root.kind else {
            return None;
        };
        let (reg, width) = self.local_var_reg_of(h)?;
        let name = h.path[0].name.name.as_str();
        if self.local_var_is_string.contains(name)
            || self.local_var_is_real.contains(name)
            || self.local_var_array.contains_key(name)
            || self.local_array_regs.contains_key(name)
        {
            return None;
        }
        let Some(ew) = self.local_var_elem.get(name).copied().filter(|&ew| ew > 1) else {
            return Some((reg, Ok(None)));
        };
        if layers == 0 {
            return Some((reg, Ok(Some((i64::from(width / ew), ew, true)))));
        }
        let Some(dt) = self.local_packed_types.get(&reg) else {
            return Some((reg, Err("local_packed_range_shape")));
        };
        Some((reg, self.packed_type_range_shape(dt, layers, 0)))
    }

    /// §7.4.1, §11.5.1: a part-select `base[..]` that selects ELEMENTS of a
    /// register-backed packed local (`logic [7:0][3:0] t;` declared in the
    /// compiled block or an inlined subroutine): the element count of the
    /// selected dimension, the width of one element and the local's
    /// register, or the bail site when the compiled path cannot place it.
    /// None when `base` is no such local, or when the part-select is of
    /// bits.
    pub(super) fn local_packed_range_shape(
        &self,
        base: &Expression,
    ) -> Option<Result<(i64, u32, RegId), &'static str>> {
        match self.local_select_dim(base)? {
            (_, Ok(None)) => None,
            (reg, Ok(Some((count, ew, true)))) => Some(Ok((count, ew, reg))),
            (_, Ok(Some(_))) => Some(Err("local_packed_range_labels")),
            (_, Err(site)) => Some(Err(site)),
        }
    }

    /// §7.4.1, §11.5.1, §11.6.1: the width of one element that a select of
    /// `base` (`base[i]`, `base[a:b]`, `base[i +: n]`) takes, when `base`
    /// roots in a register-backed local: the element width of the dimension
    /// it indexes, or 1 for a select of bits. The width helpers size these
    /// selects as the compiled read takes them; sized by bits, `t[3:2]` on
    /// `logic [7:0][3:0] t` was two bits wide in an expression and its high
    /// bits were cut before an operator such as `**` or `>>`.
    pub(super) fn local_select_elem_width(&self, base: &Expression) -> Option<u32> {
        match self.local_select_dim(base)?.1 {
            Ok(Some((_, ew, _))) => Some(ew),
            Ok(None) => Some(1),
            Err(_) => None,
        }
    }

    /// The dimension a select takes in a value of packed type `dt` after
    /// `layers` indices, as for `local_select_dim`: its element count, the
    /// width of one element, and whether it is written `[n-1:0]`.
    fn packed_type_range_shape(
        &self,
        dt: &crate::ast::types::DataType,
        layers: usize,
        depth: u32,
    ) -> LocalDim {
        use crate::ast::types::DataType;
        let (Some(params), Some(types)) = (self.params, self.typedef_types) else {
            return Err("local_packed_range_shape");
        };
        // A vector's dimensions, down to its bits.
        if let Some(dims) = crate::compiler::elaborate::packed_full_dims_chained(dt, params, types)
        {
            if dims.len() <= layers + 1 {
                return Ok(None);
            }
            let (l, r) = dims[layers];
            let ew = dims[layers + 1..]
                .iter()
                .try_fold(1u64, |n, (l, r)| n.checked_mul(l.abs_diff(*r) + 1))
                .and_then(|w| u32::try_from(w).ok())
                .ok_or("local_packed_range_width")?;
            return Ok(Some((l.abs_diff(r) as i64 + 1, ew, l >= r && r == 0)));
        }
        // An array of packed structs or enums (`s_t [1:0][3:0] a`): the
        // declared dimensions, then those of the type it names. Below the
        // last of them a select is of a struct's or enum's bits.
        let DataType::TypeReference {
            name, dimensions, ..
        } = dt
        else {
            return match self.decl_elem_width(dt) {
                Some(ew) if ew > 1 => Err("local_packed_range_shape"),
                _ => Ok(None),
            };
        };
        if layers < dimensions.len() {
            let mut rest = dt.clone();
            if let DataType::TypeReference { dimensions, .. } = &mut rest {
                dimensions.drain(..layers);
            }
            let width = self.decl_width(&rest);
            let ew = self
                .decl_elem_width(&rest)
                .filter(|&ew| ew > 0 && width > 0 && width % ew == 0)
                .ok_or("local_packed_range_width")?;
            let normalized = !self.decl_outer_dim_unnormalized(&rest);
            return Ok(Some((i64::from(width / ew), ew, normalized)));
        }
        match self.typedef_entry(types, name, None) {
            Some((_, next)) if depth < 16 => {
                self.packed_type_range_shape(next, layers - dimensions.len(), depth + 1)
            }
            _ => Err("local_packed_range_shape"),
        }
    }

    /// §7.4.1, §11.5.1: an element select below the outermost dimension of
    /// a register-backed array of packed structs or enums (`sb[1][i]` on
    /// `s_t [1:0][3:0] sb`). `compile_typed_packed_chain` chains a vector's
    /// dimensions; these have none to chain, so `[i]` was taken as a bit of
    /// the outer element.
    pub(super) fn compile_local_struct_elem_chain(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<RegId> {
        let mut root = base;
        let mut layers = 0usize;
        while let ExprKind::Index { expr, .. } = &root.kind {
            root = expr;
            layers += 1;
        }
        let ExprKind::Ident(h) = &root.kind else {
            return None;
        };
        if layers == 0 {
            return None;
        }
        let (reg, _) = self.local_var_reg_of(h)?;
        let dt = self.local_packed_types.get(&reg)?.clone();
        let types = self.typedef_types?;
        let params = self.params?;
        if crate::compiler::elaborate::packed_full_dims_chained(&dt, params, types).is_some() {
            return None;
        }
        let (count, ew) = match self.packed_type_range_shape(&dt, layers, 0) {
            Ok(None) => return None,
            Ok(Some((count, ew, true))) => (count, ew),
            Ok(Some(_)) => {
                self.bail("local_packed_range_labels");
                return None;
            }
            Err(site) => {
                self.bail(site);
                return None;
            }
        };
        let lanes = u64::try_from(count).ok()?;
        let value = self.compile_expr(base, 0)?;
        let idx = self.compile_expr(index, 0)?;
        let default = if crate::compiler::elaborate::is_type_two_state_resolved(&dt, types) {
            Value::zero(ew)
        } else {
            Value::all_x(ew)
        };
        let dest = self.alloc_reg();
        self.emit(Insn::LoadConst(dest, Box::new(default)));
        let (valid, _) = self.local_lane_in_bounds(index, idx, 0, lanes);
        let skip = self.insns.len();
        self.emit(Insn::BranchIfFalse(valid, 0));
        let ew_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            ew_reg,
            Box::new(Value::from_u64(u64::from(ew), 32)),
        ));
        let lo = self.alloc_reg();
        self.emit(Insn::Mul(lo, idx, ew_reg));
        self.emit(Insn::Resize(lo, 32));
        let ewm1 = self.alloc_reg();
        self.emit(Insn::LoadConst(
            ewm1,
            Box::new(Value::from_u64(u64::from(ew - 1), 32)),
        ));
        let hi = self.alloc_reg();
        self.emit(Insn::Add(hi, lo, ewm1));
        self.emit(Insn::Resize(hi, 32));
        self.emit(Insn::RangeSelect(RangeSelectData::boxed(
            dest, value, hi, lo,
        )));
        self.insns[skip] = Insn::BranchIfFalse(valid, self.insns.len() as u32);
        Some(dest)
    }

    /// §7.4.1, §11.5.1: a part-select of the elements of a register-backed
    /// packed local (`t[3:2]`, `t[i +: 2]`, `t3[1][2:1]`). The design's
    /// packed tables describe signals, not locals, so the generic arm took
    /// the bounds as bits: `t[3:2]` on `logic [7:0][3:0] t` read two bits
    /// instead of two elements. Constant bounds out of the dimension, and
    /// bounds that do not fold, are the interpreter's.
    pub(super) fn compile_local_packed_range(
        &mut self,
        base: &Expression,
        left: &Expression,
        right: &Expression,
        kind: RangeKind,
    ) -> Option<RegId> {
        let (count, ew, reg) = match self.local_packed_range_shape(base)? {
            Ok(shape) => shape,
            Err(site) => {
                self.bail(site);
                return None;
            }
        };
        let value = self.compile_expr(base, 0)?;
        let dest = self.alloc_reg();
        let slice = |me: &mut Self, lo: i64, hi: i64| -> Option<RegId> {
            if lo < 0 || hi >= count {
                me.bail("local_packed_range_oob");
                return None;
            }
            let (lo, hi) = (lo as u32 * ew, (hi as u32 + 1) * ew - 1);
            me.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                dest, value, hi, lo,
            )));
            Some(dest)
        };
        if kind == RangeKind::Constant {
            let (Some(l), Some(r)) = (self.eval_const_bound(left), self.eval_const_bound(right))
            else {
                self.bail("local_packed_range_dyn");
                return None;
            };
            return slice(self, l.min(r), l.max(r));
        }
        let Some(width) = self.eval_const_expr(right).filter(|&w| w > 0) else {
            self.bail("RangeSelect_width_nonconst");
            return None;
        };
        let up = kind == RangeKind::IndexedUp;
        let n = i64::from(width);
        if let Some(c) = self.fold_const(left).and_then(|v| v.to_i64()) {
            return if up {
                slice(self, c, c.saturating_add(n - 1))
            } else {
                slice(self, c.saturating_sub(n - 1), c)
            };
        }
        let total = width.checked_mul(ew)?;
        // §11.5.1: an index whose elements all lie outside the dimension,
        // or an x or z index, reads the default value: x, or 0 for a
        // 2-state local.
        let two_state = self.local_packed_types.get(&reg).is_some_and(|dt| {
            self.typedef_types.is_some_and(|types| {
                crate::compiler::elaborate::is_type_two_state_resolved(dt, types)
            })
        });
        let default = if two_state {
            Value::zero(total)
        } else {
            Value::new(total)
        };
        self.emit(Insn::LoadConst(dest, Box::new(default)));
        // The bit offset below is 32 bits wide: it is formed only for an
        // index that leaves at least one element in range (`-(n-1)..count`
        // for `+:`, `0..count+n-1` for `-:`), so it cannot wrap.
        let idx = self.compile_expr(left, 0)?;
        let lo = if up { 1 - n } else { 0 };
        let lanes = u64::try_from(count + n - 1).ok()?;
        let (valid, wide) = self.local_lane_in_bounds(left, idx, lo, lanes);
        let skip = self.insns.len();
        self.emit(Insn::BranchIfFalse(valid, 0));
        // An upward range starts at the first bit of element `idx`, a
        // downward one at its last bit.
        let bit = self.emit_slot_bit(wide, ew, if up { 0 } else { ew - 1 });
        self.emit(Insn::Resize(bit, 32));
        self.emit(Insn::SetSigned(bit));
        self.emit(Insn::RangeSelectW(RangeSelectWData::boxed(
            dest, value, bit, total, up,
        )));
        // The elements out of range read as the default value too.
        if two_state {
            self.emit(Insn::DropXz(dest));
        }
        self.insns[skip] = Insn::BranchIfFalse(valid, self.insns.len() as u32);
        Some(dest)
    }

    pub(super) fn packed_elem_width_of(&self, hier: &HierarchicalIdentifier) -> Option<u32> {
        if self.names_inlined_local(hier) {
            return None;
        }
        let raw = Self::hier_raw_cow(hier);
        let top_rest = self.top_module_name.as_ref()
            .and_then(|top| raw.strip_prefix(top.as_str()).and_then(|s| s.strip_prefix('.')));
        let rooted = hier.root.is_some() || top_rest.is_some();
        let raw = top_rest.unwrap_or(raw.as_ref());
        self.packed_elem_widths
            .and_then(|m| {
                self.packed_shape_at(m, raw)
                    .copied()
                    // Inside an inlined instance the name is spelled bare
                    // while the table holds it under the instance path.
                    .or_else(|| {
                        if rooted { return None; }
                        self.scope_hint
                            .as_ref()
                            .and_then(|sc| with_dotted(sc, &raw, |k| m.get(k).copied()))
                    })
                    // The bare-leaf fallback is for a SINGLE-segment name only.
                    // Applying it to `inp.sram_renA` (a packed-struct member
                    // of a port) matched an unrelated `logic [3:0][1:0]
                    // sram_renA` declared in another module, and the
                    // member's bit-select compiled as that array's two-bit
                    // element select: bits 2 and 3 read x.
                    .or_else(|| {
                        if hier.path.len() != 1 {
                            return None;
                        }
                        hier.path
                            .last()
                            .and_then(|s| m.get(s.name.name.as_str()).copied())
                    })
            })
            .filter(|&w| w > 1)
    }

    /// §7.4.1: physical LSB offset of declared bit index 0 does not exist for
    /// a non-zero-based vector — `logic [3:1] w` stores declared bit 1 at
    /// physical offset 0. Returns the declared range's LOW bound when it is
    /// non-zero (descending ranges only; ascending is handled elsewhere), so
    /// write emission can rebase declared indices the way the read path
    /// already does. Every `*AssignRange`/`*AssignBitDyn` the compiler emits
    /// carries PHYSICAL offsets by contract — the interpreter and the JIT
    /// both index raw bits.
    /// Emit `idx_reg - declared_low_bound` when the vector is non-zero-based;
    /// pass-through otherwise. Used by every dynamic-index WRITE emission.
    pub(super) fn emit_rebased_index(
        &mut self,
        hier: &HierarchicalIdentifier,
        idx_reg: RegId,
    ) -> RegId {
        let base_lo = self.declared_low_bound(hier);
        if base_lo == 0 {
            return idx_reg;
        }
        // §7.4.1: a signed negative label must stay negative against the
        // (32-bit) low-bound constant. `compile_expr` yields a narrow signed
        // index; widening it sign-extends so `i - R` lands on the physical
        // bit (e.g. `s[base+:9]` at base=-10 on `[81:-15]` strikes bits
        // 5..13, not 517..525 from reading the narrow index unsigned).
        let wide = self.alloc_reg();
        self.emit(Insn::MoveResize(wide, idx_reg, 32));
        let base_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            base_reg,
            Box::new(Value::from_u64(base_lo as u64, 32)),
        ));
        let adj = self.alloc_reg();
        self.emit(Insn::Sub(adj, wide, base_reg));
        self.emit(Insn::SetSigned(adj));
        adj
    }

    pub(super) fn declared_low_bound(&self, hier: &HierarchicalIdentifier) -> i64 {
        self.packed_outer_dim(hier)
            .map(|(dl, dr)| dl.min(dr))
            .unwrap_or(0)
    }

    /// ASCENDING declared range (`logic [0:23]`): bit/part labels mirror
    /// against the right bound — the low-bound rebase the emitted insns use
    /// cannot express that, so such selects must run on the AST interpreter.
    pub(super) fn dim_is_ascending(d: Option<(i64, i64)>) -> bool {
        matches!(d, Some((l, r)) if l < r)
    }

    /// Trailing bit/part select whose base is an Index CHAIN over a signal
    /// whose packed dims need label mapping — an ELEMENT of an unpacked
    /// collection declared `logic [31:8]`/`logic [0:23]` style, or a packed
    /// element under such an inner dim. The emitted select/store insns index
    /// raw physical bits, so these shapes must bail to the AST interpreter
    /// (which maps labels via `select_base_elem_dim`).
    fn elem_chain_needs_ast(&self, base: &Expression) -> bool {
        let mut cur = base;
        let mut layers = 0usize;
        while let ExprKind::Index { expr: inner, .. } = &cur.kind {
            cur = inner;
            layers += 1;
        }
        if layers == 0 {
            return false;
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return false;
        };
        if self.names_inlined_local(h) {
            return false;
        }
        let needs = |d: &(i64, i64)| d.0 < d.1 || d.0.min(d.1) != 0;
        if self.local_array_elem(h).is_some() {
            return self
                .local_array_elem_dims(h)
                .is_some_and(|(dims, labelled)| {
                    !labelled || dims.get(layers - 1).is_some_and(needs)
                });
        }
        let raw = Self::hier_raw_name(h);
        let leaf = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
        let Some(dims) = self
            .packed_full_dims
            .and_then(|m| m.get(raw.as_str()).or_else(|| m.get(leaf)))
        else {
            return false;
        };
        let is_coll = |n: &str| -> bool {
            self.array_first_id.is_some_and(|m| m.contains_key(n))
                || self.multi_dim_arrays.is_some_and(|s| s.contains(n))
                || self.dynamic_arrays.is_some_and(|s| s.contains(n))
                || self.queue_vars.is_some_and(|s| s.contains(n))
                || self.assoc_arrays.is_some_and(|m| m.contains_key(n))
        };
        if is_coll(raw.as_str()) || is_coll(leaf) {
            // The exact unpacked depth is not knowable here — be
            // conservative: any mapping dim forces the AST path.
            dims.iter().any(needs)
        } else {
            dims.get(layers).is_some_and(needs)
        }
    }

    /// Combined guard for the plain bit/range select and store arms: bail
    /// when the base needs a label mapping those arms do not emit. A packed
    /// multi-D Ident base is excluded — its element machinery normalizes
    /// slots itself (including ascending outer dims).
    /// §7.4.1 declared dimension of whatever a select applies to: the vector
    /// itself for `sig[..]`, or the ELEMENT an index chain lands on for
    /// `sig[i][..]`. `None` when the layout is not on file, which leaves the
    /// historical zero-based reading in place.
    pub(super) fn sel_base_dim(&self, base: &Expression) -> Option<(i64, i64)> {
        let mut cur = base;
        let mut layers = 0usize;
        while let ExprKind::Index { expr: inner, .. } = &cur.kind {
            cur = inner;
            layers += 1;
        }
        if let Some((_, m)) = self.formal_member_of(cur) {
            return match &m.elems {
                Some(dims) => dims.get(layers).copied(),
                None if layers == 0 => m.dim,
                None => None,
            };
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        if self.local_array_elem(h).is_some() {
            let (dims, labelled) = self.local_array_elem_dims(h)?;
            return dims.get(layers.checked_sub(1)?).filter(|_| labelled).copied();
        }
        let dims = self.packed_full_dims_of(h)?;
        if layers == 0 {
            return dims.first().copied();
        }
        if self.is_multi_dim_array(h) {
            return None;
        }
        // §7.4.1, §7.4.2: one index into a 1-D unpacked array of plain
        // vectors lands on an element, and the select applies to that
        // element's one packed range (`logic [0:7] arr [4]; arr[i][2]`).
        // Only a range whose labels need mapping is returned: a `[N-1:0]`
        // element keeps the zero-based reading it always had. Stores into
        // such elements stay on the interpreter (`sel_base_needs_ast`),
        // which maps the label the same way.
        if let Some(name) = self.lookup_array_name(h) {
            let &[dim] = dims else {
                return None;
            };
            let count = dim.0.abs_diff(dim.1) + 1;
            let elem_w = self.arrays.get(&name)?.2;
            let maps = dim.0 < dim.1 || dim.0.min(dim.1) != 0;
            return (layers == 1
                && maps
                && count == u64::from(elem_w)
                && self.packed_elem_width_of(h).is_none())
            .then_some(dim);
        }
        dims.get(layers).copied()
    }

    /// §7.4.1, §7.4.2: the packed range of the element `base` names when it
    /// is one index into a 1-D unpacked array whose elements' labels need
    /// mapping (`logic [0:7] q [4]; q[i]`), as `sel_base_dim` hands it out.
    /// Selects of such an element compile only with that range.
    pub(super) fn mapped_array_elem(&self, base: &Expression) -> Option<(i64, i64)> {
        let ExprKind::Index { expr, .. } = &base.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &expr.kind else {
            return None;
        };
        if self.formal_struct_member(expr).is_some() || self.lookup_array_name(h).is_none() {
            return None;
        }
        self.sel_base_dim(base)
    }

    /// A constant label of a select of such an element, at its own width and
    /// sign (§11.6.1). `None` when it does not fold, or lies 2^62 or more
    /// from 0.
    pub(super) fn elem_label(&self, e: &Expression) -> Option<i64> {
        let c = i64::try_from(self.fold_self_index(e)?).ok()?;
        (c.unsigned_abs() < 1 << 62).then_some(c)
    }

    /// §11.5.1: whether the run-time label `index` of a select of such an
    /// element maps exactly into the select's slot. `BitSelect` reads a slot
    /// past 2^32 as a lower bit and `RangeSelectW` reads its base as 32-bit
    /// signed, so the slot has to be exact at 32 bits: the element has no
    /// negative label and the index is 32 bits or narrower, and for a
    /// part-select an unsigned 32-bit index is out too, since its base can
    /// wrap to just past the element (`logic [0:7] m [2]; logic [31:0] k =
    /// '1; m[0][k +: 2]` read label 0 as label 2^32).
    pub(super) fn elem_slot_exact(
        &mut self,
        d: (i64, i64),
        index: &Expression,
        part: bool,
    ) -> bool {
        let w = self.lrm_self_width(index);
        d.0.min(d.1) >= 0
            && (w < 32 || w == 32 && (!part || self.expr_signedness(index) == Some(true)))
    }

    /// §7.4.3, §11.5.1: a part-select picks whole ELEMENTS of the declared
    /// dimension that follows the indices already applied — `a[1:0]` on
    /// `logic [3:0][7:0] a` is two 8-bit elements, and `a[0][5:0]` on
    /// `logic [3:0][5:0][7:0] a` is six of them, 48 bits, not bits 5..0.
    /// Returns that dimension and the width in bits of one of its elements,
    /// for a packed variable or packed-struct member and for an element of a
    /// one- or two-dimensional unpacked array. None when the select addresses
    /// single bits (the last dimension) or the layout is not on file; those
    /// keep their bit-level paths.
    pub(super) fn part_select_elem(&self, base: &Expression) -> Option<((i64, i64), u32)> {
        let mut cur = base;
        let mut layers = 0usize;
        while let ExprKind::Index { expr: inner, .. } = &cur.kind {
            cur = inner;
            layers += 1;
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        let local = self.local_array_elem(h).map(|(_, w)| w);
        if local.is_none()
            && (self.formal_struct_member(cur).is_some()
                || self.frame_bound_target(base)
                || self.is_assoc_target(h)
                || self.collection_store_denied(h))
        {
            return None;
        }
        // Unpacked indices come first and select a whole stored element.
        let (depth, total) = if let Some(w) = local {
            (1, w)
        } else if let Some((_, shape)) = self.arrays_2d_entry(h) {
            (2, shape.2)
        } else if self.is_multi_dim_array(h) {
            return None;
        } else if let Some(name) = self.lookup_array_name(h) {
            (1, self.arrays.get(&name)?.2)
        } else {
            let total = match self.lookup_signal_id(h) {
                Some(id) => self.signal_widths[id],
                None => self.packed_struct_member_target(h)?.2,
            };
            (0, total)
        };
        let level = layers.checked_sub(depth)?;
        // A plain vector selects bits; skip the layout copy below.
        if depth == 0
            && self.packed_elem_width_of(h).is_none()
            && self
                .packed_full_dims_of(h)
                .is_none_or(|d| d.len() <= level + 1)
        {
            return None;
        }
        let (dims, labelled) = if local.is_some() {
            self.local_array_elem_dims(h)?
        } else {
            self.elem_packed_dims(h, Some(total))?
        };
        // Without the declared labels only the widths are known, which is
        // enough for the outermost dimension of a variable — its select
        // arms assume `[N-1:0]` already — but not to place a deeper slice.
        if !labelled && layers > 0 {
            return None;
        }
        let counts: Vec<u64> = dims
            .iter()
            .map(|&(l, r)| (l.max(r) - l.min(r) + 1) as u64)
            .collect();
        if dims.len() <= level + 1 || counts.iter().product::<u64>() != u64::from(total) {
            return None;
        }
        let stride = u32::try_from(counts[level + 1..].iter().product::<u64>()).ok()?;
        (stride > 1).then_some((dims[level], stride))
    }

    /// Did a select base compile to nothing but an interpreter call?
    ///
    /// An identifier the compiler cannot resolve reaches `emit_expr_fallback`,
    /// which asks the AST interpreter for one scalar. That is right for a
    /// scalar, and silently wrong for an AGGREGATE: a class property holding
    /// an unpacked array evaluates to a single value, and selecting an element
    /// or a bit of that read 0 rather than the element — `bk.arr[i]` inside an
    /// `always` block accumulated nothing while `$display` of the same
    /// expression printed the right number, because the display goes through
    /// the interpreter, which walks the whole select.
    ///
    /// The interpreter evaluates the entire select correctly, and the base was
    /// already going to enter it once, so handing it the whole expression
    /// costs the same one call.
    pub(super) fn sel_base_is_interpreted(&self, from: usize, base: &Expression) -> bool {
        matches!(
            base.kind,
            ExprKind::Ident(_) | ExprKind::MemberAccess(_)
        ) && self.insns[from..]
            .iter()
            .any(|i| matches!(i, Insn::EvalExprFallback(..)))
    }

    pub(super) fn sel_base_needs_ast(&self, base: &Expression) -> bool {
        match &base.kind {
            ExprKind::Ident(h) => {
                self.packed_elem_width_of(h).filter(|&w| w > 1).is_none()
                    && Self::dim_is_ascending(self.packed_outer_dim(h))
            }
            ExprKind::Index { .. } => self.elem_chain_needs_ast(base),
            _ => false,
        }
    }
}
