//! Assignment targets: packed paths, nonblocking, blocking and continuous assignments.

use super::*;
use super::instructions::RangeSelectData;

impl<'a> BytecodeCompiler<'a> {
    /// Resolve `arr[i].m` into the operands an array-range store needs:
    /// (array, index reg, hi reg, lo reg, value resized to the member width).
    /// An indexed base keeps the lvalue a `MemberAccess` node — only the bare
    /// `s.m` form collapses to a dotted `Ident` — so both the NBA and the
    /// blocking arm land here. Shared so the two cannot drift apart, which
    /// this member/container pair has done twice.
    ///
    /// Emits the index and constant loads, so a `None` after that point would
    /// leave dead insns behind; every caller bails the whole block on `None`,
    /// which discards them.
    fn packed_array_member_store(
        &mut self,
        base: &Expression,
        member: &str,
        val_reg: RegId,
    ) -> Option<(Box<ArrayOperand>, RegId, RegId, RegId, RegId)> {
        let ExprKind::Index {
            expr: arr_expr,
            index,
        } = &base.kind
        else {
            return None;
        };
        let ExprKind::Ident(hier) = &arr_expr.kind else {
            return None;
        };
        let (_, layout) = self.packed_struct_layout_for_hier(hier)?;
        let f = layout.get(member)?;
        let (off, mw) = (f.offset, f.width);
        if mw == 0 {
            return None;
        }
        let name = self.lookup_array_name(hier)?;
        let idx_reg = self.compile_expr(index, 0)?;
        let resized = self.alloc_reg();
        self.emit(Insn::Move(resized, val_reg));
        self.emit(Insn::Resize(resized, mw));
        let hi_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            hi_reg,
            Box::new(Value::from_u64((off + mw - 1) as u64, 32)),
        ));
        let lo_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            lo_reg,
            Box::new(Value::from_u64(off as u64, 32)),
        ));
        let (array, idx_reg) = self.array_operand_index(name, Some(index), idx_reg)?;
        Some((array, idx_reg, hi_reg, lo_reg, resized))
    }

    /// §7.4.1, §7.2.1, §7.4.6: a store to a member of a selected element of
    /// a packed array of packed structs (`next[i].cause = v`,
    /// `next[i].n.q <= v`). The elements are structs, so the array's packed
    /// dimensions stop at the element and `packed_path_dyn_range` cannot
    /// place the member. Its low bit is the element's place in the declared
    /// range (either direction, any base) times the element width, plus the
    /// member's offset in the element. A constant index is one static range;
    /// a run-time one is checked against the range first, and an index
    /// outside it, or with an x or z bit, writes nothing (§7.4.6). These
    /// stores used to send their statement, and any loop around it, to the
    /// interpreter.
    ///
    /// An output port connected to such a member (`.o(bus[0].m)`) is the same
    /// store, under the `$root`-marked name of the connected signal.
    ///
    /// On failure nothing is left behind: the instruction stream, register
    /// counter and bail reason are restored, as in `try_packed_path`.
    fn try_packed_elem_member_store(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        nba: bool,
    ) -> bool {
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let saved_reason = self.bail_reason;
        if self.packed_elem_member_store(lhs, val_reg, nba).is_some() {
            return true;
        }
        self.truncate_insns(start);
        self.next_reg = start_reg;
        self.bail_reason = saved_reason;
        false
    }

    fn packed_elem_member_store(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        nba: bool,
    ) -> Option<()> {
        let (hier, _, index, member) = Self::elem_member_parts(lhs)?;
        if self.frame_bound_target(lhs)
            || self.names_inlined_local(hier)
            || self.lookup_array_name(hier).is_some()
            || self.is_multi_dim_array(hier)
        {
            return None;
        }
        let (id, key) = self.signal_and_declared_name(hier)?;
        let (dim, ew, f) = self.packed_elem_member(id, &key, &member)?;
        let count = dim.0.abs_diff(dim.1) + 1;
        let two_state = self.packed_member_store_two_state(id, &key, &member)?;
        let resized = self.alloc_reg();
        self.emit(Insn::Move(resized, val_reg));
        self.emit(Insn::Resize(resized, f.width));
        if two_state && !self.stored_value_two_state(resized) {
            self.emit(Insn::DropXz(resized));
        }
        let sig = as_sig_id(id);
        // §6.6.1: with unresolved drivers, a constant expression selects its
        // element at run time: a store to that element alone would change the
        // order in which the drivers run.
        let label = if self.unresolved_drivers {
            self.plain_const_index(index)
        } else {
            self.const_elem_label(index)
        };
        if !self.is_xz_literal(index)
            && let Some(label) = label
        {
            let phys = Self::label_to_phys(dim, label);
            if phys >= 0 && (phys as u64) < count {
                let lo = u32::try_from(phys)
                    .ok()?
                    .checked_mul(ew)?
                    .checked_add(f.offset)?;
                let hi = lo + f.width - 1;
                self.emit(if nba {
                    Insn::NbaAssignRange(NbaAssignRangeData::boxed(sig, hi, lo, resized))
                } else {
                    Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(sig, hi, lo, resized))
                });
            }
            return Some(());
        }
        if self.lrm_self_width(index) > 64 {
            return None;
        }
        let slot = self.compile_packed_store_slot(index, dim)?;
        let pos = self.alloc_reg();
        self.emit(Insn::Move(pos, slot));
        self.emit(Insn::ClearSigned(pos));
        let count_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            count_reg,
            Box::new(Value::from_u64(count, 64)),
        ));
        let valid = self.alloc_reg();
        self.emit(Insn::Lt(valid, pos, count_reg));
        let skip = self.insns.len();
        self.emit(Insn::BranchIfFalse(valid, 0));
        let ew_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            ew_reg,
            Box::new(Value::from_u64(u64::from(ew), 64)),
        ));
        let elem_lo = self.alloc_reg();
        self.emit(Insn::Mul(elem_lo, pos, ew_reg));
        let lo = if f.offset == 0 {
            elem_lo
        } else {
            let off = self.alloc_reg();
            self.emit(Insn::LoadConst(
                off,
                Box::new(Value::from_u64(u64::from(f.offset), 64)),
            ));
            let lo = self.alloc_reg();
            self.emit(Insn::Add(lo, elem_lo, off));
            lo
        };
        let hi = if f.width == 1 {
            lo
        } else {
            let span = self.alloc_reg();
            self.emit(Insn::LoadConst(
                span,
                Box::new(Value::from_u64(u64::from(f.width - 1), 64)),
            ));
            let hi = self.alloc_reg();
            self.emit(Insn::Add(hi, lo, span));
            hi
        };
        self.emit(if nba {
            Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(sig, hi, lo, resized))
        } else {
            Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(sig, hi, lo, resized))
        });
        let end = self.insns.len() as u32;
        self.insns[skip] = Insn::BranchIfFalse(valid, end);
        Some(())
    }

    /// A packed lvalue PATH that mixes several dynamic steps:
    /// `sig[i][j]`, `sig[i].m`, `sig[i][hi:lo]`, `sig[i][b +: w]` and the
    /// dotted-member roots those accept (`s.arr[i].f`).
    ///
    /// Each store arm above resolves ONE dynamic component and bails on a
    /// combination — and a bail demotes the whole statement, plus any loop
    /// holding it, to the AST interpreter. The levels compose arithmetically:
    /// an index contributes `slot * <width of what it selects>`, a member its
    /// static field offset, a part-select its low bound. Summing them gives
    /// one dynamic bit offset into the ROOT signal, which the existing
    /// dynamic-range stores take as-is.
    ///
    /// Returns the root signal id and where the store goes in it, or `None`
    /// when a level is not statically resolvable — the caller's bail then
    /// stands. An x/z index poisons the offset arithmetic, so the
    /// dynamic-range store discards the write exactly as the single-level
    /// arms do (§11.5.1).
    fn packed_path_dyn_range(&mut self, lhs: &Expression) -> Option<(usize, PackedPathTarget, Option<RegId>)> {
        // A member or part-select may only sit at the LEAF; everything above
        // it must be an index chain over a packed root.
        let mut tail_member: Option<&str> = None;
        let mut tail_range: Option<(&Expression, &Expression, &RangeKind)> = None;
        let mut cur = lhs;
        match &cur.kind {
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                tail_member = Some(member.name.as_str());
                cur = expr;
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right, kind) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right, &bx_range_select.kind);
                tail_range = Some((left, right, kind));
                cur = expr;
            }
            _ => {}
        }
        let mut idx_nodes: Vec<&Expression> = Vec::new();
        while let ExprKind::Index { expr, .. } = &cur.kind {
            idx_nodes.push(cur);
            cur = expr;
        }
        if idx_nodes.is_empty() {
            // Single-level shapes already have their own arms.
            return None;
        }
        idx_nodes.reverse();
        let ExprKind::Ident(hier) = &cur.kind else {
            return None;
        };
        // Unpacked arrays, associative arrays and collections keep their own
        // stores — this is the packed-vector path only.
        if self.lookup_array_name(hier).is_some()
            || self.is_multi_dim_array(hier)
            || self.is_assoc_target(hier)
            || self.collection_store_denied(hier)
        {
            return None;
        }
        // The root is either a signal of its own or a member of one: a
        // struct member (`hc.lane_dec`) has no signal, only a bit range
        // inside its carrier, so start the offset at that range's base.
        let (id, mut const_off, member_w) = match self.lookup_signal_id(hier) {
            Some(id) => (id, 0u32, None),
            None => {
                let (base_id, off, mw) = self.packed_struct_member_target(hier)?;
                (base_id, off, Some(mw))
            }
        };
        // §7.2.1: a one-dimensional packed field can have a declared
        // range without an entry in the multidimensional signal table.
        let dims = match self.packed_full_dims_of(hier) {
            Some(dims) if !dims.is_empty() => dims.to_vec(),
            _ if member_w.is_some() && !self.frame_bound_target(cur) => {
                self.member_chain_dims(cur)?
            }
            _ => return None,
        };
        if dims.is_empty() || dims.len() < idx_nodes.len() {
            return None;
        }
        // Strides come from the DECLARED dimensions, not from
        // `infer_lhs_width` of the sub-expression: width inference does not
        // model these nested selects (it answers 32 for `q[i][j]`), which is
        // why they reach this path at all. `packed_full_dims_of` lists every
        // packed dimension down to the bit, element types included, so the
        // stride of level k is the product of the dimensions below it and the
        // product of them all must be the signal's width — if it is not, the
        // layout is something this arithmetic does not describe.
        let counts: Vec<u64> = dims
            .iter()
            .map(|&(l, r)| (l.max(r) - l.min(r) + 1) as u64)
            .collect();
        let root_w = match member_w {
            Some(mw) => mw as u64,
            None => self.infer_lhs_width(cur) as u64,
        };
        if root_w == 0 || counts.iter().product::<u64>() != root_w {
            return None;
        }
        let stride = |k: usize| -> u64 { counts[k + 1..].iter().product::<u64>() };
        // §7.4.1: an ascending dimension mirrors its labels. Those bases are
        // AST-only everywhere else in this compiler; keep it that way rather
        // than introduce a second mapping rule here.
        if dims
            .iter()
            .take(idx_nodes.len())
            .any(|&d| Self::dim_is_ascending(Some(d)))
        {
            return None;
        }

        let mut acc: Option<RegId> = None;
        let mut valid: Option<RegId> = None;
        let mut slots: Option<(RegId, u64, u32, u64)> = None;
        let add_term = |c: &mut Self, term: RegId, acc: &mut Option<RegId>| match *acc {
            None => *acc = Some(term),
            Some(a) => {
                let sum = c.alloc_reg();
                c.emit(Insn::Add(sum, a, term));
                *acc = Some(sum);
            }
        };
        for (level, node) in idx_nodes.iter().enumerate() {
            let ExprKind::Index { index, .. } = &node.kind else {
                return None;
            };
            // The width of what THIS index selects is the stride of the level.
            let elem_w = u32::try_from(stride(level)).ok()?;
            if elem_w == 0 {
                return None;
            }
            if let Some(k) = self.fold_select_i64(index) {
                // §7.4.6: check the field's own labels before adding its
                // offset. A bit beyond the field can still be in the carrier.
                let (left, right) = dims[level];
                if !(left.min(right)..=left.max(right)).contains(&k) {
                    // Leave compound paths to the interpreter so that other
                    // index expressions still run, including side effects.
                    return (idx_nodes.len() == 1 && tail_range.is_none() && tail_member.is_none())
                        .then_some((id, PackedPathTarget::Ignore, None));
                }
                let lsb = Self::packed_elem_lsb(Some(dims[level]), k, elem_w);
                const_off = const_off.checked_add(u32::try_from(lsb).ok()?)?;
                continue;
            }
            let dim = dims[level];
            let proven = self.packed_index_bounds(index)
                .is_some_and(|(lo, hi)| lo >= dim.0.min(dim.1) && hi <= dim.0.max(dim.1));
            let slot = if proven {
                if (0..=i64::from(i32::MAX)).contains(&dim.1) {
                    let index = self.compile_expr(index, 0)?;
                    self.emit_packed_slot_index(Some(dim), index)
                } else {
                    self.compile_packed_store_slot(index, dim)?
                }
            } else {
                let slot = self.compile_packed_store_slot(index, dim)?;
                // §7.4.6: a subscript outside this dimension cannot address
                // a neighbouring element, even if its combined offset is valid.
                let count = self.alloc_reg();
                self.emit(Insn::LoadConst(count, Box::new(Value::from_u64(counts[level], 64))));
                let in_bounds = self.alloc_reg();
                self.emit(Insn::Lt(in_bounds, slot, count));
                valid = Some(if let Some(previous) = valid {
                    let both = self.alloc_reg();
                    self.emit(Insn::LogAnd(both, previous, in_bounds));
                    both
                } else {
                    in_bounds
                });
                slot
            };
            let term = if elem_w == 1 {
                slot
            } else {
                let w_reg = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    w_reg,
                    Box::new(Value::from_u64(elem_w as u64, 32)),
                ));
                let t = self.alloc_reg();
                self.emit(Insn::Mul(t, slot, w_reg));
                t
            };
            add_term(self, term, &mut acc);
        }

        let width = if let Some(m) = tail_member {
            // The layout map holds the ELEMENT struct's fields for an
            // array-of-struct signal (as `packed_array_member_store` uses it).
            let (_, layout) = self.packed_struct_layout_for_hier(hier)?;
            let f = layout.get(m)?;
            let (off, mw) = (f.offset, f.width);
            if mw == 0 {
                return None;
            }
            const_off = const_off.checked_add(off)?;
            mw
        } else if let Some((left, right, kind)) = tail_range
            && idx_nodes.len() < dims.len()
        {
            // §7.4.3, §11.5.1: the part-select addresses the NEXT declared
            // dimension, whose elements are `ew` bits wide — on
            // `logic [3:0][5:0][7:0] a`, `a[0][5:0]` is six bytes. Treating
            // its labels as bit offsets wrote 6 of the 48 bits.
            let level = idx_nodes.len();
            let dim = dims[level];
            let ew = u32::try_from(stride(level)).ok()?;
            let count = counts[level] as i64;
            let in_dim = |s: i64| (0..count).contains(&s);
            let n = match kind {
                RangeKind::Constant => {
                    let a = Self::label_to_phys(dim, self.eval_const_bound(left)?);
                    let b = Self::label_to_phys(dim, self.eval_const_bound(right)?);
                    // A partly out-of-range select keeps the interpreter's
                    // per-bit placement (§11.5.1).
                    if a.min(b) >= count || a.max(b) < 0 {
                        return Some((id, PackedPathTarget::Ignore, None));
                    }
                    if !in_dim(a) || !in_dim(b) {
                        return None;
                    }
                    let lsb = u32::try_from(a.min(b)).ok()?.checked_mul(ew)?;
                    const_off = const_off.checked_add(lsb)?;
                    a.abs_diff(b) + 1
                }
                RangeKind::IndexedUp | RangeKind::IndexedDown => {
                    let w = self
                        .fold_select_i64(right)
                        .filter(|&w| w > 0 && w <= count)? as u64;
                    // On an ascending dimension `+:` runs down the slots.
                    let up = (*kind == RangeKind::IndexedUp) != Self::dim_is_ascending(Some(dim));
                    if let Some(b) = self.fold_select_i64(left) {
                        let first = Self::label_to_phys(dim, b);
                        let low = if up { first } else { first - (w as i64 - 1) };
                        let high = low.checked_add(w as i64 - 1)?;
                        if low >= count || high < 0 {
                            return Some((id, PackedPathTarget::Ignore, None));
                        }
                        if !in_dim(low) || !in_dim(high) {
                            return None;
                        }
                        let lsb = u32::try_from(low).ok()?.checked_mul(ew)?;
                        const_off = const_off.checked_add(lsb)?;
                    } else {
                        // §11.5.1: a run-time base can run past either end
                        // of the dimension; only the slots inside it are
                        // written (see `emit_slot_run_store`).
                        let slot = self.compile_packed_store_slot(left, dim)?;
                        let low = if up {
                            slot
                        } else {
                            let out = self.alloc_reg();
                            self.emit(Insn::BinOpConst(BinOpConstData::boxed(
                                out,
                                slot,
                                Box::new(Value::from_u64(w - 1, 32)),
                                BinOpConstKind::Sub,
                            )));
                            out
                        };
                        let offset = w as i64 - 1;
                        let inside = self.packed_index_bounds(left).is_some_and(|(a, b)| {
                            let a = Self::label_to_phys(dim, a);
                            let b = Self::label_to_phys(dim, b);
                            if up {
                                in_dim(a.min(b)) && b.max(a).checked_add(offset).is_some_and(in_dim)
                            } else {
                                in_dim(a.max(b)) && a.min(b).checked_sub(offset).is_some_and(in_dim)
                            }
                        });
                        if inside {
                            let scaled = if ew == 1 { low } else { self.emit_slot_bit(low, ew, 0) };
                            add_term(self, scaled, &mut acc);
                        } else {
                            slots = Some((low, w, ew, count as u64));
                        }
                    }
                    w
                }
            };
            u32::try_from(n).ok()?.checked_mul(ew)?
        } else if tail_range.is_some() {
            return None;
        } else {
            u32::try_from(stride(idx_nodes.len() - 1)).ok()?
        };
        if width == 0 {
            return None;
        }

        let lo_reg = match acc {
            None => {
                let r = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    r,
                    Box::new(Value::from_u64(const_off as u64, 32)),
                ));
                r
            }
            Some(a) if const_off == 0 => a,
            Some(a) => {
                let c = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    c,
                    Box::new(Value::from_u64(const_off as u64, 32)),
                ));
                let sum = self.alloc_reg();
                self.emit(Insn::Add(sum, a, c));
                sum
            }
        };
        Some(match slots {
            Some((first, n, ew, count)) => (
                id,
                PackedPathTarget::Slots(SlotRun {
                    base: lo_reg,
                    first,
                    n,
                    ew,
                    count,
                }),
                valid,
            ),
            None => (id, PackedPathTarget::Range(lo_reg, width), valid),
        })
    }

    /// Bounds implied by an unsigned width or a constant-count loop.
    pub(super) fn packed_index_bounds(&mut self, expr: &Expression) -> Option<(i64, i64)> {
        if let Some(index) = self.fold_select_i64(expr) {
            return Some((index, index));
        }
        if let ExprKind::Ident(h) = &expr.kind
            && let Some((reg, _)) = self.local_var_reg_of(h)
            && let Some(&range) = self.loop_index_bounds.get(&reg)
        {
            return Some(range);
        }
        let width = self.lrm_self_width(expr);
        if let ExprKind::Binary { op: BinaryOp::Mul, left, right } = &expr.kind
            && let Some((a, b)) = self.packed_index_bounds(left)
            && let Some((c, d)) = self.packed_index_bounds(right)
            && a >= 0 && c >= 0 && width > 0
        {
            let high = b.checked_mul(d)?;
            let magnitude = width - u32::from(self.expr_signedness(expr)?);
            if magnitude >= 63 || high < (1i64 << magnitude) {
                return Some((a.checked_mul(c)?, high));
            }
        }
        (width > 0 && width < 63 && self.expr_signedness(expr) == Some(false))
            .then(|| (0, (1i64 << width) - 1))
    }

    /// Translate a signed or unsigned label to its LSB-first slot before any
    /// truncation. Widen small signed indices before subtracting the origin.
    fn compile_packed_store_slot(&mut self, expr: &Expression, dim: (i64, i64)) -> Option<RegId> {
        let index = self.compile_expr(expr, 0)?;
        let index = if self.lrm_self_width(expr) < 64 {
            let wide = self.alloc_reg();
            self.emit(Insn::MoveResize(wide, index, 64));
            wide
        } else {
            index
        };
        let (left, right) = dim;
        if left >= right && right == 0 {
            return Some(index);
        }
        let origin = self.alloc_reg();
        self.emit(Insn::LoadConst(origin, Box::new(Value::from_u64(right as u64, 64))));
        let slot = self.alloc_reg();
        self.emit(if left >= right {
            Insn::Sub(slot, index, origin)
        } else {
            Insn::Sub(slot, origin, index)
        });
        Some(slot)
    }

    /// §11.5.1: store a part-select whose base is only known at run time,
    /// writing only its slots inside the dimension. The store instructions
    /// clip to the whole ROOT signal, so a slice that ran past the end of its
    /// own dimension wrote into the neighbouring element: `a[0][j +: 2]` on
    /// `logic [3:0][5:0][7:0] a` with `j = 5` put its second byte in `a[1][0]`.
    ///
    /// When the whole run is inside the dimension, one store of fixed width
    /// does it, as before. Otherwise each slot is stored on its own, if it is
    /// inside; every store then has a constant width, which the two-state
    /// executor needs. A run longer than `MAX_SLOT_RUN` instead stores the
    /// part inside as one range whose ends are clipped at run time, which
    /// keeps its registers and instructions fixed. An x/z base fails every
    /// check and writes nothing.
    fn emit_slot_run_store(&mut self, sig: SigId, run: SlotRun, val_reg: RegId, nba: bool) {
        let store = |c: &mut Self, lo: RegId, w: u32, v: RegId| {
            let hi = if w == 1 {
                lo
            } else {
                let hi = c.alloc_reg();
                c.emit(Insn::BinOpConst(BinOpConstData::boxed(
                    hi,
                    lo,
                    Box::new(Value::from_u64(u64::from(w) - 1, 32)),
                    BinOpConstKind::Add,
                )));
                hi
            };
            c.emit(if nba {
                Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(sig, hi, lo, v))
            } else {
                Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(sig, hi, lo, v))
            });
        };
        let slot_bit = |c: &mut Self, slot: RegId| {
            let rel = c.emit_slot_bit(slot, run.ew, 0);
            let bit = c.alloc_reg();
            c.emit(Insn::Add(bit, run.base, rel));
            bit
        };
        let total = u32::try_from(run.n)
            .unwrap_or(u32::MAX)
            .saturating_mul(run.ew);
        let value = self.alloc_reg();
        self.emit(Insn::MoveResize(value, val_reg, total));
        let count = self.alloc_reg();
        self.emit(Insn::LoadConst(
            count,
            Box::new(Value::from_u64(run.count, 32)),
        ));
        // Unsigned compares: a slot below 0 has wrapped to a large value.
        let last = self.alloc_reg();
        self.emit(Insn::BinOpConst(BinOpConstData::boxed(
            last,
            run.first,
            Box::new(Value::from_u64(run.n - 1, 32)),
            BinOpConstKind::Add,
        )));
        let first_in = self.alloc_reg();
        self.emit(Insn::Lt(first_in, run.first, count));
        let last_in = self.alloc_reg();
        self.emit(Insn::Lt(last_in, last, count));
        let inside = self.alloc_reg();
        self.emit(Insn::LogAnd(inside, first_in, last_in));
        let to_slots = self.insns.len();
        self.emit(Insn::BranchIfFalse(inside, 0));
        let lo = slot_bit(self, run.first);
        store(self, lo, total, value);
        let to_end = self.insns.len();
        self.emit(Insn::Jump(0));
        let slots_pc = self.insns.len() as u32;
        self.insns[to_slots] = Insn::BranchIfFalse(inside, slots_pc);
        if run.n > MAX_SLOT_RUN {
            let any = self.alloc_reg();
            self.emit(Insn::LogOr(any, first_in, last_in));
            let skip = self.insns.len();
            self.emit(Insn::BranchIfFalse(any, 0));
            let pick = |c: &mut Self, cond: RegId, t: RegId, e: RegId| {
                let out = c.alloc_reg();
                c.emit(Insn::Select(SelectData::boxed(out, cond, t, e)));
                out
            };
            // An end outside the dimension moves in to that end of it.
            let lo_full = slot_bit(self, run.first);
            let lo = pick(self, first_in, lo_full, run.base);
            let hi_rel = self.emit_slot_bit(last, run.ew, run.ew - 1);
            let hi_full = self.alloc_reg();
            self.emit(Insn::Add(hi_full, run.base, hi_rel));
            let top = self.alloc_reg();
            self.emit(Insn::BinOpConst(BinOpConstData::boxed(
                top,
                run.base,
                Box::new(Value::from_u64(run.count * u64::from(run.ew) - 1, 32)),
                BinOpConstKind::Add,
            )));
            let hi = pick(self, last_in, hi_full, top);
            // A run starting below slot 0 loses its low `n - 1 - last`
            // elements: shift their bits out of the value.
            let n_last = self.alloc_reg();
            self.emit(Insn::LoadConst(
                n_last,
                Box::new(Value::from_u64(run.n - 1, 32)),
            ));
            let below = self.alloc_reg();
            self.emit(Insn::Sub(below, n_last, last));
            let below_bits = self.emit_slot_bit(below, run.ew, 0);
            let zero = self.alloc_reg();
            self.emit(Insn::LoadConst(zero, Box::new(Value::from_u64(0, 32))));
            let shift = pick(self, first_in, zero, below_bits);
            let shifted = self.alloc_reg();
            self.emit(Insn::Shr(shifted, value, shift));
            self.emit(if nba {
                Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(sig, hi, lo, shifted))
            } else {
                Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(sig, hi, lo, shifted))
            });
            let end = self.insns.len() as u32;
            self.insns[skip] = Insn::BranchIfFalse(any, end);
            self.insns[to_end] = Insn::Jump(end);
            return;
        }
        for k in 0..run.n {
            let slot = if k == 0 {
                run.first
            } else {
                let s = self.alloc_reg();
                self.emit(Insn::BinOpConst(BinOpConstData::boxed(
                    s,
                    run.first,
                    Box::new(Value::from_u64(k, 32)),
                    BinOpConstKind::Add,
                )));
                s
            };
            let ok = self.alloc_reg();
            self.emit(Insn::Lt(ok, slot, count));
            let skip = self.insns.len();
            self.emit(Insn::BranchIfFalse(ok, 0));
            let part = self.alloc_reg();
            let k = k as u32;
            self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                part,
                value,
                (k + 1) * run.ew - 1,
                k * run.ew,
            )));
            let lo = slot_bit(self, slot);
            store(self, lo, run.ew, part);
            let next = self.insns.len() as u32;
            self.insns[skip] = Insn::BranchIfFalse(ok, next);
        }
        let end = self.insns.len() as u32;
        self.insns[to_end] = Insn::Jump(end);
    }

    /// `(hi, lo)` registers and the value resized to `width`, for the dynamic
    /// range stores that `packed_path_dyn_range` feeds.
    fn packed_path_store_regs(
        &mut self,
        lo_reg: RegId,
        width: u32,
        val_reg: RegId,
    ) -> (RegId, RegId) {
        let resized = self.alloc_reg();
        self.emit(Insn::Move(resized, val_reg));
        self.emit(Insn::Resize(resized, width));
        let hi_reg = if width == 1 {
            lo_reg
        } else {
            let d = self.alloc_reg();
            self.emit(Insn::LoadConst(
                d,
                Box::new(Value::from_u64((width - 1) as u64, 32)),
            ));
            let hi = self.alloc_reg();
            self.emit(Insn::Add(hi, lo_reg, d));
            hi
        };
        (hi_reg, resized)
    }

    /// Try the composed packed path, emitting `store` on success. The
    /// resolver emits address arithmetic as it descends, so a level it cannot
    /// resolve must leave NOTHING behind: the instruction stream, the register
    /// counter and the bail reason are all restored before returning false.
    fn try_packed_path(&mut self, lhs: &Expression, val_reg: RegId, nba: bool) -> bool {
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let saved_reason = self.bail_reason;
        if let Some((id, target, valid)) = self.packed_path_dyn_range(lhs) {
            let sig = as_sig_id(id);
            let guard = valid.map(|condition| {
                let branch = self.insns.len();
                self.emit(Insn::BranchIfFalse(condition, 0));
                (branch, condition)
            });
            match target {
                PackedPathTarget::Ignore => {}
                PackedPathTarget::Range(lo, width) => {
                    let (hi, resized) = self.packed_path_store_regs(lo, width, val_reg);
                    self.emit(if nba {
                        Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(sig, hi, lo, resized))
                    } else {
                        Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(sig, hi, lo, resized))
                    });
                }
                PackedPathTarget::Slots(run) => self.emit_slot_run_store(sig, run, val_reg, nba),
            }
            if let Some((branch, condition)) = guard {
                self.insns[branch] = Insn::BranchIfFalse(condition, self.insns.len() as u32);
            }
            return true;
        }
        self.truncate_insns(start);
        self.next_reg = start_reg;
        self.bail_reason = saved_reason;
        self.try_packed_elem_member_store(lhs, val_reg, nba)
    }

    fn try_packed_path_nba(&mut self, lhs: &Expression, val_reg: RegId) -> bool {
        self.try_packed_path(lhs, val_reg, true)
    }

    fn try_packed_path_blocking(&mut self, lhs: &Expression, val_reg: RegId) -> bool {
        self.try_packed_path(lhs, val_reg, false)
    }

    /// §23.8: a frame declaration shadows the design namespace even when
    /// this compiler cannot lower its selected write. Decline that write;
    /// resolving a homonymous module signal would change a different object.
    /// §6.11.2, §10.7: a bit, part or element select of a 2-state signal
    /// (`bit [15:0] v; v[7:0] = 1 / 0;`) stores x/z bits as 0. The runtime
    /// drops x/z on a whole-signal write by the signal's 2-state mark, but its
    /// range and bit stores splice the bits as given, so the value is made
    /// 2-state here, as the packed-member stores do. An unpacked array has no
    /// signal of its own, so a select into one of its elements (`b[i][j]`,
    /// `b[i][3:2]` of `byte b [0:1]`) takes the mark of its elements. The
    /// register returned is the one to store.
    pub(super) fn two_state_select_value(&mut self, lhs: &Expression, val_reg: RegId) -> RegId {
        let Some(marks) = self.signal_two_state else {
            return val_reg;
        };
        let mut root = lhs;
        let mut selected = false;
        loop {
            match &root.kind {
                ExprKind::Index { expr, .. } => {
                    root = expr;
                    selected = true;
                 },
            ExprKind::RangeSelect(bx_range_select1) => {let expr = &bx_range_select1.expr;
                    root = expr;
                    selected = true;
                 }
                ExprKind::Paren(inner) => root = inner,
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &root.kind else {
            return val_reg;
        };
        if self.frame_bound_target(root) {
            return val_reg;
        }
        let base = if h.path.last().is_some_and(|seg| !seg.selects.is_empty()) {
            let mut base = h.clone();
            if let Some(seg) = base.path.last_mut() {
                seg.selects.clear();
            }
            selected = true;
            std::borrow::Cow::Owned(base)
        } else {
            std::borrow::Cow::Borrowed(h)
        };
        let two_state = match self.lookup_signal_id(&base) {
            Some(id) => marks.get(id).copied().unwrap_or(false),
            None => self.unpacked_array_two_state(&base),
        };
        if !selected || !two_state || self.stored_value_two_state(val_reg) {
            return val_reg;
        }
        let r = self.alloc_reg();
        self.emit(Insn::Move(r, val_reg));
        self.emit(Insn::DropXz(r));
        r
    }

    /// §6.11.2: whether the elements of the unpacked array named `h` are
    /// 2-state, by the first element's mark as `array_operand` takes it. An
    /// element in the packed arena has no mark of its own; its declared type
    /// decides (`array_elem_two_state`). False for a name that is no
    /// unpacked array.
    fn unpacked_array_two_state(&self, h: &HierarchicalIdentifier) -> bool {
        let Some(name) = self.lookup_array_name(h) else {
            return false;
        };
        if let Some(&(first_id, _, _)) = self
            .array_first_id
            .and_then(|arrays| arrays.get(name.as_str()))
        {
            return self.array_elem_two_state(&name, first_id);
        }
        let lo = self.arrays.get(&name).map_or(0, |&(lo, _, _)| lo);
        self.signal_name_to_id
            .get(format!("{name}[{lo}]").as_str())
            .is_some_and(|&id| self.array_elem_two_state(&name, id))
    }

    pub(super) fn frame_bound_target(&self, lhs: &Expression) -> bool {
        let mut base = lhs;
        loop {
            match &base.kind {
                ExprKind::Index { expr, .. } => base = expr,
                ExprKind::RangeSelect(__z) => base = &__z.expr,
                ExprKind::MemberAccess(__z) => base = &__z.expr,
                ExprKind::Paren(expr) => base = expr,
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &base.kind else {
            return false;
        };
        if h.root.is_some() || h.path.len() != 1 {
            return false;
        }
        self.frame_bound_name(h.path[0].name.name.as_str())
    }

    /// Whether `name` is bound in the compiled frame: a formal or local of
    /// the block or an inlined subroutine, or a member of the method's class.
    pub(super) fn frame_bound_name(&self, name: &str) -> bool {
        self.local_var_regs.contains_key(name)
            || self.local_var_array.contains_key(name)
            || self.local_array_regs.contains_key(name)
            || (self.method_mode
                && (self.bare_member_names.contains(name)
                    || self.static_member_names.contains(name)
                    || self.class_shadow_names.contains(name)))
    }

    /// §6.21, §13.4: whether `name` is bound in the compiled frame in any
    /// way: as `frame_bound_name` finds it, as a struct formal bound member
    /// by member or kept in the frame, as a process or block local, or as an
    /// unrolled loop variable.
    pub(super) fn frame_binds(&self, name: &str) -> bool {
        self.frame_bound_name(name)
            || self.local_var_struct.contains_key(name)
            || self.local_var_struct_elems.contains_key(name)
            || self.process_local_names.contains(name)
            || self.decl_local_regs.contains(name)
            || self.local_const_vars.contains_key(name)
            || self.method_frame_formal_names.contains(name)
    }

    /// §6.21, §13.4: the design signals a select chain rooted in a name
    /// bound in the frame could be taken for: a variable, net, port, or
    /// instance or generate block member spelt as the root, alone or followed
    /// by the chain's members, in the code's scope or a scope above it. Each
    /// is `(name, first id, id count)`; none when the root is not bound in
    /// the frame.
    fn frame_hidden_signals(&self, e: &Expression) -> Vec<(String, usize, usize)> {
        let mut members = Vec::new();
        let mut cur = e;
        let h = loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => cur = expr,
                ExprKind::RangeSelect(r) => cur = &r.expr,
                ExprKind::MemberAccess(m) => {
                    members.push(m.member.name.as_str());
                    cur = &m.expr;
                }
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Ident(h) => break h,
                _ => return Vec::new(),
            }
        };
        let Some(first) = h.path.first() else {
            return Vec::new();
        };
        if h.root.is_some() || h.module_scoped || !self.frame_binds(first.name.name.as_str()) {
            return Vec::new();
        }
        let scope = self.scope_hint.as_deref().unwrap_or("");
        let mut prefixes = vec![""];
        prefixes.extend(scope.match_indices('.').map(|(i, _)| &scope[..i]));
        if !scope.is_empty() {
            prefixes.push(scope);
        }
        let names = h
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .chain(members.into_iter().rev());
        let mut chain = String::new();
        let mut out = Vec::new();
        for name in names {
            if !chain.is_empty() {
                chain.push('.');
            }
            chain.push_str(name);
            for p in &prefixes {
                let full = if p.is_empty() {
                    chain.clone()
                } else {
                    format!("{p}.{chain}")
                };
                if let Some(&id) = self.signal_name_to_id.get(full.as_str()) {
                    out.push((full.clone(), id, 1));
                }
                if let Some(&(id, lo, hi)) = self.array_first_id.and_then(|a| a.get(full.as_str()))
                {
                    out.push((full.clone(), id, (hi - lo).unsigned_abs() as usize + 1));
                }
                if let Some((id, dims)) = self.array_nd_first_id.and_then(|a| a.get(full.as_str()))
                {
                    let count = dims
                        .iter()
                        .map(|(l, r)| (l - r).unsigned_abs() as usize + 1)
                        .product();
                    out.push((full, *id, count));
                }
            }
        }
        out
    }

    /// §6.21, §13.4: a select chain rooted in a formal or local names that
    /// variable even where a design signal of its name is visible. Whether
    /// the code emitted from `start` for `e` reads or writes such a signal
    /// (`frame_hidden_signals`) instead; that code is then dropped, and the
    /// statement keeps the interpreter. A local `v` read as `v.R[1]` loaded
    /// the module's `v`, and a store through it overwrote that variable.
    pub(super) fn frame_chain_hides(&mut self, e: &Expression, start: usize) -> bool {
        if self.frame_chain_hit(e, start) != Some(false) {
            return false;
        }
        self.truncate_insns(start);
        self.bail("frame_name_hides_signal");
        true
    }

    /// `frame_chain_hides`'s test: None when the code touches no signal the
    /// chain's root hides, `Some(true)` when it reads only the signal an
    /// input formal root was copied from (`note_formal_actual`), which holds
    /// the formal's value for the whole call, and `Some(false)` otherwise.
    fn frame_chain_hit(&self, e: &Expression, start: usize) -> Option<bool> {
        let (mut spans, mut names) = (Vec::new(), Vec::new());
        for insn in &self.insns[start..] {
            insn_signal_refs(insn, &mut spans, &mut names);
        }
        if spans.is_empty() && names.is_empty() {
            return None;
        }
        let touched: Vec<(String, usize, usize)> = self
            .frame_hidden_signals(e)
            .into_iter()
            .filter(|(name, first, count)| {
                names.contains(name)
                    || spans
                        .iter()
                        .any(|&(f, n)| f < first + count && *first < f + n)
            })
            .collect();
        if touched.is_empty() {
            return None;
        }
        let copied = Self::chain_root_ident(e)
            .and_then(|h| self.local_var_regs.get(h.path[0].name.name.as_str()))
            .and_then(|(reg, _)| self.formal_actual_signals.get(reg));
        let stores = self.insns[start..].iter().any(insn_stores_signal);
        Some(copied.is_some_and(|&id| !stores && touched.iter().all(|t| t.1 == id && t.2 == 1)))
    }

    /// The identifier a select chain starts from.
    pub(super) fn chain_root_ident(e: &Expression) -> Option<&HierarchicalIdentifier> {
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => cur = expr,
                ExprKind::RangeSelect(r) => cur = &r.expr,
                ExprKind::MemberAccess(m) => cur = &m.expr,
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Ident(h) if !h.path.is_empty() => return Some(h),
                _ => return None,
            }
        }
    }

    /// §7.4.6: `arr[i]` on a one-dimensional unpacked array names a whole
    /// element. The element's packed range, ascending or not, labels bits
    /// the store does not select, so it needs no label mapping.
    fn is_unpacked_element_target(&self, lhs: &Expression) -> bool {
        let ExprKind::Index { expr, .. } = &lhs.kind else {
            return false;
        };
        matches!(&expr.kind, ExprKind::Ident(h)
            if self.lookup_array_name(h).is_some()
                && !self.is_multi_dim_array(h)
                && self.arrays_2d_entry(h).is_none())
    }

    /// §7.4.1, §11.5.1: map plain vector labels to physical bits.
    /// Constant selects use their self-determined signedness and clip
    /// against either direction. Dynamic descending stores use the
    /// ordinary register path.
    fn compile_vector_select_store(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        nba: bool,
    ) -> Option<bool> {
        let base = match &lhs.kind {
            ExprKind::Index { expr, .. } => expr.as_ref(),
            ExprKind::RangeSelect(rs) => rs.expr.as_ref(),
            _ => return None,
        };
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if self.frame_bound_target(lhs)
            || self.packed_elem_width_of(h).is_some()
            || self.lookup_array_name(h).is_some()
            || self.is_assoc_target(h)
            || self.collection_store_denied(h)
            || self.signal_is_string_name(h)
        {
            return None;
        }
        let id = self.lookup_signal_id(h)?;
        let sig_w = i64::from(self.signal_widths[id]);
        let dim = match self.packed_full_dims_of(h) {
            Some(&[dim]) => dim,
            // A plain zero-based vector needs no explicit shape entry.
            None if !nba && sig_w > 0 => (sig_w - 1, 0),
            _ => return None,
        };
        let (l, r) = dim;
        if (nba && l >= r) || l.abs_diff(r) != (sig_w - 1) as u64 {
            return None;
        }
        // Physical `(high, low)` of a constant select: both labels map, and
        // the physical endpoints determine the order.
        let phys = |a: i64, b: i64| {
            let (pa, pb) = (Self::label_to_phys(dim, a), Self::label_to_phys(dim, b));
            (pa.max(pb), pa.min(pb))
        };
        // §11.5.1: an x or z index or bound writes nothing.
        let xz = |e: &Expression| self.is_xz_literal(e);
        // A constant label at its self-determined width and sign (§11.6.1).
        // One that folds but lies 2^62 or more from 0 is outside any vector.
        let label = |e: &Expression| {
            self.fold_self_index(e)
                .map(|c| i64::try_from(c).ok().filter(|c| c.unsigned_abs() < 1 << 62))
        };
        let (hi, lo) = match &lhs.kind {
            ExprKind::Index { index, .. } if xz(index) => return Some(true),
            ExprKind::RangeSelect(rs) if xz(&rs.left) || xz(&rs.right) => {
                return Some(true);
            }
            ExprKind::Index { index, .. } => match label(index) {
                Some(Some(c)) => phys(c, c),
                Some(None) => return Some(true),
                None if l >= r => return None,
                None => {
                    // A run-time index: `R - i` (`emit_label_slot`). A
                    // label outside `[L:R]` or an x index lands outside the
                    // vector, and the bit store writes nothing (§11.5.1). An
                    // index `emit_label_slot` cannot map exactly keeps the
                    // interpreter's store.
                    if !self.label_slot_fits(dim, index) {
                        return None;
                    }
                    let Some(idx) = self.compile_expr(index, 0) else {
                        return Some(false);
                    };
                    let bit = self.emit_label_slot(dim, index, idx);
                    self.emit(if nba {
                        Insn::NbaAssignBitDyn(as_sig_id(id), bit, val_reg)
                    } else {
                        Insn::BlockingAssignBitDyn(as_sig_id(id), bit, val_reg)
                    });
                    return Some(true);
                }
            },
            ExprKind::RangeSelect(rs) => match rs.kind {
                RangeKind::Constant => phys(label(&rs.left)??, label(&rs.right)??),
                RangeKind::IndexedUp | RangeKind::IndexedDown => {
                    let w = label(&rs.right)?.filter(|&w| w > 0)?;
                    let c = label(&rs.left)??;
                    if rs.kind == RangeKind::IndexedUp {
                        phys(c, c + w - 1)
                    } else {
                        phys(c - w + 1, c)
                    }
                }
            },
            _ => return None,
        };
        // §11.5.1: only the bits inside the vector are written, from the
        // value's corresponding bits; a select wholly outside writes nothing.
        if hi < 0
            || lo >= sig_w
            || ((lo < 0 || hi >= sig_w) && crate::compiler::simulator::oob_select_whole())
        {
            return Some(true);
        }
        let val_reg = if lo < 0 {
            // The value is extended to the select's width before its low
            // bits are dropped, so a narrower signed value fills the bits
            // that land inside with its sign (§10.7, §11.5.1). Only the
            // bits up to the vector's top are kept.
            let ext_w = u32::try_from(hi.min(sig_w - 1) - lo + 1)
                .ok()
                .filter(|&w| w <= 1 << 16)?;
            let ext = self.alloc_reg();
            self.emit(Insn::MoveResize(ext, val_reg, ext_w));
            let shifted = self.alloc_reg();
            let amt = self.alloc_reg();
            self.emit(Insn::LoadConst(
                amt,
                Box::new(Value::from_u64((-lo) as u64, 32)),
            ));
            self.emit(Insn::Shr(shifted, ext, amt));
            shifted
        } else {
            val_reg
        };
        let (hi, lo) = (hi.min(sig_w - 1) as u32, lo.max(0) as u32);
        if nba {
            self.emit(Insn::NbaAssignRange(NbaAssignRangeData::boxed(
                as_sig_id(id),
                hi,
                lo,
                val_reg,
            )));
        } else {
            let resized = self.alloc_reg();
            self.emit(Insn::Move(resized, val_reg));
            self.emit(Insn::Resize(resized, hi - lo + 1));
            self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                as_sig_id(id),
                hi,
                lo,
                resized,
            )));
        }
        Some(true)
    }

    /// Whether `emit_label_slot` maps the run-time label `index` of a store
    /// exactly: an index of 64 bits or fewer, signed when it is 64 bits wide
    /// and the vector has a negative label.
    fn label_slot_fits(&mut self, dim: (i64, i64), index: &Expression) -> bool {
        match self.lrm_self_width(index) {
            64 => dim.0.min(dim.1) >= 0 || self.expr_signedness(index) == Some(true),
            w => w < 64,
        }
    }

    /// §6.21, §13.4: a target rooted in a formal or local stores to it,
    /// never to a design signal of its name (`frame_chain_hides`).
    pub(super) fn compile_nba_target(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        width: u32,
    ) -> bool {
        let start = self.insns.len();
        self.compile_nba_target_unchecked(lhs, val_reg, width)
            && !self.frame_chain_hides(lhs, start)
    }

    /// Emits the store of `val_reg` to `lhs` (`lhs <= v`), or returns false if
    /// it can't be compiled. It doesn't check whether the store touches a design
    /// signal that a formal or local hides: `compile_nba_target` does.
    fn compile_nba_target_unchecked(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        width: u32,
    ) -> bool {
        // §7.4.2: a two-dimensional local bank takes no nonblocking store.
        if !self.local_array_regs.is_empty()
            && matches!(
                lhs.kind,
                ExprKind::Index { .. } | ExprKind::RangeSelect(_) | ExprKind::Ident(_)
            )
            && self.local_bank2_root(lhs).is_some()
        {
            self.bail("local_array2_nba");
            return false;
        }
        if matches!(lhs.kind, ExprKind::Index { .. } | ExprKind::RangeSelect(_) | ExprKind::MemberAccess(_))
            && self.unnormalized_struct_formal_base(lhs, true)
        {
            self.bail("formal_packed_outer_dim_target");
            return false;
        }
        // §8.23: explicit `Cls::member <= v` is a class-scope store;
        // the AST path resolves it exactly.
        if matches!(&lhs.kind, ExprKind::MemberAccess(access) if access.scoped) {
            self.bail("nba_target_scoped_member");
            return false;
        }
        if self.frame_bound_target(lhs) {
            self.bail("nba_frame_target");
            return false;
        }
        let val_reg = self.two_state_select_value(lhs, val_reg);
        if let Some(done) = self.compile_vector_select_store(lhs, val_reg, true) {
            return done;
        }
        match &lhs.kind {
            ExprKind::Ident(hier) => {
                if let Some(id) = self.lookup_signal_id(hier) {
                    self.emit(Insn::NbaAssign(as_sig_id(id), val_reg, width));
                    true
                } else if let Some((base_id, off, mw)) = self.packed_struct_member_target(hier) {
                    // Packed-struct member NBA (`s.m0 <= …`): mirror of the
                    // blocking arm — splice into `[off + mw - 1 : off]` of the
                    // container. Range NBAs compose onto a pending nba_fast
                    // entry, so several members of one container written in the
                    // same cycle each keep their own slice.
                    let resized = self.alloc_reg();
                    self.emit(Insn::Move(resized, val_reg));
                    self.emit(Insn::Resize(resized, mw));
                    self.emit(Insn::NbaAssignRange(NbaAssignRangeData::boxed(
                        as_sig_id(base_id),
                        off + mw - 1,
                        off,
                        resized,
                    )));
                    true
                } else {
                    self.bail("nba_ident_unresolved");
                    false
                }
            }
            ExprKind::Index { expr, index } => {
                // §7.4.1/§11.5.1: ascending or element-of-collection bases
                // need label mapping the stores below do not emit — AST only.
                // A whole element of an unpacked array needs none.
                if self.sel_base_needs_ast(expr) && !self.is_unpacked_element_target(lhs) {
                    self.bail("nba_sel_base_maps");
                    return false;
                }
                if let Some(id) = self.const_multi_dim_array_elem_signal_id(lhs) {
                    self.emit(Insn::NbaAssign(as_sig_id(id), val_reg, width));
                    return true;
                }
                if let ExprKind::Ident(hier) = &expr.kind {
                    if self.is_assoc_target(hier) {
                        self.bail("nba_target_assoc");
                        return false;
                    }
                    if self.collection_store_denied(hier) {
                        self.bail("nba_target_collection");
                        return false;
                    }
                    if let Some(name) = self.lookup_array_name(hier) {
                        if let Some(idx_reg) = self.compile_expr(index, 0) {
                            let Some((array, idx_reg)) =
                                self.array_operand_index(name, Some(index), idx_reg)
                            else {
                                return false;
                            };
                            self.emit(Insn::NbaAssignArray(NbaAssignArrayData::boxed(
                                array, idx_reg, val_reg, width,
                            )));
                            return true;
                        }
                    }
                    if let Some(id) = self.lookup_signal_id(hier) {
                        // Packed multi-D NBA: `mem[i] <= data` must write the
                        // W-bit slice at `i*W +: W`. Mirrors compile_blocking_target.
                        let elem_w = self.packed_elem_width_of(hier);
                        if let Some(elem_w) = elem_w {
                            if let Some(idx_reg) = self.compile_expr(index, 0) {
                                // Normalize the index to a 0-based, LSB-first
                                // slot using the DECLARED outer range.
                                let dim = self.packed_outer_dim(hier);
                                let lo_reg =
                                    self.emit_packed_elem_offset(dim, index, idx_reg, elem_w);
                                let em1_reg = self.alloc_reg();
                                self.emit(Insn::LoadConst(
                                    em1_reg,
                                    Box::new(Value::from_u64((elem_w - 1) as u64, 32)),
                                ));
                                let hi_reg = self.alloc_reg();
                                self.emit(Insn::Add(hi_reg, lo_reg, em1_reg));
                                self.emit(Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(
                                    as_sig_id(id),
                                    hi_reg,
                                    lo_reg,
                                    val_reg,
                                )));
                                return true;
                            }
                        }
                        if let Some(idx_reg) = self.compile_expr(index, 0) {
                            // §7.4.1: rebase for non-zero-based vectors.
                            let idx_reg = self.rebased_bit_index(hier, id, index, idx_reg);
                            self.emit(Insn::NbaAssignBitDyn(as_sig_id(id), idx_reg, val_reg));
                            return true;
                        }
                    }
                }
                if let Some(id) = self.flattened_outer_const_signal_id(expr) {
                    if let Some(idx_reg) = self.compile_expr(index, 0) {
                        self.emit(Insn::NbaAssignBitDyn(as_sig_id(id), idx_reg, val_reg));
                        return true;
                    }
                }
                // `a[i][j] <= v` on a 2-D unpacked array: same row-major
                // addressing the READ path already uses, then an ordinary
                // array store. Elements are materialized contiguously, so the
                // flat index and its out-of-range guard are shared with
                // `compile_2d_array_read`. Without this the whole statement —
                // and any loop containing it — stayed on the AST path, which
                // measured ~24x slower than the 1-D equivalent.
                if let ExprKind::Index {
                    expr: outer,
                    index: j_expr,
                } = &lhs.kind
                    && let ExprKind::Index {
                        expr: base,
                        index: i_expr,
                    } = &outer.kind
                    && let ExprKind::Ident(hier) = &base.kind
                    && let Some((array, flat)) = self.compile_2d_flat_index(hier, i_expr, j_expr)
                {
                    self.emit(Insn::NbaAssignArray(NbaAssignArrayData::boxed(
                        array, flat, val_reg, width,
                    )));
                    return true;
                }
                if self.try_packed_path_nba(lhs, val_reg) {
                    return true;
                }
                // Only constant subscripts can be carried unchanged into
                // the scheduler. A computed subscript needs a register snapshot.
                if !self.method_mode
                    && !self.comb_block
                    && self.inlining_stack.is_empty()
                    && let ExprKind::Index { expr: base, index } = &lhs.kind
                    && matches!(index.kind, ExprKind::Number(_))
                    && let ExprKind::Ident(h) = &base.kind
                    && h.root.is_none()
                    && h.path.len() >= 2
                    && h.path
                        .iter()
                        .all(|seg| seg.selects.is_empty() && !seg.scoped)
                    && !self.names_local(&h.path[0].name.name)
                    && self.is_class_signal(&{
                        let mut root = h.clone();
                        root.path.truncate(1);
                        Expression::new(ExprKind::Ident(root), base.span)
                    })
                {
                    self.emit(Insn::NbaMember(val_reg, Box::new(lhs.clone())));
                    return true;
                }
                self.bail("nba_index_other");
                false
            }
            ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right, kind) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right, &bx_range_select2.kind);
                // §7.4.1/§11.5.1: ascending or element-of-collection bases
                // need label mapping the stores below do not emit — AST only.
                // So does a multidimensional packed base, whose select names
                // elements, not bits (the blocking store bails on it too).
                let packed_elements = match &expr.kind {
                    ExprKind::Ident(h) => self.packed_elem_width_of(h).is_some_and(|w| w > 1),
                    _ => false,
                };
                if self.sel_base_needs_ast(expr) || packed_elements {
                    self.bail("nba_range_base_maps");
                    return false;
                }
                if let ExprKind::Ident(hier) = &expr.kind {
                    // §7.4.1, §7.4.3: on a multi-D PACKED vector the labels
                    // count ELEMENTS (`pv[4:3] <= v` on `logic [5:0][7:0] pv`
                    // is 16 bits) — the interpreter's element-aware store, as
                    // in the blocking arm. The bit range below wrote 2 bits.
                    if self.packed_elem_width_of(hier).is_some() {
                        self.bail("nba_range_packed_multid");
                        return false;
                    }
                    if let Some(id) = self.lookup_signal_id(hier) {
                        // §7.4.1: rebase declared indices to physical offsets
                        // for a non-zero-based vector (see the blocking arm).
                        let base_lo = self.declared_low_bound(hier);
                        match kind {
                            RangeKind::Constant => {
                                if let (Some(hi), Some(lo)) =
                                    (self.eval_const_bound(left), self.eval_const_bound(right))
                                {
                                    // §11.5.1: labels below the declared low
                                    // bound are outside the vector; only the
                                    // in-range labels are written, from the
                                    // value's corresponding bits. Entirely
                                    // below: nothing is written.
                                    let (phys_hi, phys_lo) =
                                        (hi as i64 - base_lo, lo as i64 - base_lo);
                                    let (phys_hi, phys_lo) =
                                        (phys_hi.max(phys_lo), phys_hi.min(phys_lo));
                                    if phys_hi < 0
                                        || (phys_lo < 0
                                            && crate::compiler::simulator::oob_select_whole())
                                    {
                                        return true;
                                    }
                                    let val_reg = if phys_lo < 0 {
                                        let shifted = self.alloc_reg();
                                        let amt = self.alloc_reg();
                                        self.emit(Insn::LoadConst(
                                            amt,
                                            Box::new(Value::from_u64((-phys_lo) as u64, 32)),
                                        ));
                                        self.emit(Insn::Shr(shifted, val_reg, amt));
                                        shifted
                                    } else {
                                        val_reg
                                    };
                                    let (hi, lo) = (phys_hi as u32, phys_lo.max(0) as u32);
                                    self.emit(Insn::NbaAssignRange(NbaAssignRangeData::boxed(as_sig_id(id), hi, lo, val_reg)));
                                    return true;
                                }
                            }
                            RangeKind::IndexedUp | RangeKind::IndexedDown => {
                                let width = match self.eval_const_self(right) {
                                    Some(w) if w > 0 => w,
                                    _ => {
                                        self.bail("nba_range_width_nonconst");
                                        return false;
                                    }
                                };
                                let resized = self.alloc_reg();
                                self.emit(Insn::Move(resized, val_reg));
                                self.emit(Insn::Resize(resized, width));
                                let Some(idx) = self.compile_expr(left, 0) else {
                                    self.bail("nba_range_base");
                                    return false;
                                };
                                // §7.4.1: rebase for non-zero-based vectors.
                                let idx = self.rebased_part_base(hier, left, idx);
                                let (hi_reg, lo_reg) = if width == 1 {
                                    (idx, idx)
                                } else {
                                    let delta = self.alloc_reg();
                                    self.emit(Insn::LoadConst(
                                        delta,
                                        Box::new(Value::from_u64((width - 1) as u64, 32)),
                                    ));
                                    let other = self.alloc_reg();
                                    if *kind == RangeKind::IndexedUp {
                                        self.emit(Insn::Add(other, idx, delta));
                                        (other, idx)
                                    } else {
                                        self.emit(Insn::Sub(other, idx, delta));
                                        // §11.5.1 / issue #2028 #3: the low
                                        // bound `idx - (W-1)` can be negative
                                        // (unsigned `idx < W-1` underflows a
                                        // 32-bit `Sub` to 2^32-2). Mark it
                                        // signed so the runtime `to_index`
                                        // recovers the negative bound and
                                        // clips only the dropped low bits
                                        // instead of clobbering the vector.
                                        self.emit(Insn::SetSigned(other));
                                        (idx, other)
                                    }
                                };
                                self.emit(Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(
                                    as_sig_id(id),
                                    hi_reg,
                                    lo_reg,
                                    resized,
                                )));
                                return true;
                            }
                        }
                    }
                }
                // §7.4.3: after an index into a multi-D packed value the
                // labels count ELEMENTS of the next dimension; the arms below
                // place bit ranges. The packed path scales them, else the
                // interpreter's store does.
                if !matches!(expr.kind, ExprKind::Ident(_))
                    && !self.frame_bound_target(expr)
                    && self.part_select_elem(expr).is_some()
                {
                    if self.try_packed_path_nba(lhs, val_reg) {
                        return true;
                    }
                    self.bail("nba_range_elem_slice");
                    return false;
                }
                if let Some(id) = self.flattened_outer_const_signal_id(expr) {
                    match kind {
                        RangeKind::Constant => {
                            if let (Some(hi), Some(lo)) =
                                (self.eval_const_bound(left), self.eval_const_bound(right))
                            {
                                // Flattened element targets: a negative label is left to the interpreter.
                                if hi < 0 || lo < 0 {
                                    self.bail("range_target_negative_bound");
                                    return false;
                                }
                                let (hi, lo) = (hi as u32, lo as u32);
                                self.emit(Insn::NbaAssignRange(NbaAssignRangeData::boxed(as_sig_id(id), hi, lo, val_reg)));
                                return true;
                            }
                        }
                        RangeKind::IndexedUp | RangeKind::IndexedDown => {
                            let width = match self.eval_const_self(right) {
                                Some(w) if w > 0 => w,
                                _ => {
                                    self.bail("nba_range_width_nonconst");
                                    return false;
                                }
                            };
                            let resized = self.alloc_reg();
                            self.emit(Insn::Move(resized, val_reg));
                            self.emit(Insn::Resize(resized, width));
                            let Some(idx) = self.compile_expr(left, 0) else {
                                self.bail("nba_range_base");
                                return false;
                            };
                            let (hi_reg, lo_reg) = if width == 1 {
                                (idx, idx)
                            } else {
                                let delta = self.alloc_reg();
                                self.emit(Insn::LoadConst(
                                    delta,
                                    Box::new(Value::from_u64((width - 1) as u64, 32)),
                                ));
                                let other = self.alloc_reg();
                                if *kind == RangeKind::IndexedUp {
                                    self.emit(Insn::Add(other, idx, delta));
                                    (other, idx)
                                } else {
                                    self.emit(Insn::Sub(other, idx, delta));
                                    (idx, other)
                                }
                            };
                            self.emit(Insn::NbaAssignRangeDyn(NbaAssignRangeDynData::boxed(
                                as_sig_id(id),
                                hi_reg,
                                lo_reg,
                                resized,
                            )));
                            return true;
                        }
                    }
                }
                if *kind == RangeKind::Constant {
                    if let Some((id, hi, lo)) = self.flattened_const_range_target(expr, left, right)
                    {
                        self.emit(Insn::NbaAssignRange(NbaAssignRangeData::boxed(as_sig_id(id), hi, lo, val_reg)));
                        return true;
                    }
                }
                // Handle mem[i][range] <= val — ALL range kinds. This arm
                // used to pass `left`/`right` straight through as (hi, lo),
                // which is only correct for the constant `[hi:lo]` form: for
                // `[base +: W]` they are (base, WIDTH), so a masked byte-lane
                // RAM write (`mem[addr][i*8 +: 8] <= ...`, the lowRISC
                // prim_ram_2p shape) wrote a 9-bit slice at the WRONG offset
                // and corrupted neighbouring lanes. Convert per §11.5.1
                // before emitting.
                if let ExprKind::Index {
                    expr: arr_expr,
                    index,
                } = &expr.kind
                {
                    if let ExprKind::Ident(hier) = &arr_expr.kind {
                        if let Some(name) = self.lookup_array_name(hier) {
                            if let Some(idx_reg) = self.compile_expr(index, 0) {
                                let regs = match kind {
                                    RangeKind::Constant => {
                                        match (
                                            self.compile_expr(left, 0),
                                            self.compile_expr(right, 0),
                                        ) {
                                            (Some(h), Some(l)) => Some((h, l)),
                                            _ => None,
                                        }
                                    }
                                    RangeKind::IndexedUp | RangeKind::IndexedDown => {
                                        let base = self.compile_expr(left, 0);
                                        let w = self
                                            .fold_select_i64(right)
                                            .and_then(|w| u64::try_from(w).ok())
                                            .filter(|&w| w > 0);
                                        match (base, w) {
                                            (Some(b), Some(w)) => {
                                                let other = self.alloc_reg();
                                                let delta = Value::from_u64(w - 1, 32);
                                                if matches!(kind, RangeKind::IndexedUp) {
                                                    // hi = base + w - 1, lo = base
                                                    self.emit(Insn::BinOpConst(BinOpConstData::boxed(
                                                        other,
                                                        b,
                                                        Box::new(delta),
                                                        BinOpConstKind::Add,
                                                    )));
                                                    Some((other, b))
                                                } else {
                                                    // hi = base, lo = base - w + 1
                                                    let dreg = self.alloc_reg();
                                                    self.emit(Insn::LoadConst(
                                                        dreg,
                                                        Box::new(delta),
                                                    ));
                                                    self.emit(Insn::Sub(other, b, dreg));
                                                    Some((b, other))
                                                }
                                            }
                                            _ => None,
                                        }
                                    }
                                };
                                if let Some((hi_reg, lo_reg)) = regs {
                                    let Some((array, idx_reg)) =
                                        self.array_operand_index(name, Some(index), idx_reg)
                                    else {
                                        return false;
                                    };
                                    self.emit(Insn::NbaAssignArrayRange(
                                        NbaAssignArrayRangeData::boxed(
                                            array, idx_reg, hi_reg, lo_reg, val_reg,
                                        ),
                                    ));
                                    return true;
                                }
                            }
                        }
                    }
                }
                if self.try_packed_path_nba(lhs, val_reg) {
                    return true;
                }
                self.bail("nba_range_unresolved");
                false
            }
            ExprKind::Concatenation(parts) => {
                // {a, b, c} <= value: split value into per-part bit ranges and NBA each part.
                // Concatenation is MSB-first: parts[0] is the highest bits.
                // The RHS may be narrower than the concat width (e.g. $signed of a
                // 12-bit expression assigned to a 32-bit concat LHS). Widen first
                // so the per-part RangeSelects see properly sign/zero-extended bits.
                if width > 0 {
                    self.emit(Insn::Resize(val_reg, width));
                }
                let mut part_widths = Vec::with_capacity(parts.len());
                for p in parts {
                    let w = self.infer_lhs_width(p);
                    // A heap-field store uses width 0 to defer sizing to its
                    // receiver. Splitting a concatenation requires concrete
                    // widths; leave this assignment to the interpreter.
                    if w == 0 {
                        self.bail("concat_lhs_dynamic_width");
                        return false;
                    }
                    part_widths.push(w);
                }
                let mut bit_offset: u32 = 0;
                for (i, p) in parts.iter().enumerate().rev() {
                    let pw = part_widths[i];
                    let lo_reg = self.alloc_reg();
                    self.emit(Insn::LoadConst(
                        lo_reg,
                        Box::new(Value::from_u64(bit_offset as u64, 32)),
                    ));
                    let hi_val = bit_offset + pw - 1;
                    let hi_reg = self.alloc_reg();
                    self.emit(Insn::LoadConst(
                        hi_reg,
                        Box::new(Value::from_u64(hi_val as u64, 32)),
                    ));
                    let part_reg = self.alloc_reg();
                    self.emit(Insn::RangeSelect(RangeSelectData::boxed(part_reg, val_reg, hi_reg, lo_reg, pw)));
                    self.emit(Insn::Resize(part_reg, pw));
                    if !self.compile_nba_target(p, part_reg, pw) {
                        return false;
                    }
                    bit_offset += pw;
                }
                true
            }
            ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                // `arr[i].m <= v`: splice the member's static bit range into
                // the selected ELEMENT, via the same NbaAssignArrayRange the
                // `arr[i][hi:lo]` form uses.
                if let Some((array, idx_reg, hi_reg, lo_reg, resized)) =
                    self.packed_array_member_store(expr, &member.name, val_reg)
                {
                    self.emit(Insn::NbaAssignArrayRange(NbaAssignArrayRangeData::boxed(
                        array, idx_reg, hi_reg, lo_reg, resized,
                    )));
                    return true;
                }
                if self.try_packed_path_nba(lhs, val_reg) {
                    return true;
                }
                // `s.e[1].dw[0].value <= v`: one static range of `s`.
                if let Some((base_id, key, member, off, mw)) =
                    self.packed_const_member_path_target(lhs)
                    && let Some(two_state) =
                        self.packed_member_store_two_state(base_id, &key, &member)
                {
                    let resized = self.alloc_reg();
                    self.emit(Insn::Move(resized, val_reg));
                    self.emit(Insn::Resize(resized, mw));
                    if two_state && !self.stored_value_two_state(resized) {
                        self.emit(Insn::DropXz(resized));
                    }
                    self.emit(Insn::NbaAssignRange(NbaAssignRangeData::boxed(
                        as_sig_id(base_id),
                        off + mw - 1,
                        off,
                        resized,
                    )));
                    return true;
                }
                self.bail("nba_member_access");
                false
            }
            _ => {
                self.bail("nba_other");
                false
            }
        }
    }

    /// class-perf P2: a STRING member store target — bare this-relative
    /// (`m_leaf_name = name`) or a dotted handle-chain leaf
    /// (`obj.m_name = s`). Only admits names in `string_member_names`
    /// (the P1 load universe — bare-key stable, instance members); the
    /// RHS has already been checked string-valued by the caller. Unlike
    /// the integral chain store, the dotted form needs no shadow guard (see
    /// the arm below).
    pub(super) fn method_string_store_target(&mut self, lhs: &Expression, val_reg: RegId) -> bool {
        if let ExprKind::Ident(h) = &lhs.kind
            && self.method_mode
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let bare = h.path[0].name.name.as_str();
            if !self.local_var_regs.contains_key(bare) && self.string_member_names.contains(bare) {
                let Some(this) = self.method_this_reg else {
                    return false;
                };
                let hint = self.member_slot_hint(self.method_class.as_deref(), bare);
                self.emit(Insn::StoreClassMember(ClassMemberData::boxed(
                    this,
                    val_reg,
                    ClassMemberRef::new(bare, hint),
                )));
                return true;
            }
            return false;
        }
        // Like the dotted string READ (Step 9a), a string member's heap slot
        // holds the text verbatim under its bare key, so `this.name = name`
        // (a formal shadowing the member) stores faithfully too.
        if let ExprKind::MemberAccess(bx_member_access2) = &lhs.kind
            && self.method_mode
            && self.method_handle_chain_ok(&bx_member_access2.expr)
            && self.method_instance_field_ok(&bx_member_access2.expr, &bx_member_access2.member.name)
            && self.string_member_names.contains(bx_member_access2.member.name.as_str())
        {let (base, member) = (&bx_member_access2.expr, &bx_member_access2.member);
            let handle_reg = match self.method_member_handle_reg(base) {
                Some(r) => r,
                None => match self.compile_expr(base, 0) {
                    Some(r) => r,
                    None => return false,
                },
            };
            let recv_cls = self.method_handle_chain_class(base);
            let hint = self.member_slot_hint(recv_cls.as_deref(), &member.name);
            self.emit(Insn::StoreClassMember(ClassMemberData::boxed(
                handle_reg,
                val_reg,
                ClassMemberRef::new(member.name.as_str(), hint),
            )));
            return true;
        }
        false
    }

    /// `arr[i][j] = v` on a 1-D unpacked array, or `m[i][j][k] = v` on a
    /// 2-D/N-D one with constant array indices: a store into ONE BIT of one
    /// element (§7.4.2: every element is a packed vector of its own, and the
    /// trailing select addresses a bit inside it, §11.5.1). A 1-D element
    /// takes the store the `arr[i][j:j]` part-select arm emits; a
    /// constant N-D element names its own signal. `elem` is the element
    /// reference, `bit` the trailing select.
    ///
    /// Only a CONSTANT bit of a plain vector element is handled: a multi-D
    /// packed element's trailing index selects a slice, and a string's
    /// selects a character. `None` leaves every other shape to the caller.
    /// Label-mapped elements (ascending or non-zero-based) never get here:
    /// `sel_base_needs_ast` sends them to the interpreter first.
    fn compile_unpacked_elem_bit_store(
        &mut self,
        elem: &Expression,
        bit: &Expression,
        val_reg: RegId,
    ) -> Option<bool> {
        let target = self.plain_unpacked_elem(elem)?;
        let Some(b) = self.eval_const_bound(bit) else {
            return self.compile_unpacked_elem_dyn_bit_store(target, elem, bit, val_reg);
        };
        let b = u32::try_from(b).ok()?;
        match target {
            Ok(name) => {
                let ExprKind::Index {
                    index: elem_idx, ..
                } = &elem.kind
                else {
                    return None;
                };
                let Some(idx_reg) = self.compile_expr(elem_idx, 0) else {
                    return Some(false);
                };
                let b_reg = self.alloc_reg();
                self.emit(Insn::LoadConst(
                    b_reg,
                    Box::new(Value::from_u64(b as u64, 32)),
                ));
                let Some((array, idx_reg)) =
                    self.array_operand_index(name, Some(elem_idx), idx_reg)
                else {
                    return Some(false);
                };
                self.emit(Insn::BlockingAssignArrayRange(
                    BlockingAssignArrayRangeData::boxed(array, idx_reg, b_reg, b_reg, val_reg),
                ));
            }
            Err(id) => {
                if b >= self.signal_widths[id] {
                    return None;
                }
                let resized = self.alloc_reg();
                self.emit(Insn::Move(resized, val_reg));
                self.emit(Insn::Resize(resized, 1));
                self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(as_sig_id(id), b, b, resized)));
            }
        }
        Some(true)
    }

    /// §11.5.1: `a[i][j] = v` where `a` is a 1-D unpacked array of plain
    /// vectors and the bit index `j` is known only at run time, as in a loop
    /// that copies an element bit by bit. The bit index is an offset (the
    /// element range is `[N-1:0]`; other ranges went to the interpreter
    /// already), and an x/z, negative or too large index writes nothing, so
    /// it is tested in full before the store. Both indices are evaluated
    /// first, the element index before the bit index as the interpreter
    /// does, so a call in either runs also when the bit index then selects
    /// nothing. Every other shape returns `None` and keeps the interpreter.
    fn compile_unpacked_elem_dyn_bit_store(
        &mut self,
        target: Result<String, usize>,
        elem: &Expression,
        bit: &Expression,
        val_reg: RegId,
    ) -> Option<bool> {
        let Ok(name) = target else {
            return None;
        };
        let ExprKind::Index {
            index: elem_idx, ..
        } = &elem.kind
        else {
            return None;
        };
        let w = self
            .arrays
            .get(&name)
            .map(|&(_, _, w)| w)
            .filter(|&w| w > 0)?;
        let signed = self.expr_signedness(bit)?;
        let Some(idx_reg) = self.compile_expr(elem_idx, 0) else {
            return Some(false);
        };
        let Some(bit_reg) = self.compile_expr(bit, 0) else {
            return Some(false);
        };
        let known = self.alloc_reg();
        let limit = self.alloc_reg();
        let mut limit_val = Value::from_u64(u64::from(w), 64);
        if signed {
            let zero = self.alloc_reg();
            let mut zero_val = Value::from_u64(0, 64);
            zero_val.is_signed = true;
            limit_val.is_signed = true;
            self.emit(Insn::LoadConst(zero, Box::new(zero_val)));
            self.emit(Insn::LoadConst(limit, Box::new(limit_val)));
            let below_end = self.alloc_reg();
            self.emit(Insn::Geq(known, bit_reg, zero));
            self.emit(Insn::Lt(below_end, bit_reg, limit));
            self.emit(Insn::BitAnd(known, known, below_end));
        } else {
            self.emit(Insn::LoadConst(limit, Box::new(limit_val)));
            self.emit(Insn::Lt(known, bit_reg, limit));
        }
        let skip = self.insns.len();
        self.emit(Insn::BranchIfFalse(known, 0));
        let Some((array, idx_reg)) = self.array_operand_index(name, Some(elem_idx), idx_reg) else {
            return Some(false);
        };
        self.emit(Insn::BlockingAssignArrayRange(
            BlockingAssignArrayRangeData::boxed(array, idx_reg, bit_reg, bit_reg, val_reg),
        ));
        let end = self.insns.len() as u32;
        self.insns[skip] = Insn::BranchIfFalse(known, end);
        Some(true)
    }

    /// Is `elem` one element of an unpacked array whose elements are plain
    /// vectors, so that one more index selects a single BIT (§11.5.1)?
    /// `Ok(array)` for an element of a 1-D array (any index), `Err(id)` for a
    /// 2-D/N-D element named by constant indices (its own signal). A
    /// multi-D packed element (the index selects a slice) and a string (a
    /// character) are not.
    pub(super) fn plain_unpacked_elem(&self, elem: &Expression) -> Option<Result<String, usize>> {
        let ExprKind::Index { expr: arr_expr, .. } = &elem.kind else {
            return None;
        };
        let mut root = arr_expr.as_ref();
        while let ExprKind::Index { expr, .. } = &root.kind {
            root = expr;
        }
        let ExprKind::Ident(root_hier) = &root.kind else {
            return None;
        };
        if self.is_packed_multi_dim(root_hier)
            || self
                .packed_full_dims_of(root_hier)
                .is_some_and(|d| d.len() > 1)
            || self.signal_is_string_name(root_hier)
        {
            return None;
        }
        if let ExprKind::Ident(ah) = &arr_expr.kind {
            return self.lookup_array_name(ah).map(Ok);
        }
        self.const_multi_dim_array_elem_signal_id(elem).map(Err)
    }

    /// §11.5.1/§11.5.2 bit or part-select STORE into a register-backed
    /// integral local — `v[6:4] = c[3:1]`, `cur[b*8 +: 8] = d`, `x[i] = b` —
    /// as a splice on the register that keeps every other bit as it is, z
    /// included (see `emit_const_splice` and `emit_dynamic_splice`). None
    /// when `lhs` is not such a store (the caller's other paths decide);
    /// Some(false) on a compile failure.
    ///
    /// Only locals whose declared range is `[N-1:0]` qualify (`LocalKind::Int`
    /// records exactly those), so an index is a bit offset. A select writes
    /// exactly its in-range bits, and one with an x/z bit in its index
    /// writes nothing.
    fn compile_local_select_store(&mut self, lhs: &Expression, val_reg: RegId) -> Option<bool> {
        // (base ident, lsb expression or constant range, field width)
        enum Sel<'e> {
            Bit(&'e Expression),
            Range(RangeKind, &'e Expression, &'e Expression),
        }
        let (h, sel) = match &lhs.kind {
            ExprKind::Index { expr, index } => match &expr.kind {
                ExprKind::Ident(h) => (h, Sel::Bit(index)),
                _ => return None,
            },
            ExprKind::RangeSelect(bx_range_select3) => { let (expr, kind, left, right) = (&bx_range_select3.expr, &bx_range_select3.kind, &bx_range_select3.left, &bx_range_select3.right); match &expr.kind {
                ExprKind::Ident(h) => (h, Sel::Range(*kind, left, right)),
                _ => return None,
            } },
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.len() == 1 => {
                (h, Sel::Bit(&h.path[0].selects[0]))
            }
            _ => return None,
        };
        if h.root.is_some() || h.path.len() != 1 {
            return None;
        }
        let name = h.path[0].name.name.as_str();
        let &(yreg, yw) = self.local_var_regs.get(name)?;
        if !matches!(self.local_kinds.get(&yreg), Some(LocalKind::Int { .. }))
            || self.local_var_elem.contains_key(name)
            || self.process_local_names.contains(name)
            || yw == 0
        {
            return None;
        }
        // (constant lsb, or dynamic lsb register) and the field width.
        let (lo_const, lo_expr, fw): (Option<i64>, Option<&Expression>, i64) = match sel {
            Sel::Bit(ix) => match self.fold_select_i64(ix) {
                Some(c) => (Some(c), None, 1),
                None => (None, Some(ix), 1),
            },
            Sel::Range(RangeKind::Constant, l, r) => {
                let (Some(l), Some(r)) = (self.fold_select_i64(l), self.fold_select_i64(r)) else {
                    return None;
                };
                if l < r {
                    // A reversed select on a descending local is illegal.
                    return None;
                }
                (Some(r), None, l - r + 1)
            }
            Sel::Range(kind, b, w) => {
                let w = self.fold_select_i64(w).filter(|&w| w > 0)?;
                match (kind, self.fold_select_i64(b)) {
                    (RangeKind::IndexedUp, Some(c)) => (Some(c), None, w),
                    (RangeKind::IndexedDown, Some(c)) => (Some(c - w + 1), None, w),
                    (RangeKind::IndexedUp, None) => (None, Some(b), w),
                    // `b -: w` at run time can reach below bit 0.
                    _ => return None,
                }
            }
        };
        // A constant field moves by selects and a concatenation, which take
        // any width; a run-time one is spliced in at most 64 bits.
        let max_fw = if lo_const.is_some() {
            i64::from(u32::MAX)
        } else {
            64
        };
        if fw > max_fw {
            return None;
        }
        match (lo_const, lo_expr) {
            (Some(lo), _) => {
                // Clip the field to the local's bits: below 0 drops the
                // value's low bits, above N-1 its high bits.
                let full = fw;
                let (mut lo, mut fw, mut vshift) = (lo, fw, 0i64);
                if lo < 0 {
                    vshift = -lo;
                    fw += lo;
                    lo = 0;
                }
                if fw <= 0 || lo >= yw as i64 {
                    return Some(true);
                }
                let fw = fw.min(yw as i64 - lo) as u32;
                let lo = lo as u32;
                let vex = self.alloc_reg();
                self.emit(Insn::Move(vex, val_reg));
                // §13.5.3, §10.7: the value of an output argument still has
                // its formal's type. Convert it to the whole select before
                // dropping bits, so that its sign and a real's value survive.
                if i64::from(fw) < full {
                    self.emit(Insn::Resize(vex, full as u32));
                }
                if vshift > 0 {
                    let k = self.alloc_reg();
                    self.emit(Insn::LoadConst(
                        k,
                        Box::new(Value::from_u64(vshift as u64, 32)),
                    ));
                    self.emit(Insn::ClearSigned(vex));
                    self.emit(Insn::Shr(vex, vex, k));
                }
                self.emit(Insn::Resize(vex, fw));
                self.emit(Insn::ClearSigned(vex));
                let merged = self.emit_const_splice(yreg, yw, lo, fw, vex);
                self.emit(Insn::Move(yreg, merged));
                self.emit(Insn::Resize(yreg, yw));
                self.emit_local_fit(yreg);
                Some(true)
            }
            (None, Some(ix)) => {
                let fw = fw as u32;
                let signed = self.expr_signedness(ix)?;
                // A negative part-select base may still overlap the local.
                if signed && fw != 1 {
                    return self.compile_local_signed_part_store(ix, yreg, yw, fw, val_reg);
                }
                let Some(lo_reg) = self.compile_expr(ix, 0) else {
                    return Some(false);
                };
                // §11.5.1: an unknown index, or one at or past the local's
                // width, writes nothing. Test the full value before
                // shifting: a narrow -1 can otherwise address a valid
                // positive bit, and a wide positive index can wrap when
                // converted to a shift.
                let known = self.alloc_reg();
                let limit = self.alloc_reg();
                let mut limit_val = Value::from_u64(u64::from(yw), 64);
                limit_val.is_signed = signed;
                self.emit(Insn::LoadConst(limit, Box::new(limit_val)));
                self.emit(Insn::Lt(known, lo_reg, limit));
                if signed {
                    let zero = self.alloc_reg();
                    let mut zero_val = Value::from_u64(0, 64);
                    zero_val.is_signed = true;
                    self.emit(Insn::LoadConst(zero, Box::new(zero_val)));
                    let not_below = self.alloc_reg();
                    self.emit(Insn::Geq(not_below, lo_reg, zero));
                    self.emit(Insn::BitAnd(known, known, not_below));
                }
                let skip = self.insns.len();
                self.emit(Insn::BranchIfFalse(known, 0));
                let vex = self.alloc_reg();
                self.emit(Insn::Move(vex, val_reg));
                self.emit(Insn::Resize(vex, fw));
                self.emit(Insn::ClearSigned(vex));
                // The field starts at `lo`, inside the local; only the bits
                // up to `yw - 1` are written.
                self.emit_dynamic_splice(yreg, yw, (lo_reg, None), 0, fw, vex);
                self.emit(Insn::Resize(yreg, yw));
                self.emit_local_fit(yreg);
                let end = self.insns.len() as u32;
                self.insns[skip] = Insn::BranchIfFalse(known, end);
                Some(true)
            }
            (None, None) => None,
        }
    }

    /// §11.5.1, §6.3.1: `y` (`yw` bits in `yreg`) with its bits
    /// `[lo +: fw]` replaced by `vex`, an unsigned `fw`-bit register, and
    /// every other bit kept as it is: `{y[yw-1:lo+fw], vex, y[lo-1:0]}`.
    /// A mask merge `(y & keep) | (v << lo)` turns each z of `y` into x,
    /// since `z & 1` and `z | 0` are x; selects and concatenations move
    /// bits without changing them. `lo + fw` is at most `yw`.
    pub(super) fn emit_const_splice(
        &mut self,
        yreg: RegId,
        yw: u32,
        lo: u32,
        fw: u32,
        vex: RegId,
    ) -> RegId {
        let mut parts = Vec::with_capacity(3);
        if lo + fw < yw {
            let hi = self.alloc_reg();
            self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(hi, yreg, yw - 1, lo + fw)));
            parts.push(hi);
        }
        let field = self.alloc_reg();
        self.emit(Insn::MoveResize(field, vex, fw));
        parts.push(field);
        if lo > 0 {
            let low = self.alloc_reg();
            self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(low, yreg, lo - 1, 0)));
            parts.push(low);
        }
        if parts.len() == 1 {
            return field;
        }
        let out = self.alloc_reg();
        self.emit(Insn::Concat(out, Box::new(parts)));
        out
    }

    /// §11.5.1, §6.3.1: write `vex`, an unsigned `fw`-bit register, into
    /// the local `yreg` of `yw` bits from a known run-time bit `b` up,
    /// leaving every other bit as it is, z included; only the field's bits
    /// inside `[yw-1:0]` are written. `shifts` is `(up, down)`: `up` holds
    /// `b + pad_lo` (`b` is at least `-pad_lo` and below `yw`), and `down`,
    /// for a `b` that may be negative, holds `-b` as an unsigned 64-bit
    /// count (see `compile_local_signed_part_store`).
    ///
    /// The splice rotates `{0, y, 0}` (`pad_lo` zeros below `y`, `fw - 1`
    /// above) right by `b + pad_lo`, so the field is its low `fw` bits,
    /// replaces them, and rotates back: concatenations, shifts and constant
    /// selects, which move bits without changing them. Each rotation
    /// shifts a doubled copy. When that copy is wider than 64 bits the
    /// splice would leave a 64-bit register, so the block keeps the mask
    /// merge (`(y & ~(m << b)) | (v << b)`) for a `y` and `vex` with no z,
    /// the case it is exact for, and rotates only otherwise; a 2-state
    /// local holds no z and always takes the merge.
    fn emit_dynamic_splice(
        &mut self,
        yreg: RegId,
        yw: u32,
        (up, down): (RegId, Option<RegId>),
        pad_lo: u32,
        fw: u32,
        vex: RegId,
    ) {
        let two_state = matches!(
            self.local_kinds.get(&yreg),
            Some(LocalKind::Int {
                two_state: true,
                ..
            })
        );
        let rot_w = pad_lo + yw + (fw - 1);
        if !two_state && 2 * rot_w <= 64 {
            let out = self.emit_rotated_splice(yreg, yw, up, pad_lo, fw, vex);
            self.emit(Insn::Move(yreg, out));
            return;
        }
        let mut jump_end = None;
        if !two_state {
            // z-free `y` and `vex`: each equals itself ANDed with ones,
            // which turns only a z bit into x.
            let mut no_z = None;
            for (r, w) in [(yreg, yw), (vex, fw)] {
                let ones = self.alloc_reg();
                self.emit(Insn::LoadConst(ones, Box::new(Value::ones(w))));
                let anded = self.alloc_reg();
                self.emit(Insn::BitAnd(anded, r, ones));
                let same = self.alloc_reg();
                self.emit(Insn::CaseEq(same, anded, r));
                no_z = Some(match no_z {
                    None => same,
                    Some(prev) => {
                        let both = self.alloc_reg();
                        self.emit(Insn::BitAnd(both, prev, same));
                        both
                    }
                });
            }
            let no_z = no_z.expect("two operands");
            let to_slow = self.insns.len();
            self.emit(Insn::BranchIfFalse(no_z, 0));
            self.emit_mask_merge(yreg, yw, (up, down), pad_lo, fw, vex);
            jump_end = Some(self.insns.len());
            self.emit(Insn::Jump(0));
            let slow = self.insns.len() as u32;
            self.insns[to_slow] = Insn::BranchIfFalse(no_z, slow);
            let out = self.emit_rotated_splice(yreg, yw, up, pad_lo, fw, vex);
            self.emit(Insn::Move(yreg, out));
        } else {
            self.emit_mask_merge(yreg, yw, (up, down), pad_lo, fw, vex);
        }
        if let Some(j) = jump_end {
            let end = self.insns.len() as u32;
            self.insns[j] = Insn::Jump(end);
        }
    }

    /// The splice of `emit_dynamic_splice` by rotation; returns the new
    /// value of `y`, `yw` bits.
    fn emit_rotated_splice(
        &mut self,
        yreg: RegId,
        yw: u32,
        pos: RegId,
        pad_lo: u32,
        fw: u32,
        vex: RegId,
    ) -> RegId {
        let pad_hi = fw - 1;
        let w = pad_lo + yw + pad_hi;
        let zeros = |c: &mut Self, n: u32| {
            let z = c.alloc_reg();
            c.emit(Insn::LoadConst(z, Box::new(Value::from_u64(0, n))));
            z
        };
        let mut padded = Vec::with_capacity(3);
        if pad_hi > 0 {
            padded.push(zeros(self, pad_hi));
        }
        padded.push(yreg);
        if pad_lo > 0 {
            padded.push(zeros(self, pad_lo));
        }
        let ext = if padded.len() == 1 {
            yreg
        } else {
            let r = self.alloc_reg();
            self.emit(Insn::Concat(r, Box::new(padded)));
            r
        };
        // Rotate right by `pos`: the low `w` bits of `{ext, ext} >> pos`.
        let twice = self.alloc_reg();
        self.emit(Insn::Concat(twice, Box::new(vec![ext, ext])));
        let shifted = self.alloc_reg();
        self.emit(Insn::Shr(shifted, twice, pos));
        let field = self.alloc_reg();
        self.emit(Insn::MoveResize(field, vex, fw));
        // A field as wide as the rotated vector (a 1-bit local) is all of it.
        let placed = if w > fw {
            let upper = self.alloc_reg();
            self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(upper, shifted, w - 1, fw)));
            let placed = self.alloc_reg();
            self.emit(Insn::Concat(placed, Box::new(vec![upper, field])));
            placed
        } else {
            field
        };
        // Rotate left by `pos`: the high `w` bits of `{placed, placed} << pos`.
        let twice2 = self.alloc_reg();
        self.emit(Insn::Concat(twice2, Box::new(vec![placed, placed])));
        let back = self.alloc_reg();
        self.emit(Insn::Shl(back, twice2, pos));
        let out = self.alloc_reg();
        self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
            out,
            back,
            w + pad_lo + yw - 1,
            w + pad_lo,
        )));
        out
    }

    /// The splice of `emit_dynamic_splice` as a mask merge, exact when
    /// neither `y` nor `vex` holds a z: the field and the value are placed
    /// by `<< up` (`b + pad_lo`, with `pad_lo` 0 here) and, for a `b` that
    /// may be negative, also by `>> down`; for each sign of `b` one of the
    /// two counts is past every width and contributes nothing.
    fn emit_mask_merge(
        &mut self,
        yreg: RegId,
        yw: u32,
        (up, down): (RegId, Option<RegId>),
        pad_lo: u32,
        fw: u32,
        vex: RegId,
    ) {
        // `up` counts from the low pad; the merge counts from bit 0.
        let up = if pad_lo > 0 {
            let k = self.alloc_reg();
            self.emit(Insn::LoadConst(
                k,
                Box::new(Value::from_u64(u64::from(pad_lo), 64)),
            ));
            let r = self.alloc_reg();
            self.emit(Insn::Sub(r, up, k));
            self.emit(Insn::Resize(r, 64));
            self.emit(Insn::ClearSigned(r));
            r
        } else {
            up
        };
        let ones = if fw >= 64 {
            Value::from_u64(u64::MAX, 64)
        } else {
            Value::from_u64((1u64 << fw) - 1, fw)
        };
        let mask = self.alloc_reg();
        self.emit(Insn::LoadConst(mask, Box::new(ones.resize(yw))));
        let wide = self.alloc_reg();
        self.emit(Insn::MoveResize(wide, vex, yw));
        let (mut field, mut placed) = (self.alloc_reg(), self.alloc_reg());
        self.emit(Insn::Shl(field, mask, up));
        self.emit(Insn::Shl(placed, wide, up));
        if let Some(down) = down {
            let (m_down, v_down) = (self.alloc_reg(), self.alloc_reg());
            self.emit(Insn::Shr(m_down, mask, down));
            self.emit(Insn::Shr(v_down, wide, down));
            let (f, p) = (self.alloc_reg(), self.alloc_reg());
            self.emit(Insn::BitOr(f, field, m_down));
            self.emit(Insn::BitOr(p, placed, v_down));
            (field, placed) = (f, p);
        }
        let inv = self.alloc_reg();
        self.emit(Insn::BitNot(inv, field));
        let cleared = self.alloc_reg();
        self.emit(Insn::BitAnd(cleared, yreg, inv));
        let merged = self.alloc_reg();
        self.emit(Insn::BitOr(merged, cleared, placed));
        self.emit(Insn::Move(yreg, merged));
    }

    /// §7.5, §7.10: a blocking store of an element of a design-scope dynamic
    /// array or queue (`q[i] = v`), or of a member of a packed-struct element
    /// (`q[i].m = v`). The index and the value are computed here and the
    /// interpreter's own store of `q[<index>]` runs on them
    /// (`Insn::StoreDynElem`), so growth at `size()`, ignored writes and the
    /// element fit stay exactly the interpreter's (see `store_dyn_elem` for
    /// a member store). None leaves the target to the other arms (which
    /// bail); Some(false) is a failed compile.
    fn compile_dyn_elem_store(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        width: u32,
    ) -> Option<bool> {
        if self.method_mode || !self.allow_ast_fallback || !self.allow_expr_fallback {
            return None;
        }
        let (elem_expr, member) = match &lhs.kind {
            ExprKind::Index { .. } => (lhs, None),
            ExprKind::MemberAccess(bx_member_access3)
                if matches!(bx_member_access3.expr.kind, ExprKind::Index { .. }) =>
            {let (expr, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                (expr.as_ref(), Some(member.name.as_str()))
            }
            _ => return None,
        };
        let ExprKind::Index { expr: base, index } = &elem_expr.kind else {
            return None;
        };
        let ExprKind::Ident(hier) = &base.kind else {
            return None;
        };
        if hier.root.is_some() || hier.path.iter().any(|seg| !seg.selects.is_empty()) {
            return None;
        }
        let head = hier.path[0].name.name.as_str();
        if self.local_var_regs.contains_key(head)
            || self.process_local_names.contains(head)
            || self.local_coll_names.contains(head)
            || self.signal_is_string_name(hier)
        {
            return None;
        }
        let name = self.lookup_array_name(hier)?;
        if !self.is_dynamic_collection(&name) {
            return None;
        }
        // §7.10.1: `$` names the queue's last index, which only the
        // interpreter's own index evaluation binds.
        fn has_dollar(e: &Expression) -> bool {
            let mut found = false;
            crate::type_lint::visit_expr(e, &mut |x| {
                found |= matches!(x.kind, ExprKind::Dollar);
            });
            found
        }
        if has_dollar(index) {
            return None;
        }
        // An integral element with placeholder cells: its type is known, and
        // the value arrives fitted to it (a real or string element keeps the
        // interpreter's own conversions).
        let cells = self
            .array_first_id
            .and_then(|m| m.get(name.as_str()).copied())?;
        let elem_w = *self.signal_widths.get(cells.0)?;
        if elem_w == 0
            || self
                .signal_real
                .is_some_and(|r| r.get(cells.0) == Some(&true))
        {
            return None;
        }
        let field = match member {
            None if width == elem_w => None,
            None => return None,
            Some(m) => {
                let (_, layout) = self.packed_struct_layout_for_hier(hier)?;
                let f = layout.get(m)?;
                if f.width == 0 || f.width != width || f.offset + f.width > elem_w {
                    return None;
                }
                Some((f.offset, f.width))
            }
        };
        let Some(idx) = self.compile_expr(index, 0) else {
            self.bail("dyn_elem_store_index");
            return Some(false);
        };
        let marker = Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: crate::compiler::simulator::VM_INDEX_MARKER.to_string(),
                args: Vec::new(),
            })),
            index.span,
        );
        let elem_lvalue = Expression::new(
            ExprKind::Index {
                expr: base.clone(),
                index: Box::new(marker),
            },
            elem_expr.span,
        );
        let member = match (field, member) {
            (Some((offset, width)), Some(m)) => Some(Box::new(DynMemberStore {
                lvalue: Arc::new(Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(elem_lvalue.clone()),
                        member: crate::ast::Identifier {
                            name: m.to_string(),
                            span: lhs.span,
                        },
                        scoped: false,
                    })),
                    lhs.span,
                )),
                elem: DynElemOp {
                    size_key: format!("{name}.size").into_boxed_str(),
                    name: name.into_boxed_str(),
                    cells: Some(cells),
                    ctx_width: elem_w,
                },
                offset,
                width,
            })),
            _ => None,
        };
        self.emit(Insn::StoreDynElem(StoreDynElemData::boxed(
            Box::new(DynStoreOp {
                lvalue: Arc::new(elem_lvalue),
                member,
            }),
            idx,
            val_reg,
        )));
        Some(true)
    }

    /// `y[b +: fw] = v` on a register-backed integral local with a SIGNED
    /// run-time base `b` (`tmp[(i*8)+:8]` with `int i`). §11.5.1: the bits of
    /// the field inside the local are written and the rest dropped, which a
    /// negative base still overlaps (`y[-4 +: 8]` writes `y[3:0]` from the
    /// value's high nibble); an x/z base, or one whose field misses the
    /// local, writes nothing. Only bases of at most 32 bits, so the 64-bit
    /// counts formed from one cannot wrap to a small shift.
    fn compile_local_signed_part_store(
        &mut self,
        ix: &Expression,
        yreg: RegId,
        yw: u32,
        fw: u32,
        val_reg: RegId,
    ) -> Option<bool> {
        if !(1..=32).contains(&self.lrm_self_width(ix)) {
            return None;
        }
        let Some(b) = self.compile_expr(ix, 0) else {
            return Some(false);
        };
        let signed64 = |v: i64| {
            let mut c = Value::from_u64(v as u64, 64);
            c.is_signed = true;
            Box::new(c)
        };
        let b64 = self.alloc_reg();
        self.emit(Insn::MoveResize(b64, b, 64));
        // The field `[b +: fw]` overlaps `[yw-1:0]` when
        // `-(fw - 1) <= b < yw`; an x/z `b` fails both tests.
        let pad = fw - 1;
        let (lo_c, hi_c) = (self.alloc_reg(), self.alloc_reg());
        self.emit(Insn::LoadConst(lo_c, signed64(-i64::from(pad))));
        self.emit(Insn::LoadConst(hi_c, signed64(i64::from(yw))));
        let (from, below, known) = (self.alloc_reg(), self.alloc_reg(), self.alloc_reg());
        self.emit(Insn::Geq(from, b64, lo_c));
        self.emit(Insn::Lt(below, b64, hi_c));
        self.emit(Insn::BitAnd(known, from, below));
        let skip = self.insns.len();
        self.emit(Insn::BranchIfFalse(known, 0));
        // Both counts as unsigned 64-bit patterns: `up = b + pad`, at least
        // 0, and `down = -b`.
        let pad_c = self.alloc_reg();
        self.emit(Insn::LoadConst(pad_c, signed64(i64::from(pad))));
        let up = self.alloc_reg();
        self.emit(Insn::Add(up, b64, pad_c));
        self.emit(Insn::Resize(up, 64));
        self.emit(Insn::ClearSigned(up));
        let zero = self.alloc_reg();
        self.emit(Insn::LoadConst(zero, Box::new(Value::from_u64(0, 64))));
        let down = self.alloc_reg();
        self.emit(Insn::Sub(down, zero, b64));
        self.emit(Insn::Resize(down, 64));
        self.emit(Insn::ClearSigned(down));
        let vex = self.alloc_reg();
        self.emit(Insn::Move(vex, val_reg));
        self.emit(Insn::Resize(vex, fw));
        self.emit(Insn::ClearSigned(vex));
        self.emit_dynamic_splice(yreg, yw, (up, Some(down)), pad, fw, vex);
        self.emit(Insn::Resize(yreg, yw));
        self.emit_local_fit(yreg);
        let end = self.insns.len() as u32;
        self.insns[skip] = Insn::BranchIfFalse(known, end);
        Some(true)
    }

    /// Whether `e` selects, through two or more indices, an array member
    /// reached through a select (`lane[0].nest[1][2]`).
    pub(super) fn inst_array_multidim_elem(&self, e: &Expression) -> bool {
        let ExprKind::Index { expr: inner, .. } = &e.kind else {
            return false;
        };
        if !matches!(inner.kind, ExprKind::Index { .. })
            || !crate::compiler::simulator::Simulator::select_entered_member_shape(inner)
        {
            return false;
        }
        // An element of a variable (`sa[1].f0[3][7]` of an array of
        // structures) is not a scope; it compiles as before.
        let Some(root) = crate::compiler::simulator::Simulator::expr_root_first_seg(inner) else {
            return false;
        };
        !self.arrays.contains_key(root)
            && !self.scope_hint.as_ref().is_some_and(|scope| {
                self.arrays
                    .contains_key(format!("{}.{}", scope, root).as_str())
            })
    }

    /// §6.21, §13.4: a target rooted in a formal or local stores to it,
    /// never to a design signal of its name (`frame_chain_hides`).
    pub(super) fn compile_blocking_target(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        width: u32,
    ) -> bool {
        let start = self.insns.len();
        self.compile_blocking_target_unchecked(lhs, val_reg, width)
            && !self.frame_chain_hides(lhs, start)
    }

    /// Emits the store of `val_reg` to `lhs` (`lhs = v`), or returns false if
    /// it can't be compiled. It doesn't check whether the store touches a design
    /// signal that a formal or local hides: `compile_blocking_target` does.
    fn compile_blocking_target_unchecked(
        &mut self,
        lhs: &Expression,
        val_reg: RegId,
        width: u32,
    ) -> bool {
        if self.fixed_element(lhs).is_some() {
            return self.emit_fixed_element(lhs, Some(val_reg)).is_some();
        }
        if self.method_mode
            && let Some(ok) = self.compile_vif_store(lhs, val_reg)
        {
            return ok;
        }
        // §13.5.2: a frame formal lives in the activation frame only.
        if self.targets_frame_formal(lhs) {
            self.bail("frame_formal_target");
            return false;
        }
        // §7.4.2: an element of a two-dimensional local bank; any other
        // shape over one (a row, a select inside an element) stays on the
        // interpreter.
        if !self.local_array_regs.is_empty()
            && matches!(
                lhs.kind,
                ExprKind::Index { .. } | ExprKind::RangeSelect(_) | ExprKind::Ident(_)
            )
            && self.local_bank2_root(lhs).is_some()
        {
            if let Some((bank, i, j)) = self.local_bank2_elem(lhs) {
                return self.compile_local_bank2_write(bank, i, j, val_reg);
            }
            self.bail("local_array2_target");
            return false;
        }
        if matches!(lhs.kind, ExprKind::Index { .. } | ExprKind::RangeSelect(_) | ExprKind::MemberAccess(_))
            && self.unnormalized_struct_formal_base(lhs, true)
        {
            self.bail("formal_packed_outer_dim_target");
            return false;
        }
        // §8.23: explicit `Cls::member = v` is a class-scope store, not
        // a shadowing property's member; the AST path resolves it exactly.
        if matches!(&lhs.kind, ExprKind::MemberAccess(access) if access.scoped) {
            self.bail("blocking_target_scoped_member");
            return false;
        }
        if self.inst_array_multidim_elem(lhs) {
            self.bail("inst_array_member");
            return false;
        }
        let val_reg = self.two_state_select_value(lhs, val_reg);
        // class-perf D.5: a struct-member STORE through a bare unpacked-struct
        // instance property of `this` (`p.a = e`) lowers to a
        // `ClassMemberRef::struct_cell` store of the unslotted `<p.a>` cell —
        // mirroring the interpreter's `ClassAggRef::Unpacked` write
        // (`fit_member_cell` = `resize_for_assign(w)`), not `fit_class_prop`
        // (no is_signed overwrite / real conversion).
        if self.method_mode
            && let ExprKind::MemberAccess(bx_member_access4) = &lhs.kind
            && let ExprKind::Ident(h) = &bx_member_access4.expr.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {let (_base, member) = (&bx_member_access4.expr, &bx_member_access4.member);
            let p = h.path[0].name.name.as_str();
            let key = format!("{}.{}", p, member.name);
            if let Some(this_reg) = self.method_this_reg
                && !self.local_var_regs.contains_key(p)
                && let Some((w, signed)) = self.method_admission.as_ref().and_then(|facts| {
                    facts
                        .instance_struct_cell_widths
                        .get(self.method_class.as_deref().unwrap_or(""))
                        .and_then(|m| m.get(&key))
                        .copied()
                })
            {
                self.emit(Insn::StoreClassMember(ClassMemberData::boxed(
                    this_reg,
                    val_reg,
                    ClassMemberRef::struct_cell(key, w, signed),
                )));
                return true;
            }
        }
        // class-perf method-mode: `this.<member> = e` / `<classlocal>.<member> = e`
        // is an OBJECT-field store off the heap.
        if self.method_mode
            && let ExprKind::MemberAccess(bx_member_access5) = &lhs.kind
            && self.method_handle_chain_ok(&bx_member_access5.expr)
        {let (base, member) = (&bx_member_access5.expr, &bx_member_access5.member);
            if !self.method_instance_field_ok(base, &member.name) {
                self.bail("method_receiver_field");
                return false;
            }
            // Step 6: the base may be a chain (`a.b.c = v`) or a bare member
            // (`m.f = v` stores through this.m, loaded here) — lower it to
            // its handle register first.
            let handle_reg = match self.method_member_handle_reg(base) {
                Some(r) => r,
                None => match self.compile_expr(base, 0) {
                    Some(r) => r,
                    None => return false,
                },
            };
            // Same guard as the rvalue path: the dotted STORE also uses the
            // runtime bare key, so extends-chain instance properties are
            // faithful (`member_safe_names`); statics, enclosing-class
            // members, and non-integral types keep the AST store semantics.
            if self.class_shadow_names.contains(member.name.as_str())
                && !self.member_safe_names.contains(member.name.as_str())
            {
                self.bail("method_member_noload");
                return false;
            }
            let recv_cls = self.method_handle_chain_class(base);
            let hint = self.member_slot_hint(recv_cls.as_deref(), &member.name);
            self.emit(Insn::StoreClassMember(ClassMemberData::boxed(
                handle_reg,
                val_reg,
                ClassMemberRef::new(member.name.as_str(), hint),
            )));
            return true;
        }
        if let Some(done) = self.compile_dyn_elem_store(lhs, val_reg, width) {
            return done;
        }
        if let Some(done) = self.compile_local_packed_chain_store(lhs, val_reg) {
            return done;
        }
        // Packed element WRITE on a register-backed local (`y[i] = v` on a
        // `u8_vec16_t y` inside an inlined function), below: the element's
        // bits are spliced in (`emit_dynamic_splice`), so every other bit
        // keeps its value, z included (§11.5.1, §6.3.1), and the value is
        // cut to the element and widened unsigned, so a signed one fills no
        // bits above it (§11.6.1). An index out of range writes nothing.
        // Assumes [N-1:0] outer bounds (the packed-of-packed typedef shape);
        // other locals have no elem entry and keep the bail-to-AST behavior.
        // Element WRITE of a register-bound LOCAL ARRAY (`row[n] = v`,
        // either parse shape).
        if !self.local_var_array.is_empty() {
            let (aname, idx): (Option<&str>, Option<&Expression>) = match &lhs.kind {
                ExprKind::Index { expr, index } => match &expr.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                        (Some(h.path[0].name.name.as_str()), Some(index))
                    }
                    _ => (None, None),
                },
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.len() == 1 => (
                    Some(h.path[0].name.name.as_str()),
                    Some(&h.path[0].selects[0]),
                ),
                _ => (None, None),
            };
            if let (Some(n), Some(ix)) = (aname, idx) {
                if self.local_var_array.contains_key(n) {
                    let n = n.to_string();
                    let ix = ix.clone();
                    return match self.compile_local_array_write(&n, &ix, val_reg) {
                        Some(ok) => ok,
                        None => {
                            self.bail("local_array_write");
                            false
                        }
                    };
                }
            }
        }
        // §7.4.1/§11.5.1: ascending or element-of-collection select bases
        // need label mapping the stores below do not emit — AST only, unless
        // the base is a plain ascending vector whose labels map here, or the
        // store writes a whole element of an unpacked array.
        let sel_base = match &lhs.kind {
            ExprKind::Index { expr, .. } => Some(expr.as_ref()),
            ExprKind::RangeSelect(rs) => Some(rs.expr.as_ref()),
            _ => None,
        };
        if sel_base.is_some_and(|base| self.sel_base_needs_ast(base))
            && !self.is_unpacked_element_target(lhs)
        {
            if let Some(done) = self.compile_vector_select_store(lhs, val_reg, false) {
                return done;
            }
            self.bail("blocking_sel_base_maps");
            return false;
        }
        if let ExprKind::Index { expr, index } = &lhs.kind {
            if let ExprKind::Ident(h) = &expr.kind {
                let raw = Self::hier_raw_name(h);
                if let Some(&ew) = self.local_var_elem.get(&raw).filter(|&&ew| ew <= 64) {
                    if let Some((yreg, yw)) = self.local_var_reg_of(h) {
                        if yw > 0 {
                            let Some(idx_reg) = self.compile_expr(index, 0) else {
                                self.bail("local_elem_idx");
                                return false;
                            };
                            let (valid, _) =
                                self.local_lane_in_bounds(index, idx_reg, 0, u64::from(yw / ew));
                            let skip = self.insns.len();
                            self.emit(Insn::BranchIfFalse(valid, 0));
                            let ew_reg = self.alloc_reg();
                            self.emit(Insn::LoadConst(
                                ew_reg,
                                Box::new(Value::from_u64(ew as u64, 32)),
                            ));
                            let lo_reg = self.alloc_reg();
                            self.emit(Insn::Mul(lo_reg, idx_reg, ew_reg));
                            self.emit(Insn::Resize(lo_reg, 32));
                            // The value cut to the element, unsigned: a
                            // signed one is not sign-extended over the
                            // elements above.
                            let vex = self.alloc_reg();
                            self.emit(Insn::MoveResize(vex, val_reg, ew));
                            self.emit(Insn::ClearSigned(vex));
                            self.emit_dynamic_splice(yreg, yw, (lo_reg, None), 0, ew, vex);
                            self.emit(Insn::Resize(yreg, yw));
                            self.emit_local_fit(yreg);
                            self.insns[skip] = Insn::BranchIfFalse(valid, self.insns.len() as u32);
                            return true;
                        }
                    }
                }
            }
        }
        // Register-bank local array element (constant or dynamic index).
        if let ExprKind::Index { expr, index } = &lhs.kind {
            if let ExprKind::Ident(h) = &expr.kind {
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() {
                    if let Some(&bank) = self.local_array_regs.get(&h.path[0].name.name) {
                        if let Some(iv) = self.fold_select_i64(index) {
                            let slot = iv - bank.lo;
                            if slot < 0 || slot as usize >= bank.len {
                                self.bail("local_array_oob");
                                return false;
                            }
                            let dst = bank.base + slot as RegId;
                            self.emit(Insn::Move(dst, val_reg));
                            self.emit(Insn::Resize(dst, bank.width));
                            // §6.11.1: as `compile_local_bank_write` fits
                            // a store at a run-time index (a 2-state
                            // element drops x and z).
                            if let Some(kind @ LocalKind::Int { .. }) = bank.element {
                                let v = self.alloc_reg();
                                self.emit(Insn::Move(v, dst));
                                self.local_kinds.insert(v, kind);
                                self.emit_local_fit(v);
                                self.emit(Insn::Move(dst, v));
                            } else if bank.element.is_none() {
                                // §6.11.1, §7.4: an enum, packed-struct or
                                // packed-array element; a 2-state one drops
                                // x and z.
                                if bank.two_state {
                                    self.emit(Insn::DropXz(dst));
                                }
                                self.emit_elem_sign(dst, bank.signed);
                            }
                            return true;
                        }
                        return self.compile_local_bank_write(bank, index, val_reg);
                    }
                }
            }
        }
        // Bit / part-select store into a register-backed integral local.
        if let Some(done) = self.compile_local_select_store(lhs, val_reg) {
            return done;
        }
        // Assignment to a register-backed block local (the loop variable of an
        // enclosing `for (int i = ...)`).
        if let ExprKind::Ident(hier) = &lhs.kind {
            if let Some((dst, w)) = self.local_var_reg_of(hier) {
                let name = &hier.path[0].name.name;
                // Inside an inlined body every register-backed name is the
                // body's own (the caller's locals are set aside on entry).
                if self.inlining_stack.is_empty() && self.process_local_names.contains(name) {
                    self.bail("blocking_process_local");
                    return false;
                }
                self.emit(Insn::Move(dst, val_reg));
                if self.local_var_is_real.contains(name.as_str()) {
                    // §13.3.1: a real local/formal/result converts its RHS
                    // numerically; a Resize would bit-truncate instead.
                    self.emit_to_real(dst);
                } else if w > 0 {
                    self.emit(Insn::Resize(dst, w));
                    self.emit_local_fit(dst);
                }
                return true;
            }
        }
        // Member write into a register-backed packed-struct local, formal, or return variable
        // (`s.field = v`, `s.inner.field = v`, whether parsed as `MemberAccess` or dotted `Ident`).
        if let Some((slot, m)) = self.formal_struct_member(lhs) {
            let (off, mw, two_state) = (m.off, m.width, m.two_state);
            let fields_w = self
                .local_kinds
                .get(&slot)
                .and_then(|k| match k {
                    LocalKind::Int { width, .. } => Some(*width),
                    _ => None,
                })
                .or_else(|| {
                    self.local_var_regs
                        .values()
                        .find_map(|&(r, w)| (r == slot && w > 0).then_some(w))
                })
                .unwrap_or(0);
            if mw > 0 && fields_w >= off + mw {
                let vex = self.alloc_reg();
                self.emit(Insn::Move(vex, val_reg));
                self.emit(Insn::Resize(vex, mw));
                if two_state {
                    self.emit(Insn::DropXz(vex));
                }
                self.emit(Insn::ClearSigned(vex));
                // The other members keep their bits, z included.
                let merged = self.emit_const_splice(slot, fields_w, off, mw, vex);
                self.emit(Insn::Move(slot, merged));
                self.emit(Insn::Resize(slot, fields_w));
                self.emit_local_fit(slot);
                return true;
            }
        }
        if let ExprKind::MemberAccess(bx_member_access6) = &lhs.kind {let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member);
            // §13.4.1 `fname.member = …`: a write to a member of the
            // function's own RETURN VARIABLE, which an inlined body holds
            // in a register rather than a signal — so neither the signal
            // splice above nor the array path applies. Splice the member's
            // static bit range into that register, `{r[hi], v, r[lo]}`
            // (`emit_const_splice`), so the other members keep their bits.
            // The layout is registered per function at compile start
            // ("fn ret:<name>"), since the return variable is not a signal
            // and nothing else records one for it.
            if let ExprKind::Ident(bh) = &expr.kind
                && let Some((slot, rw)) = self.local_var_reg_of(bh)
                && let Some(layout) = self
                    .packed_struct_layouts
                    .and_then(|m| m.get(format!("fn ret:{}", Self::hier_raw_name(bh)).as_str()))
                && let Some(f) = layout.get(&member.name)
                && f.width > 0
                && rw > 0
            {
                let fields_w = rw;
                if f.offset >= fields_w {
                    return true;
                }
                let (off, mw) = (f.offset, f.width.min(fields_w - f.offset));
                let vex = self.alloc_reg();
                self.emit(Insn::Move(vex, val_reg));
                self.emit(Insn::Resize(vex, mw));
                self.emit(Insn::ClearSigned(vex));
                let merged = self.emit_const_splice(slot, fields_w, off, mw, vex);
                self.emit(Insn::Move(slot, merged));
                self.emit(Insn::Resize(slot, fields_w));
                return true;
            }
        }
        // §11.5.1: read the property after evaluating the RHS, then splice
        // the selected bits and use the ordinary whole-property store.
        if self.method_mode
            && self.inlining_stack.is_empty()
            && let ExprKind::RangeSelect(rs) = &lhs.kind
            && rs.kind == RangeKind::Constant
            && let ExprKind::Ident(h) = &rs.expr.kind
            && let Some(w) = self.bare_member_width(h)
            && let Some(dims) = self.class_foreach_bounds.get(&h.path[0].name.name)
            && dims.as_slice() == [(i64::from(w) - 1, 0)]
            && let Some(l) = self
                .eval_const_bound(&rs.left)
                .and_then(|i| u32::try_from(i).ok())
            && let Some(r) = self
                .eval_const_bound(&rs.right)
                .and_then(|i| u32::try_from(i).ok())
            && r <= l
            && l < w
            && let Some(old) = self.compile_expr(&rs.expr, 0)
        {
            let field = self.alloc_reg();
            self.emit(Insn::Move(field, val_reg));
            self.emit(Insn::Resize(field, l - r + 1));
            self.emit(Insn::ClearSigned(field));
            let result = self.emit_const_splice(old, w, r, l - r + 1, field);
            return self.compile_blocking_target_unchecked(&rs.expr, result, w);
        }
        if self.frame_bound_target(lhs)
            && !matches!(&lhs.kind, ExprKind::Ident(h) if h.path[0].selects.is_empty())
        {
            self.bail("blocking_frame_target");
            return false;
        }
        match &lhs.kind {
            // Handle `base.field` for unpacked struct member signals.
            // e.g. `a.field1 = Tsum(...).field1;` where `a.field1` is a separate signal.
            ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                if let Some((id, name)) = self.member_signal(lhs) {
                    if self.in_subroutine()
                        && self.string_signals.is_some_and(|s| s.contains(&name))
                    {
                        self.emit(Insn::BlockingAssignString(as_sig_id(id), val_reg));
                        return true;
                    }
                    let w = if width == 0 {
                        self.signal_widths.get(id).copied().unwrap_or(0)
                    } else {
                        width
                    };
                    self.emit(Insn::BlockingAssign(as_sig_id(id), val_reg, w));
                    return true;
                }
                // `arr[i].m = v` — same operands as the NBA arm.
                if let Some((array, idx_reg, hi_reg, lo_reg, resized)) =
                    self.packed_array_member_store(expr, &member.name, val_reg)
                {
                    self.emit(Insn::BlockingAssignArrayRange(
                        BlockingAssignArrayRangeData::boxed(
                            array, idx_reg, hi_reg, lo_reg, resized,
                        ),
                    ));
                    return true;
                }
                // `s.e[1].dw[0].value = v`: one static range of `s`.
                if let Some((base_id, key, member, off, mw)) =
                    self.packed_const_member_path_target(lhs)
                    && let Some(two_state) =
                        self.packed_member_store_two_state(base_id, &key, &member)
                {
                    let resized = self.alloc_reg();
                    self.emit(Insn::Move(resized, val_reg));
                    self.emit(Insn::Resize(resized, mw));
                    if two_state && !self.stored_value_two_state(resized) {
                        self.emit(Insn::DropXz(resized));
                    }
                    self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                        as_sig_id(base_id),
                        off + mw - 1,
                        off,
                        resized,
                    )));
                    return true;
                }
                // `next[i].cause = v` on a packed array of packed structs.
                if self.try_packed_elem_member_store(lhs, val_reg, false) {
                    return true;
                }
                self.bail("blocking_target_member_access");
                false
            }
            ExprKind::Ident(hier) => {
                // Step 9e: in method mode, a BARE member store (`cnt = v`)
                // resolves to class scope first — exactly like the bare
                // READ path (§8.23: the instance member shadows a
                // same-named module signal). `bare_member_names` is
                // instance-only and bare-key-stable by construction;
                // STRING member stores stay AST (Step 9a's width-hazard
                // note — the string set is disjoint from the bare set).
                if self.method_mode
                    && hier.root.is_none()
                    && hier.path.len() == 1
                    && hier.path[0].selects.is_empty()
                {
                    let bare = hier.path[0].name.name.as_str();
                    if !self.local_var_regs.contains_key(bare)
                        && self.bare_member_names.contains(bare)
                    {
                        let Some(this) = self.method_this_reg else {
                            self.bail("blocking_target");
                            return false;
                        };
                        let hint = self.member_slot_hint(self.method_class.as_deref(), bare);
                        self.emit(Insn::StoreClassMember(ClassMemberData::boxed(
                            this,
                            val_reg,
                            ClassMemberRef::new(bare, hint),
                        )));
                        return true;
                    }
                    // Step 9g: a bare STATIC-property store —
                    // class_static_set semantics (Value unresized). Class
                    // localparams (class_const_names) stay AST — a store
                    // to a constant is illegal SV.
                    if !self.local_var_regs.contains_key(bare)
                        && self.static_member_names.contains(bare)
                    {
                        self.emit(Insn::StoreClassStatic(
                            Box::new(NamePair(
                                self.method_class
                                    .clone()
                                    .unwrap_or_default()
                                    .into_boxed_str(),
                                bare.to_string().into_boxed_str(),
                            )),
                            val_reg,
                        ));
                        return true;
                    }
                    // Any other class-scope name (a collection member,
                    // static or not) must not fall through to a same-named
                    // module signal, as on the bare read path — unless it is
                    // a plain loadable instance property, which lowers to a
                    // runtime-resolved StoreClassMember (mirror of the read
                    // admission above).
                    if !self.local_var_regs.contains_key(bare)
                        && self.class_shadow_names.contains(bare)
                    {
                        if self.member_safe_names.contains(bare) || self.bare_real_property(bare) {
                            self.emit(Insn::StoreClassMember(ClassMemberData::boxed(
                                self.method_this_reg.expect("this in method_mode"),
                                val_reg,
                                ClassMemberRef::lexical(
                                    bare,
                                    self.member_slot_hint(
                                        self.method_class.as_deref(),
                                        bare,
                                    ),
                                    self.method_class
                                        .clone()
                                        .expect("method_class in method_mode"),
                                ),
                            )));
                            return true;
                        }
                        self.bail("method_class_shadow");
                        return false;
                    }
                }
                if let Some(id) = self.lookup_signal_id(hier) {
                    if self.signal_is_string_name(hier) {
                        self.emit(Insn::BlockingAssignString(as_sig_id(id), val_reg));
                    } else {
                        // Step 9e: a class-HANDLE store (width 0 — the plan
                        // widths of class formals/locals) must keep the
                        // runtime's tagged handle bits intact. Width 0 would
                        // fail the executor's raw-bit fast path and `resize`
                        // the handle into an untagged integer (uvm_printer::
                        // set_default stored a number where the AST read a
                        // handle — 7515_printer). Store at the SIGNAL's
                        // declared width: the fast path copies raw bits,
                        // preserving handle identity exactly like the AST.
                        let w = if width == 0 {
                            self.signal_widths.get(id).copied().unwrap_or(0)
                        } else {
                            width
                        };
                        self.emit(Insn::BlockingAssign(as_sig_id(id), val_reg, w));
                    }
                    true
                } else if let Some((base_id, off, mw)) = self.packed_struct_member_target(hier) {
                    // Packed-struct member write (`s.m0 = …`): splice the value
                    // into `[off + mw - 1 : off]` of the container signal.
                    let resized = self.alloc_reg();
                    self.emit(Insn::Move(resized, val_reg));
                    self.emit(Insn::Resize(resized, mw));
                    self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                        as_sig_id(base_id),
                        off + mw - 1,
                        off,
                        resized,
                    )));
                    true
                } else {
                    self.bail("blocking_target");
                    false
                }
            }
            ExprKind::Index { expr, index } => {
                if let Some(id) = self.const_multi_dim_array_elem_signal_id(lhs) {
                    self.emit(Insn::BlockingAssign(as_sig_id(id), val_reg, width));
                    return true;
                }
                if let ExprKind::Ident(hier) = &expr.kind {
                    if self.is_assoc_target(hier) {
                        self.bail("blocking_target_assoc");
                        return false;
                    }
                    if self.collection_store_denied(hier) {
                        self.bail("blocking_target_collection");
                        return false;
                    }
                    if let Some(name) = self.lookup_array_name(hier) {
                        if let Some(idx_reg) = self.compile_expr(index, 0) {
                            let Some((array, idx_reg)) =
                                self.array_operand_index(name, Some(index), idx_reg)
                            else {
                                return false;
                            };
                            self.emit(Insn::BlockingAssignArray(BlockingAssignArrayData::boxed(
                                array, idx_reg, val_reg, width,
                            )));
                            return true;
                        }
                    }
                    if let Some(id) = self.lookup_signal_id(hier) {
                        // §6.16: a character-indexed write into a STRING
                        // signal (`s[2] = "r"`) is a string splice, not a bit
                        // write, but `BlockingAssignBitDyn` below would
                        // bit-bash the byte-vector container. Defer the whole
                        // target to the AST interpreter, which routes it
                        // through the string-char arm of `assign_value_index`.
                        if self.signal_is_string_name(hier) {
                            self.bail("blocking_target_string_char");
                            return false;
                        }
                        // Packed multi-D LHS: `mem_n[i] = data_i` for
                        // `logic [N-1:0][W-1:0] mem_n` must write a W-bit
                        // slice at `i*W +: W`, not a single bit. Emit a
                        // RangeDyn write of `(i*W+W-1):(i*W)` instead.
                        let elem_w = self.packed_elem_width_of(hier);
                        if let Some(elem_w) = elem_w {
                            if let Some(idx_reg) = self.compile_expr(index, 0) {
                                // lo = slot * elem_w, where `slot` normalizes
                                // the index against the DECLARED outer range.
                                let dim = self.packed_outer_dim(hier);
                                let lo_reg =
                                    self.emit_packed_elem_offset(dim, index, idx_reg, elem_w);
                                // hi = lo + elem_w - 1
                                let em1_reg = self.alloc_reg();
                                self.emit(Insn::LoadConst(
                                    em1_reg,
                                    Box::new(Value::from_u64((elem_w - 1) as u64, 32)),
                                ));
                                let hi_reg = self.alloc_reg();
                                self.emit(Insn::Add(hi_reg, lo_reg, em1_reg));
                                self.emit(Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(
                                    as_sig_id(id),
                                    hi_reg,
                                    lo_reg,
                                    val_reg,
                                )));
                                return true;
                            }
                        }
                        if let Some(idx_reg) = self.compile_expr(index, 0) {
                            // §7.4.1: rebase a declared bit index to a
                            // physical offset on a non-zero-based vector
                            // (`logic [3:1] w; w[3] = …` writes offset 2).
                            let idx_reg = self.rebased_bit_index(hier, id, index, idx_reg);
                            self.emit(Insn::BlockingAssignBitDyn(as_sig_id(id), idx_reg, val_reg));
                            return true;
                        }
                    }
                }
                if let Some(id) = self.flattened_outer_const_signal_id(expr) {
                    if let Some(idx_reg) = self.compile_expr(index, 0) {
                        self.emit(Insn::BlockingAssignBitDyn(as_sig_id(id), idx_reg, val_reg));
                        return true;
                    }
                }
                if let Some(done) = self.compile_unpacked_elem_bit_store(expr, index, val_reg) {
                    return done;
                }
                if self.try_packed_path_blocking(lhs, val_reg) {
                    return true;
                }
                // §7.4.2, §7.4.6: `a[i][j] = v` on a 2-D unpacked array, as
                // the nonblocking arm stores it: the row-major flat index of
                // `compile_2d_array_read`, out of range in either dimension
                // storing nothing. A task updating a module matrix in a
                // loop (`m[i][j] = m0[i][j]`) kept the whole call on the
                // interpreter without it. A string element keeps the
                // interpreter's store (`array_2d_elem_is_string`).
                if let ExprKind::Index {
                    expr: base,
                    index: i_expr,
                } = &expr.kind
                    && let ExprKind::Ident(hier) = &base.kind
                    && !self.is_assoc_target(hier)
                    && !self.collection_store_denied(hier)
                    && !self.array_2d_elem_is_string(hier)
                    && let Some((array, flat)) = self.compile_2d_flat_index(hier, i_expr, index)
                {
                    self.emit(Insn::BlockingAssignArray(BlockingAssignArrayData::boxed(
                        array, flat, val_reg, width,
                    )));
                    return true;
                }
                self.bail("blocking_target");
                false
            }
            ExprKind::RangeSelect(bx_range_select4) => {let (expr, left, right, kind) = (&bx_range_select4.expr, &bx_range_select4.left, &bx_range_select4.right, &bx_range_select4.kind);
                if let ExprKind::Ident(hier) = &expr.kind {
                    // §7.4.1: a range select on a multi-D PACKED vector
                    // (`logic [1:16][7:0] s; s[1:8] = …`) selects ELEMENTS,
                    // not bits — bail to the interpreter's element-aware path.
                    if self.packed_elem_width_of(hier).is_some() {
                        self.bail("blocking_range_packed_multid");
                        return false;
                    }
                    if let Some(id) = self.lookup_signal_id(hier) {
                        // §7.4.1: declared indices on a non-zero-based vector
                        // (`logic [3:1] w; assign w[2:1] = …`) must be rebased
                        // to physical offsets — the read path already does
                        // this; the write path never did, so the write landed
                        // one position high and the low bit stayed x.
                        let base_lo = self.declared_low_bound(hier);
                        match kind {
                            RangeKind::Constant => {
                                if let (Some(hi), Some(lo)) =
                                    (self.eval_const_bound(left), self.eval_const_bound(right))
                                {
                                    // §11.5.1: see the NBA arm — labels below
                                    // the low bound are dropped, the value is
                                    // shifted to its in-range bits.
                                    let (phys_hi, phys_lo) =
                                        (hi as i64 - base_lo, lo as i64 - base_lo);
                                    let (phys_hi, phys_lo) =
                                        (phys_hi.max(phys_lo), phys_hi.min(phys_lo));
                                    if phys_hi < 0
                                        || (phys_lo < 0
                                            && crate::compiler::simulator::oob_select_whole())
                                    {
                                        return true;
                                    }
                                    let val_reg = if phys_lo < 0 {
                                        let shifted = self.alloc_reg();
                                        let amt = self.alloc_reg();
                                        self.emit(Insn::LoadConst(
                                            amt,
                                            Box::new(Value::from_u64((-phys_lo) as u64, 32)),
                                        ));
                                        self.emit(Insn::Shr(shifted, val_reg, amt));
                                        shifted
                                    } else {
                                        val_reg
                                    };
                                    let (hi, lo) = (phys_hi as u32, phys_lo.max(0) as u32);
                                    let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
                                    if let Some(range_w) =
                                        high.checked_sub(low).and_then(|w| w.checked_add(1))
                                    {
                                        let resized = self.alloc_reg();
                                        self.emit(Insn::Move(resized, val_reg));
                                        self.emit(Insn::Resize(resized, range_w));
                                        self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                                            as_sig_id(id),
                                            hi,
                                            lo,
                                            resized,
                                        )));
                                        return true;
                                    }
                                }
                                if let (Some(hi_reg), Some(lo_reg)) =
                                    (self.compile_expr(left, 0), self.compile_expr(right, 0))
                                {
                                    self.emit(Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(
                                        as_sig_id(id),
                                        hi_reg,
                                        lo_reg,
                                        val_reg,
                                    )));
                                    return true;
                                }
                            }
                            RangeKind::IndexedUp | RangeKind::IndexedDown => {
                                let width = match self.eval_const_self(right) {
                                    Some(w) if w > 0 => w,
                                    _ => {
                                        self.bail("blocking_range_width_nonconst");
                                        return false;
                                    }
                                };
                                let resized = self.alloc_reg();
                                self.emit(Insn::Move(resized, val_reg));
                                self.emit(Insn::Resize(resized, width));
                                // Static bounds for a constant base index (see
                                // the read arm): a ranged store instead of a
                                // register-computed one.
                                if self.packed_elem_width_of(hier).filter(|&w| w > 1).is_none() {
                                    if let Some(c) = self.fold_select_i64(left) {
                                        let (mut l, mut r) = if *kind == RangeKind::IndexedUp {
                                            (c + width as i64 - 1, c)
                                        } else {
                                            (c, c - width as i64 + 1)
                                        };
                                        if let Some((dl, dr)) = self.packed_outer_dim(hier) {
                                            let lo_b = dl.min(dr);
                                            if lo_b != 0 {
                                                l -= lo_b;
                                                r -= lo_b;
                                            }
                                        }
                                        if r >= 0 {
                                            self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                                                as_sig_id(id),
                                                l as u32,
                                                r as u32,
                                                resized,
                                            )));
                                            return true;
                                        }
                                    }
                                }
                                let Some(idx) = self.compile_expr(left, 0) else {
                                    self.bail("blocking_range_base");
                                    return false;
                                };
                                // §7.4.1: rebase for non-zero-based vectors.
                                let idx = self.rebased_part_base(hier, left, idx);
                                let (hi_reg, lo_reg) = if width == 1 {
                                    (idx, idx)
                                } else {
                                    let delta = self.alloc_reg();
                                    self.emit(Insn::LoadConst(
                                        delta,
                                        Box::new(Value::from_u64((width - 1) as u64, 32)),
                                    ));
                                    let other = self.alloc_reg();
                                    if *kind == RangeKind::IndexedUp {
                                        self.emit(Insn::Add(other, idx, delta));
                                        // §11.5.1: `i +: w` past the bottom
                                        // gives a negative hi (e.g. base=-23
                                        // on `[81:-15]` → idx=-8, hi=-1); mark
                                        // it signed so the store sees the
                                        // negative bound, not a wrapped u32.
                                        self.emit(Insn::SetSigned(other));
                                        (other, idx)
                                    } else {
                                        self.emit(Insn::Sub(other, idx, delta));
                                        // §11.5.1 / issue #2028 #3: see the
                                        // NBA path above — the low bound can
                                        // be negative, so mark it signed.
                                        self.emit(Insn::SetSigned(other));
                                        (idx, other)
                                    }
                                };
                                self.emit(Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(
                                    as_sig_id(id),
                                    hi_reg,
                                    lo_reg,
                                    resized,
                                )));
                                return true;
                            }
                        }
                    }
                }
                // §7.4.3: after an index into a multi-D packed value the
                // labels count ELEMENTS of the next dimension; the arms below
                // place bit ranges (`assign a[0][5:0] = b` on
                // `logic [3:0][5:0][7:0] a` wrote bits 5..0 of `a[0]`). The
                // packed path scales them, else the interpreter's store does.
                if !matches!(expr.kind, ExprKind::Ident(_))
                    && !self.frame_bound_target(expr)
                    && self.part_select_elem(expr).is_some()
                {
                    if self.try_packed_path_blocking(lhs, val_reg) {
                        return true;
                    }
                    self.bail("blocking_range_elem_slice");
                    return false;
                }
                if let Some(id) = self.flattened_outer_const_signal_id(expr) {
                    match kind {
                        RangeKind::Constant => {
                            if let (Some(hi), Some(lo)) =
                                (self.eval_const_bound(left), self.eval_const_bound(right))
                            {
                                // Flattened element targets: a negative label is left to the interpreter.
                                if hi < 0 || lo < 0 {
                                    self.bail("range_target_negative_bound");
                                    return false;
                                }
                                let (hi, lo) = (hi as u32, lo as u32);
                                let (low, high) = if hi >= lo { (lo, hi) } else { (hi, lo) };
                                if let Some(range_w) =
                                    high.checked_sub(low).and_then(|w| w.checked_add(1))
                                {
                                    let resized = self.alloc_reg();
                                    self.emit(Insn::Move(resized, val_reg));
                                    self.emit(Insn::Resize(resized, range_w));
                                    self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(
                                        as_sig_id(id),
                                        hi,
                                        lo,
                                        resized,
                                    )));
                                    return true;
                                }
                            }
                            if let (Some(hi_reg), Some(lo_reg)) =
                                (self.compile_expr(left, 0), self.compile_expr(right, 0))
                            {
                                self.emit(Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(
                                    as_sig_id(id),
                                    hi_reg,
                                    lo_reg,
                                    val_reg,
                                )));
                                return true;
                            }
                        }
                        RangeKind::IndexedUp | RangeKind::IndexedDown => {
                            let width = match self.eval_const_self(right) {
                                Some(w) if w > 0 => w,
                                _ => {
                                    self.bail("blocking_range_width_nonconst");
                                    return false;
                                }
                            };
                            let resized = self.alloc_reg();
                            self.emit(Insn::Move(resized, val_reg));
                            self.emit(Insn::Resize(resized, width));
                            let Some(idx) = self.compile_expr(left, 0) else {
                                self.bail("blocking_range_base");
                                return false;
                            };
                            let (hi_reg, lo_reg) = if width == 1 {
                                (idx, idx)
                            } else {
                                let delta = self.alloc_reg();
                                self.emit(Insn::LoadConst(
                                    delta,
                                    Box::new(Value::from_u64((width - 1) as u64, 32)),
                                ));
                                let other = self.alloc_reg();
                                if *kind == RangeKind::IndexedUp {
                                    self.emit(Insn::Add(other, idx, delta));
                                    (other, idx)
                                } else {
                                    self.emit(Insn::Sub(other, idx, delta));
                                    (idx, other)
                                }
                            };
                            self.emit(Insn::BlockingAssignRangeDyn(BlockingAssignRangeDynData::boxed(
                                as_sig_id(id),
                                hi_reg,
                                lo_reg,
                                resized,
                            )));
                            return true;
                        }
                    }
                }
                if *kind == RangeKind::Constant {
                    if let Some((id, hi, lo)) = self.flattened_const_range_target(expr, left, right)
                    {
                        let range_w = hi - lo + 1;
                        let resized = self.alloc_reg();
                        self.emit(Insn::Move(resized, val_reg));
                        self.emit(Insn::Resize(resized, range_w));
                        self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(as_sig_id(id), hi, lo, resized)));
                        return true;
                    }
                }
                // `m[i][j][hi:lo] = v`: a part of one constant element of a
                // 2-D/N-D unpacked array, which is a signal of its own.
                if let Some(Err(id)) = self.plain_unpacked_elem(expr) {
                    let bounds = match kind {
                        RangeKind::Constant => self
                            .eval_const_bound(left)
                            .zip(self.eval_const_bound(right))
                            .filter(|(l, r)| l >= r),
                        RangeKind::IndexedUp | RangeKind::IndexedDown => {
                            let w = self.eval_const_self(right).filter(|&w| w > 0);
                            self.eval_const_bound(left).zip(w).map(|(b, w)| {
                                if *kind == RangeKind::IndexedUp {
                                    (b + w as i64 - 1, b)
                                } else {
                                    (b, b - w as i64 + 1)
                                }
                            })
                        }
                    };
                    if let Some((hi, lo)) =
                        bounds.filter(|&(hi, lo)| lo >= 0 && hi < self.signal_widths[id] as i64)
                    {
                        let (hi, lo) = (hi as u32, lo as u32);
                        let resized = self.alloc_reg();
                        self.emit(Insn::Move(resized, val_reg));
                        self.emit(Insn::Resize(resized, hi - lo + 1));
                        self.emit(Insn::BlockingAssignRange(BlockingAssignRangeData::boxed(as_sig_id(id), hi, lo, resized)));
                        return true;
                    }
                }
                // Handle mem[i][hi:lo] = val
                if let ExprKind::Index {
                    expr: arr_expr,
                    index,
                } = &expr.kind
                {
                    if let ExprKind::Ident(hier) = &arr_expr.kind {
                        if let Some(name) = self.lookup_array_name(hier) {
                            if let Some(idx_reg) = self.compile_expr(index, 0) {
                                // §11.5.1: in `[base +: w]` / `[base -: w]` the
                                // RIGHT operand is a WIDTH, not an index. This
                                // arm emitted it as `lo` regardless of `kind`,
                                // so `arr[n][64 +: 32]` became the 33-bit window
                                // `[64:32]`: the payload landed 32 bits low and
                                // the top bit was clipped. The flat-signal arm
                                // above and the NBA array arm both convert —
                                // only this one did not, which wedged the C910
                                // PLIC's prefix-OR chain (plic_hreg_busif.v
                                // builds `mie_lst_read_tmp[n][32*(m+1)+:32]`
                                // from the previous slice, so every stage read
                                // back x/z and the settle never converged).
                                let regs = if *kind == RangeKind::Constant {
                                    match (self.compile_expr(left, 0), self.compile_expr(right, 0))
                                    {
                                        (Some(h), Some(l)) => Some((h, l)),
                                        _ => None,
                                    }
                                } else {
                                    match self.eval_const_self(right) {
                                        Some(width) if width > 0 => {
                                            match self.compile_expr(left, 0) {
                                                Some(base) if width == 1 => Some((base, base)),
                                                Some(base) => {
                                                    let delta = self.alloc_reg();
                                                    self.emit(Insn::LoadConst(
                                                        delta,
                                                        Box::new(Value::from_u64(
                                                            (width - 1) as u64,
                                                            32,
                                                        )),
                                                    ));
                                                    let other = self.alloc_reg();
                                                    if *kind == RangeKind::IndexedUp {
                                                        // lo = base, hi = base + w - 1
                                                        self.emit(Insn::Add(other, base, delta));
                                                        Some((other, base))
                                                    } else {
                                                        // hi = base, lo = base - w + 1
                                                        self.emit(Insn::Sub(other, base, delta));
                                                        Some((base, other))
                                                    }
                                                }
                                                None => None,
                                            }
                                        }
                                        _ => None,
                                    }
                                };
                                if let Some((hi_reg, lo_reg)) = regs {
                                    let Some((array, idx_reg)) =
                                        self.array_operand_index(name, Some(index), idx_reg)
                                    else {
                                        return false;
                                    };
                                    self.emit(Insn::BlockingAssignArrayRange(
                                        BlockingAssignArrayRangeData::boxed(
                                            array, idx_reg, hi_reg, lo_reg, val_reg,
                                        ),
                                    ));
                                    return true;
                                }
                            }
                        }
                    }
                }
                if self.try_packed_path_blocking(lhs, val_reg) {
                    return true;
                }
                self.bail("blocking_target");
                false
            }
            ExprKind::Concatenation(parts) => {
                let mut part_widths = Vec::with_capacity(parts.len());
                for p in parts {
                    let w = self.infer_lhs_width(p);
                    // A heap-field store uses width 0 to defer sizing to its
                    // receiver. Splitting a concatenation requires concrete
                    // widths; leave this assignment to the interpreter.
                    if w == 0 {
                        self.bail("concat_lhs_dynamic_width");
                        return false;
                    }
                    part_widths.push(w);
                }
                let mut bit_offset: u32 = 0;
                for (i, p) in parts.iter().enumerate().rev() {
                    let pw = part_widths[i];
                    let lo_reg = self.alloc_reg();
                    self.emit(Insn::LoadConst(
                        lo_reg,
                        Box::new(Value::from_u64(bit_offset as u64, 32)),
                    ));
                    let hi_val = bit_offset + pw - 1;
                    let hi_reg = self.alloc_reg();
                    self.emit(Insn::LoadConst(
                        hi_reg,
                        Box::new(Value::from_u64(hi_val as u64, 32)),
                    ));
                    let part_reg = self.alloc_reg();
                    self.emit(Insn::RangeSelect(RangeSelectData::boxed(part_reg, val_reg, hi_reg, lo_reg, pw)));
                    self.emit(Insn::Resize(part_reg, pw));
                    if !self.compile_blocking_target(p, part_reg, pw) {
                        return false;
                    }
                    bit_offset += pw;
                }
                true
            }
            _ => {
                self.bail("blocking_target");
                false
            }
        }
    }

    /// Compile a continuous assign: evaluate RHS, write to pre-resolved LHS.
    /// Returns true if compiled successfully.
    ///
    /// `Some(delay)` compiles a pure explicit-`#N` whole-net assignment to a
    /// `BlockingAssignDelayed` store, whose runtime handler schedules the
    /// write through the delayed-update scheduler instead of committing
    /// immediately; `Some(0)` is an explicit zero delay (§4.9.1). The RHS is
    /// compiled exactly as for the immediate form: the real<->int
    /// normalization and the glitch/termination comparison all happen at
    /// schedule time against `signal_table`.
    pub fn compile_cont_assign(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        dst_id: usize,
        width: u32,
        delay: Option<u64>,
    ) -> bool {
        if self.expr_has_string_type_static(lhs) {
            // §6.16: string assignment preserves the actual length. The
            // delayed numeric store carries a width, so use the AST for it.
            if delay.is_some() {
                return false;
            }
            let Some(value) = self.compile_expr(rhs, 0) else {
                return false;
            };
            let value = if self.expr_is_string_static(rhs) || self.expr_has_string_type_static(rhs) {
                value
            } else {
                let text = self.alloc_reg();
                self.emit(Insn::StrOp(StrOpData::boxed(
                    text,
                    StrOpKind::ToStr,
                    Box::new(vec![value]),
                )));
                text
            };
            self.emit(Insn::BlockingAssignString(as_sig_id(dst_id), value));
            return !self.register_overflow;
        }
        let Some(val_reg) = self.compile_cont_assign_rhs(lhs, rhs, dst_id, width) else {
            return false;
        };
        if let Some(delay) = delay {
            self.emit(Insn::BlockingAssignDelayed(BlockingAssignDelayedData::boxed(
                as_sig_id(dst_id),
                val_reg,
                delay,
            )));
        } else {
            self.emit(Insn::BlockingAssign(as_sig_id(dst_id), val_reg, width));
        }
        true
    }

    /// Compile a whole-net continuous assign with one run-time delay
    /// (`assign #(d) net = rhs;`, §10.3.3) to a `BlockingAssignDelayedReg`
    /// store. The RHS compiles as in [`Self::compile_cont_assign`]; the
    /// delay expression (already scaled to global ticks by elaboration)
    /// compiles self-determined, as the interpreter evaluates it, and is
    /// re-evaluated each time the store executes. `precision_diff` is the
    /// assignment's module precision in ticks (`10^precision_diff`).
    pub fn compile_cont_assign_delay_reg(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        dst_id: usize,
        width: u32,
        delay: &Expression,
        precision_diff: i32,
    ) -> bool {
        if Self::is_one_step_delay(delay) || self.expr_has_string_type_static(lhs) {
            return false;
        }
        let Some(val_reg) = self.compile_cont_assign_rhs(lhs, rhs, dst_id, width) else {
            return false;
        };
        let Some(delay_reg) = self.compile_delay_reg(delay) else {
            return false;
        };
        self.emit(Insn::BlockingAssignDelayedReg(BlockingAssignDelayedRegData::boxed(
            as_sig_id(dst_id),
            val_reg,
            delay_reg,
            precision_diff,
        )));
        true
    }

    /// [`Self::compile_cont_assign_delay_reg`] for a constant bit- or
    /// part-select of a plain vector, bits `lo .. lo + width` of `dst_id`
    /// (`assign #(d) v[3] = rhs;`), to a `BlockingAssignDelayedSliceReg`
    /// store; with no delay expression, `#0` (§4.9.1). The RHS is sized to
    /// the select, as the interpreter sizes it. A real or
    /// assignment-pattern RHS stays on the interpreter.
    #[allow(clippy::too_many_arguments)]
    pub fn compile_cont_assign_delay_slice_reg(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        dst_id: usize,
        lo: u16,
        width: u16,
        delay: Option<&Expression>,
        precision_diff: i32,
    ) -> bool {
        if width == 0
            || delay.is_some_and(Self::is_one_step_delay)
            || self.value_may_be_real(rhs)
            || crate::compiler::packed_assignment_pattern_plan::has_pattern(rhs)
        {
            return false;
        }
        let Some(val_reg) = self.compile_cont_assign_rhs(lhs, rhs, dst_id, u32::from(width)) else {
            return false;
        };
        let Some(delay_reg) = (match delay {
            Some(delay) => self.compile_delay_reg(delay),
            None => {
                let r = self.alloc_reg();
                self.emit(Insn::LoadConst(r, Box::new(Value::from_u64(0, 32))));
                (!self.register_overflow).then_some(r)
            }
        }) else {
            return false;
        };
        self.emit(Insn::BlockingAssignDelayedSliceReg(BlockingAssignDelayedSliceRegData::boxed(
            as_sig_id(dst_id),
            val_reg,
            delay_reg,
            lo,
            width,
            precision_diff,
        )));
        true
    }

    /// §9.4.5, §10.4.2: compile `lhs <= #(d) rhs` (the pre-parse marker
    /// `lhs <= $__xz_intra_delay(d, rhs)`) to an `NbaAssignDelayedReg`
    /// when the target is a whole module variable named by one plain
    /// identifier and neither operand has an effect. The delay compiles
    /// self-determined and before the right-hand side, the order the
    /// interpreter's nonblocking-assignment arm evaluates them in; the
    /// right-hand side compiles as for an `NbaAssign` to the same target.
    /// Every other shape (`<= @(e)`, `<= ##n`, `1step`, selects, members,
    /// strings, unpacked aggregates, patterns, a real target given an
    /// integral value, a subroutine or method body) returns false and
    /// stays on the interpreter. Nothing is emitted on false.
    pub(super) fn compile_nba_intra_delay(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let on = *ON.get_or_init(|| {
            !matches!(std::env::var("XEZIM_NBA_DELAY_BYTECODE").as_deref(), Ok("0"))
        });
        if !on || self.method_mode || !self.inlining_stack.is_empty() {
            return false;
        }
        let ExprKind::SystemCall(call) = &rvalue.kind else {
            return false;
        };
        if call.name != crate::intra_delay::INTRA_DELAY_MARKER || call.args.len() != 2 {
            return false;
        }
        let (delay, rhs) = (&call.args[0], &call.args[1]);
        if Self::is_one_step_delay(delay)
            || Self::is_intra_timing_marker(rhs)
            || Self::expr_has_effect(delay)
            || Self::expr_has_effect(rhs)
            || matches!(
                rhs.kind,
                ExprKind::AssignmentPattern(..) | ExprKind::TypedPattern { .. }
            )
        {
            return false;
        }
        let ExprKind::Ident(h) = &lvalue.kind else {
            return false;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return false;
        }
        let Some(id) = self.lookup_signal_id(h) else {
            return false;
        };
        // A `PackedMem` element id (at or above `PACKED_BASE`, 2^48) has no
        // `SigId` form; the interpreter schedules those through its slow
        // path, so they stay there.
        if id > SigId::MAX as usize {
            return false;
        }
        if self.frame_bound_target(lvalue)
            || self.expr_has_string_type_static(lvalue)
            || self.names_unpacked_collection(lvalue)
            || self.names_unpacked_collection(rhs)
            || self.is_event_expr(lvalue)
            || (self.lvalue_is_real(lvalue) && !self.expr_is_real_static(rhs))
        {
            return false;
        }
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let rollback = |me: &mut Self| {
            me.truncate_insns(start);
            me.next_reg = start_reg;
            false
        };
        let Some(delay_reg) = self.compile_delay_reg(delay) else {
            return rollback(self);
        };
        let width = self.infer_lhs_width(lvalue);
        let rctx = self.assign_rhs_ctx(lvalue, width);
        let Some(val_reg) = self.compile_expr(rhs, rctx) else {
            return rollback(self);
        };
        if self.register_overflow {
            return rollback(self);
        }
        self.emit(Insn::NbaAssignDelayedReg(NbaAssignDelayedRegData::boxed(
            as_sig_id(id),
            val_reg,
            delay_reg,
            width,
            (delay.span.start, delay.span.end),
        )));
        true
    }

    /// §3.14.3: `1step` is one unrounded tick, which only the interpreter's
    /// delay path knows.
    fn is_one_step_delay(delay: &Expression) -> bool {
        matches!(&delay.kind, ExprKind::SystemCall(call)
            if call.name == crate::compiler::elaborate::ONE_STEP_DELAY)
    }

    /// A run-time delay expression (already scaled to global ticks by
    /// elaboration), compiled self-determined as the interpreter evaluates
    /// it.
    fn compile_delay_reg(&mut self, delay: &Expression) -> Option<RegId> {
        let delay_reg = self.compile_expr(delay, 0)?;
        if self.register_overflow {
            self.bail("bytecode_register_limit");
            return None;
        }
        Some(delay_reg)
    }

    /// The RHS of a whole-net continuous assign, fitted to the target
    /// (`compile_cont_assign`, `compile_cont_assign_delay_reg`).
    fn compile_cont_assign_rhs(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        dst_id: usize,
        width: u32,
    ) -> Option<RegId> {
        // Verilog context width = max(LHS width, RHS self-determined width).
        // Using just the LHS width truncates intermediates when operands
        // (e.g. 32-bit parameters) are wider than the target wire — but the
        // RHS width must be the LRM §11.6.1 SELF width, not the carry-aware
        // expr_max_width: the inflated context leaked dropped carries back
        // into shift results (`assign r = (a<<4)>>2` on 8-bit r computed the
        // inner shift at 12 bits and read 0x8c for 0x0c — while the IDENTICAL
        // always_comb, compiled with the plain LHS width, was correct).
        let ctx = width.max(self.lrm_self_width(rhs));
        self.pattern_ctx = self.lvalue_pattern_ctx(lhs, rhs);
        let compiled = self.compile_expr(rhs, ctx);
        self.pattern_ctx = None;
        let val_reg = compiled?;
        if self.register_overflow {
            self.bail("bytecode_register_limit");
            return None;
        }
        // §10.3.2, §6.12.1: an integral net or variable driven by a real
        // takes the real rounded (`wire [63:0] w = r;`).
        if self.signal_real.is_some() {
            if self.signal_is_real(dst_id) {
                self.emit_real_target_fit(val_reg, rhs);
            } else {
                self.emit_real_to_int_fit(val_reg, rhs, width);
            }
        }
        self.emit(Insn::Resize(val_reg, width));
        Some(val_reg)
    }

    /// Compile a continuous assign with bit-select, part-select, or concat LHS:
    /// `assign d[i] = rhs`, `assign d[hi:lo] = rhs`, `assign {a,b} = rhs`.
    /// Reuses compile_blocking_target which emits BlockingAssignBitDyn /
    /// BlockingAssignRange / concat-split insns — same sub-range semantics
    /// as the interpreted assign_value path, but at bytecode speed.
    /// Yosys gate-level netlists emit hundreds of per-bit assigns that used
    /// to fall through to the interpreter on every settle iteration.
    pub fn compile_cont_assign_lhs(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        lhs_width: u32,
    ) -> bool {
        let ctx = lhs_width.max(self.lrm_self_width(rhs));
        self.pattern_ctx = self.lvalue_pattern_ctx(lhs, rhs);
        let compiled = self.compile_expr(rhs, ctx);
        self.pattern_ctx = None;
        if let Some(val_reg) = compiled {
            if self.register_overflow {
                self.bail("bytecode_register_limit");
                return false;
            }
            if !self.value_may_be_real(lhs) {
                self.emit_real_to_int_fit(val_reg, rhs, lhs_width);
            }
            self.emit(Insn::Resize(val_reg, lhs_width));
            if let Some(done) = self.compile_vector_select_store(lhs, val_reg, false) {
                return done;
            }
            self.compile_blocking_target(lhs, val_reg, lhs_width)
        } else {
            false
        }
    }

    /// The value of a constant index: `plain_const_index`, or that of a
    /// constant expression (`rs[LO + 1]`) at its own width (§11.6.1). None for
    /// an index that is not constant or has an x or z bit.
    pub(crate) fn const_elem_label(&self, index: &Expression) -> Option<i64> {
        self.plain_const_index(index)
            .or_else(|| i64::try_from(self.fold_self_index(index)?).ok())
    }

    /// The bits `(signal, high, low)` of the member `lhs` of an element that a
    /// constant index selects from a packed array of packed structs. Also for
    /// a struct with 4-state and 2-state members, to which no store compiles.
    /// None for any other target and for an index outside the range.
    fn elem_member_bits(&self, lhs: &Expression) -> Option<(usize, u32, u32)> {
        let (hier, _, index, member) = Self::elem_member_parts(lhs)?;
        let (id, key) = self.signal_and_declared_name(hier)?;
        let (dim, ew, f) = self.packed_elem_member_place(id, &key, &member)?;
        let elem = Self::label_to_phys(dim, self.const_elem_label(index)?);
        // An index outside the range selects no bits. One inside it cannot
        // overflow: all elements together are as wide as the signal.
        let elem = u32::try_from(elem).ok()?;
        if u64::from(elem) > dim.0.abs_diff(dim.1) {
            return None;
        }
        let low = elem * ew + f.offset;
        Some((id, low + f.width - 1, low))
    }

    /// The bits that an assignment to `lhs` writes, as `(signal, high, low)`,
    /// one entry for each part of a concatenation. None when the target does
    /// not compile, and when it writes a string, an element of an unpacked
    /// array by a run-time index, or bits that a run-time index chooses.
    pub(crate) fn stored_bits(mut self, lhs: &Expression) -> Option<Vec<(usize, u32, u32)>> {
        if let Some(bits) = self.elem_member_bits(lhs) {
            return Some(vec![bits]);
        }
        let width = self.infer_lhs_width_pub(lhs);
        let zero = Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized('0'))),
            lhs.span,
        );
        if width == 0
            || !self.compile_cont_assign_lhs(lhs, &zero, width)
            || self.lhs_width_unresolved()
        {
            return None;
        }
        // A constant index is still in a register, as is the one of an
        // element of an unpacked array: with every store folded it names the
        // element's own signal and bits.
        Self::fold_const_regs_masked(&mut self.insns, self.signal_widths, FOLD_FOR_ANALYSIS);
        self.insns
            .iter()
            .filter(|insn| insn_stores_signal(insn))
            .map(|insn| match insn {
                Insn::BlockingAssign(id, ..) => {
                    let id = *id as usize;
                    Some((id, self.signal_widths[id].checked_sub(1)?, 0))
                }
                Insn::BlockingAssignRange(d) => Some((d.signal_id as usize, d.hi, d.lo)),
                _ => None,
            })
            .collect()
    }
}

/// The signals `insn` reads or writes, as id spans `(first, count)`, and the
/// names of the arrays it addresses.
fn insn_signal_refs(insn: &Insn, spans: &mut Vec<(usize, usize)>, names: &mut Vec<String>) {
    let sig = match insn {
        Insn::LoadSignal(_, s)
        | Insn::LoadSignalSigned(_, s)
        | Insn::LoadSignalBit(_, s, _)
        | Insn::BranchIfSignalFalse(s, _, _)
        | Insn::BlockingAssign(s, _, _)
        | Insn::BlockingAssignBitDyn(s, _, _)
        | Insn::BlockingAssignString(s, _)
        | Insn::NbaAssign(s, _, _)
        | Insn::NbaAssignBitDyn(s, _, _) => Some(*s),
        Insn::LoadSignalRange(d) => Some(d.signal_id),
        Insn::LoadSignalRangeDyn(d) => Some(d.signal_id),
        Insn::BlockingAssignRange(d) => Some(d.signal_id),
        Insn::BlockingAssignRangeDyn(d) => Some(d.signal_id),
        Insn::NbaAssignRange(d) => Some(d.signal_id),
        Insn::NbaAssignRangeDyn(d) => Some(d.signal_id),
        Insn::NbaAssignConst(d) => Some(d.signal_id),
        Insn::BlockingAssignDelayed(d) => Some(d.signal_id),
        Insn::BlockingAssignDelayedReg(d) => Some(d.signal_id),
        Insn::BlockingAssignDelayedSliceReg(d) => Some(d.signal_id),
        Insn::NbaAssignDelayedReg(d) => Some(d.signal_id),
        Insn::NbaAssignArrayRead(d) => {
            spans.push((d.idx_sig as usize, 1));
            Some(d.dst_sig)
        }
        _ => None,
    };
    if let Some(s) = sig {
        spans.push((s as usize, 1));
    }
    let array = match insn {
        Insn::LoadArrayElem(d) => &d.array,
        Insn::BlockingAssignArray(d) => &d.array,
        Insn::NbaAssignArray(d) => &d.array,
        Insn::BlockingAssignArrayRange(d) => &d.array,
        Insn::NbaAssignArrayRange(d) => &d.array,
        Insn::NbaAssignArrayRead(d) => &d.array,
        _ => return,
    };
    match &**array {
        ArrayOperand::Dense {
            name,
            first_id,
            lo,
            hi,
            ..
        } => {
            spans.push((*first_id, (hi - lo).unsigned_abs() as usize + 1));
            names.push(name.clone());
        }
        ArrayOperand::Named(name) => names.push(name.clone()),
    }
}

/// Whether `insn` writes a signal.
fn insn_stores_signal(insn: &Insn) -> bool {
    matches!(
        insn,
        Insn::BlockingAssign(..)
            | Insn::BlockingAssignBitDyn(..)
            | Insn::BlockingAssignString(..)
            | Insn::BlockingAssignRange(_)
            | Insn::BlockingAssignRangeDyn(_)
            | Insn::BlockingAssignDelayed(_)
            | Insn::BlockingAssignDelayedReg(_)
            | Insn::BlockingAssignDelayedSliceReg(_)
            | Insn::BlockingAssignArray(_)
            | Insn::BlockingAssignArrayRange(_)
            | Insn::NbaAssign(..)
            | Insn::NbaAssignBitDyn(..)
            | Insn::NbaAssignRange(_)
            | Insn::NbaAssignRangeDyn(_)
            | Insn::NbaAssignConst(_)
            | Insn::NbaAssignDelayedReg(_)
            | Insn::NbaAssignArray(_)
            | Insn::NbaAssignArrayRange(_)
            | Insn::NbaAssignArrayRead(_)
    )
}
