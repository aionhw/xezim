//! Local, two-dimensional and multi-dimensional unpacked arrays.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    /// The operand addressing array `name`, or None (a bail) when it has no
    /// cells to address: neither a dense id range nor element signals by
    /// name. A block-local array of a process is declared at run time into
    /// by-name storage that has neither, and a compiled store into it was
    /// dropped: `for (int i ...) arr[i] = v;` left `arr` 0 (§6.21).
    ///
    /// A dynamic array or queue has no operand either (§7.5, §7.10): its
    /// `0..63` element cells are only a placeholder backing. Elements past
    /// them live in by-name storage, and a cell outside the live size keeps
    /// a stale value, so a compiled read of `q[64]` came back x (a 2-state
    /// `t += q[i]` then summed to 0) and `q[i]` past `q.size()` read an old
    /// element instead of the default (§7.4.6). A plain element read compiles
    /// to `Insn::LoadDynElem` instead; every other shape bails to the
    /// interpreter, as stores already do (`collection_store_denied`).
    fn array_operand(&mut self, name: String) -> Option<Box<ArrayOperand>> {
        if self.is_dynamic_collection(&name) {
            self.bail("dynamic_collection_elem");
            return None;
        }
        if let Some(&(first_id, lo, hi)) = self
            .array_first_id
            .and_then(|arrays| arrays.get(name.as_str()))
        {
            let elem_w = self.arrays.get(&name).map_or(0, |&(_, _, w)| w);
            let elem_signed = self.array_elem_signed(&name, first_id);
            let elem_two_state = self.array_elem_two_state(&name, first_id);
            let elem_null_default = self.array_elem_null_default(&name);
            return Some(Box::new(ArrayOperand::Dense {
                name,
                first_id,
                lo,
                hi,
                elem_w,
                elem_signed,
                elem_two_state,
                elem_null_default,
            }));
        }
        let lo = self.arrays.get(&name).map_or(0, |&(lo, _, _)| lo);
        if self
            .signal_name_to_id
            .get(format!("{name}[{lo}]").as_str())
            .is_none()
        {
            self.bail("array_without_cells");
            return None;
        }
        Some(Box::new(ArrayOperand::Named(name)))
    }

    /// `array_operand` with the index register the element instruction
    /// reads. §7.4.2: an index into an array whose range has a negative
    /// bound addresses elements by its signed value, but the element
    /// instructions read the register's bits as an unsigned number, so
    /// `arr[-1]` of `int arr[-1:1]`, or `arr[k]` with `int k = -1`, missed its
    /// element in every compiled block (a read gave x, a write was lost).
    /// Widen the index to 64 bits first: `MoveResize` sign-extends a signed
    /// index and zero-extends an unsigned one, which stays out of range.
    /// `index`, the index expression when the source gives one, is widened
    /// the same way for any range when it is a narrow signed index that can
    /// reach an element (`narrow_signed_reaches`).
    pub(super) fn array_operand_index(
        &mut self,
        name: String,
        index: Option<&Expression>,
        idx_reg: RegId,
    ) -> Option<(Box<ArrayOperand>, RegId)> {
        let array = self.array_operand(name)?;
        let (lowest, highest) = match array.as_ref() {
            ArrayOperand::Dense { lo, hi, .. } => ((*lo).min(*hi), (*lo).max(*hi)),
            ArrayOperand::Named(name) => self
                .arrays
                .get(name)
                .map_or((0, 0), |&(lo, hi, _)| (lo.min(hi), lo.max(hi))),
        };
        if lowest >= 0 && !index.is_some_and(|e| self.narrow_signed_reaches(e, lowest, highest)) {
            return Some((array, idx_reg));
        }
        let wide = self.alloc_reg();
        self.emit(Insn::MoveResize(wide, idx_reg, 64));
        Some((array, wide))
    }

    /// §7.4.6, §11.5.1: whether a signed index narrower than 64 bits must be
    /// widened before an element or bit instruction reads it. Those
    /// instructions read the index register's bits as an unsigned number.
    /// That is right for a 32-bit `int`, whose negative values read as 2**31
    /// or more, past any range, but a narrow negative index wraps onto a real
    /// label: `k = -1` of `logic signed [1:0] k` reads as 3, so `mem[k]` of
    /// `logic [7:0] mem [0:3]` read and wrote `mem[3]`, and `v[k] = b` of
    /// `logic [3:0] v` wrote `v[3]`, where nothing may be read or written.
    /// The negative values read as `[2**(w-1), 2**w - 1]`; when that meets
    /// the labels `[lo, hi]`, the caller widens the index to 64 bits with
    /// `MoveResize`, which sign-extends a signed register, and the value read
    /// is out of range. An `int` index, or a narrow one whose negative values
    /// read past every label, gets no extra instruction.
    pub(super) fn narrow_signed_reaches(&mut self, index: &Expression, lo: i64, hi: i64) -> bool {
        if self.expr_signedness(index) != Some(true) {
            return false;
        }
        let w = self.lrm_self_width(index);
        if w == 0 || w >= 64 {
            return false;
        }
        let (first, last) = (1i128 << (w - 1), (1i128 << w) - 1);
        first <= i128::from(hi) && last >= i128::from(lo)
    }

    /// Bind a small fixed-shape local array to per-element registers. One
    /// dimension, constant bounds, at most 32 elements; every element starts
    /// at the element type's default. Returns false when the shape does not
    /// qualify (the caller bails to the AST path).
    pub(super) fn bind_local_array(
        &mut self,
        name: &str,
        dims: &[crate::ast::types::UnpackedDimension],
        data_type: &crate::ast::types::DataType,
        is_real: bool,
    ) -> bool {
        use crate::ast::types::UnpackedDimension as UD;
        if dims.len() != 1 {
            return false;
        }
        let (lo, hi, descending): (i64, i64, bool) = match &dims[0] {
            UD::Range { left, right, .. } => {
                let (Some(l), Some(r)) = (
                    self.eval_const_self(left).map(i64::from),
                    self.eval_const_self(right).map(i64::from),
                ) else {
                    return false;
                };
                (l.min(r), l.max(r), l > r)
            }
            UD::Expression { expr: e, .. } => {
                let Some(n) = self.eval_const_self(e).map(i64::from) else {
                    return false;
                };
                if n <= 0 {
                    return false;
                }
                (0, n - 1, false)
            }
            _ => return false,
        };
        let count = hi - lo + 1;
        if !(1..=256).contains(&count) {
            return false;
        }
        let elem_w = self.decl_width(data_type);
        if elem_w == 0 || (elem_w > 64 && !is_real) {
            return false;
        }
        let mut default = self.type_default_value(data_type, elem_w);
        // §7.4, §6.19: an enum or packed-struct element, which has no kind,
        // still has its type's sign.
        let elem_sign = if is_real {
            None
        } else {
            self.elem_type_signedness(data_type, None)
        };
        if let Some(signed) = elem_sign {
            default.is_signed = signed;
        }
        // §6.11.1, §7.4: each element holds a value of the element type, as a
        // formal array's elements do: an integral one keeps its sign and a
        // 2-state one no x or z (`compile_local_array_write`). Without its
        // kind a `byte` element read back unsigned. A 2-state packed array or
        // struct element, which has no kind, drops x and z the same way.
        let elem_kind = if is_real {
            None
        } else {
            self.local_kind_of(data_type, None)
                .filter(|k| matches!(k, LocalKind::Int { .. }))
        };
        let two_state = !is_real
            && self.typedef_types.is_some_and(|types| {
                crate::compiler::elaborate::is_type_two_state_resolved(data_type, types)
            });
        let mut regs = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let r = self.alloc_reg();
            self.emit(Insn::LoadConst(r, Box::new(default.clone())));
            match elem_kind {
                Some(kind) => {
                    self.local_kinds.insert(r, kind);
                    self.two_state_packed_locals.remove(&r);
                }
                None => {
                    self.local_kinds.remove(&r);
                    if two_state {
                        self.two_state_packed_locals.insert(r);
                    } else {
                        self.two_state_packed_locals.remove(&r);
                    }
                }
            }
            regs.push(r);
        }
        self.local_array_types.insert(regs[0], data_type.clone());
        self.local_var_array.insert(
            name.to_string(),
            LocalArrayBind {
                regs,
                lo,
                elem_w,
                is_real,
                elem_signed: match elem_kind {
                    Some(LocalKind::Int { signed, .. }) => Some(signed),
                    _ => elem_sign,
                },
                descending,
            },
        );
        true
    }

    /// §7.4: stamp an element's declared sign on the value stored into it,
    /// for an element type with no `LocalKind` (an enum, a packed struct).
    pub(super) fn emit_elem_sign(&mut self, reg: RegId, signed: Option<bool>) {
        match signed {
            Some(true) => self.emit(Insn::SetSigned(reg)),
            Some(false) => self.emit(Insn::ClearSigned(reg)),
            None => {}
        }
    }

    /// Normalize a dynamic index register into a 64-bit unsigned zero-based
    /// offset `idx - lo` suitable for `Insn::CaseJump` dispatch.
    fn normalize_local_array_selector(&mut self, idx_r: RegId, lo: i64) -> RegId {
        let sel = self.alloc_reg();
        self.emit(Insn::MoveResize(sel, idx_r, 64));
        if lo != 0 {
            let lo_r = self.alloc_reg();
            self.emit(Insn::LoadConst(
                lo_r,
                Box::new(Value::from_u64(lo as u64, 64)),
            ));
            self.emit(Insn::Sub(sel, sel, lo_r));
            self.emit(Insn::Resize(sel, 64));
        }
        sel
    }

    /// Emit an $O(1)$ `CaseJump` read across consecutive or explicit element registers.
    fn emit_case_jump_array_read(&mut self, sel: RegId, out: RegId, regs: &[RegId]) {
        let cj_idx = self.insns.len();
        self.emit(Insn::CaseJump(
            sel,
            Box::new(CaseJumpData {
                table: Vec::new(),
                default: 0,
            }),
        ));
        let mut table = Vec::with_capacity(regs.len());
        let mut end_jumps = Vec::with_capacity(regs.len());
        for &er in regs {
            let arm_pc = self.insns.len() as u32;
            table.push(arm_pc);
            self.emit(Insn::Move(out, er));
            end_jumps.push(self.insns.len());
            self.emit(Insn::Jump(0));
        }
        let end = self.insns.len() as u32;
        for j in end_jumps {
            self.insns[j] = Insn::Jump(end);
        }
        self.insns[cj_idx] = Insn::CaseJump(
            sel,
            Box::new(CaseJumpData {
                table,
                default: end,
            }),
        );
    }

    /// Emit an $O(1)$ `CaseJump` write across element registers.
    fn emit_case_jump_array_write(&mut self, sel: RegId, val: RegId, regs: &[RegId]) {
        let cj_idx = self.insns.len();
        self.emit(Insn::CaseJump(
            sel,
            Box::new(CaseJumpData {
                table: Vec::new(),
                default: 0,
            }),
        ));
        let mut table = Vec::with_capacity(regs.len());
        let mut end_jumps = Vec::with_capacity(regs.len());
        for &er in regs {
            let arm_pc = self.insns.len() as u32;
            table.push(arm_pc);
            self.emit(Insn::Move(er, val));
            end_jumps.push(self.insns.len());
            self.emit(Insn::Jump(0));
        }
        let end = self.insns.len() as u32;
        for j in end_jumps {
            self.insns[j] = Insn::Jump(end);
        }
        self.insns[cj_idx] = Insn::CaseJump(
            sel,
            Box::new(CaseJumpData {
                table,
                default: end,
            }),
        );
    }

    /// Element READ of a register-bound local array. A constant index picks
    /// the register directly; a dynamic one dispatches in $O(1)$ via `CaseJump`
    /// (out-of-range reads keep the element default — the type's x/0 — which
    /// matches §7.4.6).
    pub(super) fn compile_local_array_read(
        &mut self,
        name: &str,
        idx: &Expression,
    ) -> Option<RegId> {
        let ab = self.local_var_array.get(name)?.clone();
        if let Some(k) = self.eval_const_self(idx) {
            let i = (k as i64).checked_sub(ab.lo)?;
            let src = *ab.regs.get(usize::try_from(i).ok()?)?;
            let r = self.alloc_reg();
            self.emit(Insn::Move(r, src));
            return Some(r);
        }
        let idx_r = self.compile_expr(idx, 0)?;
        let out = self.alloc_reg();
        let default = if ab.is_real {
            Value::from_f64(0.0)
        } else if ab.regs.first().is_some_and(|r| {
            matches!(
                self.local_kinds.get(r),
                Some(LocalKind::Int {
                    two_state: true,
                    ..
                })
            ) || self.two_state_packed_locals.contains(r)
        }) {
            let mut z = Value::zero(ab.elem_w);
            z.is_signed = ab.elem_signed.unwrap_or(false);
            z
        } else {
            let mut x = Value::new(ab.elem_w);
            x.is_signed = ab.elem_signed.unwrap_or(false);
            x
        };
        self.emit(Insn::LoadConst(out, Box::new(default)));
        let sel = self.normalize_local_array_selector(idx_r, ab.lo);
        self.emit_case_jump_array_read(sel, out, &ab.regs);
        Some(out)
    }

    /// Element WRITE of a register-bound local array via $O(1)$ `CaseJump`.
    /// The stored value is coerced per the element type: real elements
    /// convert numerically, integral ones resize.
    pub(super) fn compile_local_array_write(
        &mut self,
        name: &str,
        idx: &Expression,
        val_reg: RegId,
    ) -> Option<bool> {
        let ab = self.local_var_array.get(name)?.clone();
        // Coerce ONCE into a scratch, then move into the selected element.
        let v = self.alloc_reg();
        self.emit(Insn::Move(v, val_reg));
        if ab.is_real {
            self.emit_to_real(v);
        } else {
            self.emit(Insn::Resize(v, ab.elem_w));
            if let Some(kind) = ab
                .regs
                .first()
                .and_then(|r| self.local_kinds.get(r))
                .copied()
            {
                self.local_kinds.insert(v, kind);
                self.emit_local_fit(v);
            } else {
                if ab
                    .regs
                    .first()
                    .is_some_and(|r| self.two_state_packed_locals.contains(r))
                {
                    // §6.11.1: an element of a 2-state type drops x and z.
                    self.emit(Insn::DropXz(v));
                }
                // §7.4: an enum or packed-struct element keeps its type's
                // sign.
                self.emit_elem_sign(v, ab.elem_signed);
            }
        }
        if let Some(k) = self.eval_const_self(idx) {
            let i = (k as i64).checked_sub(ab.lo)?;
            let dst = *ab.regs.get(usize::try_from(i).ok()?)?;
            self.emit(Insn::Move(dst, v));
            return Some(true);
        }
        let idx_r = self.compile_expr(idx, 0)?;
        let sel = self.normalize_local_array_selector(idx_r, ab.lo);
        self.emit_case_jump_array_write(sel, v, &ab.regs);
        Some(true)
    }

    /// Dynamic element READ of a `LocalArrayBank` via $O(1)$ `CaseJump`.
    pub(super) fn compile_local_bank_read(
        &mut self,
        bank: LocalArrayBank,
        idx: &Expression,
    ) -> Option<RegId> {
        let idx_r = self.compile_expr(idx, 0)?;
        let out = self.alloc_reg();
        let default = self.local_bank_default(bank);
        self.emit(Insn::LoadConst(out, Box::new(default)));
        let sel = self.normalize_local_array_selector(idx_r, bank.lo);
        let regs: Vec<RegId> = (0..bank.len).map(|i| bank.base + i as RegId).collect();
        self.emit_case_jump_array_read(sel, out, &regs);
        Some(out)
    }

    /// The value an element of `bank` reads at an invalid index (§7.4.6).
    fn local_bank_default(&self, bank: LocalArrayBank) -> Value {
        match bank.element {
            Some(LocalKind::Real) => Value::from_f64(0.0),
            Some(LocalKind::Str) => Value::from_string(""),
            Some(LocalKind::Handle) => Value::zero(32),
            Some(LocalKind::Int {
                width,
                signed,
                two_state,
            }) => {
                let w = width.max(bank.width).max(1);
                let mut v = if two_state {
                    Value::zero(w)
                } else {
                    Value::new(w)
                };
                v.is_signed = signed;
                v
            }
            None => {
                // §7.4.6: a 2-state element reads 0, a 4-state one x.
                let w = bank.width.max(1);
                let mut v = if bank.two_state {
                    Value::zero(w)
                } else {
                    Value::new(w)
                };
                v.is_signed = bank.signed.unwrap_or(false);
                v
            }
        }
    }

    /// Dynamic element WRITE of a `LocalArrayBank` via $O(1)$ `CaseJump`.
    pub(super) fn compile_local_bank_write(
        &mut self,
        bank: LocalArrayBank,
        idx: &Expression,
        val_reg: RegId,
    ) -> bool {
        let Some(idx_r) = self.compile_expr(idx, 0) else {
            return false;
        };
        let sel = self.normalize_local_array_selector(idx_r, bank.lo);
        self.emit_local_bank_store(bank, Err(sel), val_reg);
        true
    }

    /// Store `val_reg` into element `sel` of `bank`, fitted to the element
    /// type: `Ok` a constant 0-based slot, `Err` a register holding one (any
    /// value; out of range stores nothing, §7.4.6).
    fn emit_local_bank_store(
        &mut self,
        bank: LocalArrayBank,
        sel: Result<usize, RegId>,
        val_reg: RegId,
    ) {
        let v = self.alloc_reg();
        self.emit(Insn::Move(v, val_reg));
        if matches!(bank.element, Some(LocalKind::Real)) {
            self.emit_to_real(v);
        } else {
            self.emit(Insn::Resize(v, bank.width));
            if let Some(kind) = bank.element {
                self.local_kinds.insert(v, kind);
                self.emit_local_fit(v);
            } else {
                if bank.two_state {
                    // §6.11.1: an element of a 2-state type drops x and z.
                    self.emit(Insn::DropXz(v));
                }
                self.emit_elem_sign(v, bank.signed);
            }
        }
        match sel {
            Ok(slot) => self.emit(Insn::Move(bank.base + slot as RegId, v)),
            Err(sel) => {
                let regs: Vec<RegId> = (0..bank.len).map(|i| bank.base + i as RegId).collect();
                self.emit_case_jump_array_write(sel, v, &regs);
            }
        }
    }

    /// §7.4.2: the two-dimensional local bank (see `LocalArrayBank::cols`)
    /// that `e`, a name or a chain of selects of one, is rooted at, with the
    /// number of selects applied to it (a name may carry its own).
    pub(super) fn local_bank2_root(&self, e: &Expression) -> Option<(LocalArrayBank, usize)> {
        let mut cur = e;
        let mut depth = 0usize;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => {
                    cur = expr;
                    depth += 1;
                }
                ExprKind::RangeSelect(rs) => {
                    cur = &rs.expr;
                    depth += 1;
                }
                ExprKind::Paren(x) => cur = x,
                ExprKind::Ident(h) => {
                    if h.root.is_some() || h.path.len() != 1 {
                        return None;
                    }
                    let bank = *self.local_array_regs.get(&h.path[0].name.name)?;
                    bank.cols?;
                    return Some((bank, depth + h.path[0].selects.len()));
                }
                _ => return None,
            }
        }
    }

    /// `(bank, i, j)` when `e` is exactly `m[i][j]` on a two-dimensional
    /// local bank.
    pub(super) fn local_bank2_elem<'e>(
        &self,
        e: &'e Expression,
    ) -> Option<(LocalArrayBank, &'e Expression, &'e Expression)> {
        // `m[i][j]` as two selects, or as a name carrying both.
        let (h, i, j) = match &e.kind {
            ExprKind::Index { expr, index: j } => {
                let ExprKind::Index { expr: root, index: i } = &expr.kind else {
                    return None;
                };
                let ExprKind::Ident(h) = &root.kind else {
                    return None;
                };
                if !h.path.first()?.selects.is_empty() {
                    return None;
                }
                (h, &**i, &**j)
            }
            ExprKind::Ident(h) => match h.path.first()?.selects.as_slice() {
                [i, j] => (h, i, j),
                _ => return None,
            },
            _ => return None,
        };
        if h.root.is_some() || h.path.len() != 1 {
            return None;
        }
        let bank = *self.local_array_regs.get(&h.path[0].name.name)?;
        bank.cols?;
        Some((bank, i, j))
    }

    /// §7.4, §11.8.2: `e` is an element of a register-bank local array of
    /// `real` (one- or two-dimensional).
    pub(super) fn local_bank_elem_is_real(&self, e: &Expression) -> bool {
        let bank = match &e.kind {
            ExprKind::Index { expr, .. } => match &expr.kind {
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
                {
                    self.local_array_regs
                        .get(&h.path[0].name.name)
                        .copied()
                        .filter(|b| b.cols.is_none())
                }
                _ => None,
            },
            _ => None,
        }
        .or_else(|| self.local_bank2_elem(e).map(|(b, _, _)| b));
        bank.is_some_and(|b| matches!(b.element, Some(LocalKind::Real)))
    }

    /// The 0-based element selector of `m[i][j]` on a two-dimensional bank:
    /// `(i - lo) * row_len + (j - inner_lo)`, or one past the last element
    /// when either index is out of its own range or has x/z bits (§7.4.6),
    /// so a read keeps the element default and a store writes nothing.
    /// Constant indices fold; a constant out of range bails, as a
    /// one-dimensional bank does.
    fn local_bank2_selector(
        &mut self,
        bank: LocalArrayBank,
        i: &Expression,
        j: &Expression,
    ) -> Option<Result<usize, RegId>> {
        let (row_len, inner_lo, _) = bank.cols?;
        let rows = bank.len / row_len;
        if let (Some(ci), Some(cj)) = (self.fold_select_i64(i), self.fold_select_i64(j)) {
            let (r, c) = (ci - bank.lo, cj - inner_lo);
            if r < 0 || c < 0 || r as usize >= rows || c as usize >= row_len {
                self.bail("local_array_oob");
                return None;
            }
            return Some(Ok(r as usize * row_len + c as usize));
        }
        let iv = self.compile_expr(i, 0)?;
        let jv = self.compile_expr(j, 0)?;
        let si = self.normalize_local_array_selector(iv, bank.lo);
        let sj = self.normalize_local_array_selector(jv, inner_lo);
        // Unsigned compares: a negative index wrapped to a huge value.
        self.emit(Insn::ClearSigned(si));
        self.emit(Insn::ClearSigned(sj));
        let rows_r = self.alloc_reg();
        self.emit(Insn::LoadConst(rows_r, Box::new(Value::from_u64(rows as u64, 64))));
        let cols_r = self.alloc_reg();
        self.emit(Insn::LoadConst(cols_r, Box::new(Value::from_u64(row_len as u64, 64))));
        let ok = self.alloc_reg();
        let t = self.alloc_reg();
        self.emit(Insn::Lt(ok, si, rows_r));
        self.emit(Insn::Lt(t, sj, cols_r));
        self.emit(Insn::BitAnd(ok, ok, t));
        let flat = self.alloc_reg();
        self.emit(Insn::Mul(flat, si, cols_r));
        self.emit(Insn::Resize(flat, 64));
        self.emit(Insn::Add(flat, flat, sj));
        self.emit(Insn::Resize(flat, 64));
        let br = self.insns.len();
        self.emit(Insn::BranchIfFalse(ok, 0));
        let after = self.insns.len() as u32 + 2;
        self.emit(Insn::Jump(after));
        let oob = self.insns.len() as u32;
        self.emit(Insn::LoadConst(flat, Box::new(Value::from_u64(bank.len as u64, 64))));
        self.insns[br] = Insn::BranchIfFalse(ok, oob);
        Some(Err(flat))
    }

    /// READ of `m[i][j]` on a two-dimensional local bank.
    pub(super) fn compile_local_bank2_read(
        &mut self,
        bank: LocalArrayBank,
        i: &Expression,
        j: &Expression,
    ) -> Option<RegId> {
        match self.local_bank2_selector(bank, i, j)? {
            Ok(slot) => {
                let r = self.alloc_reg();
                self.emit(Insn::Move(r, bank.base + slot as RegId));
                Some(r)
            }
            Err(sel) => {
                let out = self.alloc_reg();
                let default = self.local_bank_default(bank);
                self.emit(Insn::LoadConst(out, Box::new(default)));
                let regs: Vec<RegId> = (0..bank.len).map(|k| bank.base + k as RegId).collect();
                self.emit_case_jump_array_read(sel, out, &regs);
                Some(out)
            }
        }
    }

    /// STORE into `m[i][j]` on a two-dimensional local bank.
    pub(super) fn compile_local_bank2_write(
        &mut self,
        bank: LocalArrayBank,
        i: &Expression,
        j: &Expression,
        val_reg: RegId,
    ) -> bool {
        let Some(sel) = self.local_bank2_selector(bank, i, j) else {
            return false;
        };
        self.emit_local_bank_store(bank, sel, val_reg);
        true
    }

    /// DYNAMIC element read of a 2-D unpacked array (`a[i][j]` with
    /// non-constant indices). Elements are materialized contiguously
    /// row-major (see the simulator's arrays_2d build loop), so the read is a
    /// bounds-checked flat index over one Dense operand:
    /// `flat = (i-lo1)*ncols + (j-lo2)`; an out-of-range index in EITHER
    /// dimension yields x (§7.4.6), which the per-dim guard folds into the
    /// flat index by driving it out of the Dense operand's own range.
    pub(super) fn compile_2d_array_read(
        &mut self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
        i_expr: &Expression,
        j_expr: &Expression,
    ) -> Option<RegId> {
        let (array, flat) = self.compile_2d_flat_index(hier, i_expr, j_expr)?;
        let dest = self.alloc_reg();
        self.emit(Insn::LoadArrayElem(LoadArrayElemData::boxed(dest, array, flat)));
        Some(dest)
    }

    /// The `module.arrays_2d` entry of `hier`, as named or in the current
    /// scope, with the key it was found under.
    pub(super) fn arrays_2d_entry(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<(String, Array2dShape)> {
        let raw = Self::hier_raw_name(hier);
        let arrays_2d = self.arrays_2d?;
        arrays_2d
            .get(raw.as_str())
            .map(|s| (raw.clone(), *s))
            .or_else(|| {
                self.scope_of(hier).and_then(|sc| {
                    let q = cat_dot(sc, &raw);
                    arrays_2d.get(q.as_str()).map(|s| (q, *s))
                })
            })
    }

    /// §6.16, §7.4.2: whether the elements of the 2-D unpacked array `hier`
    /// are strings. A string element holds a value of its own length, which
    /// a store at the element width would pad to the 1,024 bits the array
    /// gives it. An array the string registry names has them; so has one
    /// with 1,024-bit elements, unless its declared type, with typedefs
    /// resolved, is packed.
    pub(super) fn array_2d_elem_is_string(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> bool {
        use crate::ast::types::DataType;
        let Some((key, (_, _, elem_w))) = self.arrays_2d_entry(hier) else {
            return false;
        };
        if self
            .string_signals
            .is_some_and(|s| s.contains(key.as_str()))
        {
            return true;
        }
        elem_w == 1024
            && !self
                .var_decl_types
                .and_then(|t| t.get(key.as_str()))
                .is_some_and(|dt| {
                    matches!(
                        self.resolved_decl_type(dt, None),
                        DataType::IntegerVector { .. } | DataType::Enum(_) | DataType::Struct(_)
                    )
                })
    }

    /// Declared width of a fully indexed element of a multidimensional
    /// unpacked array (§7.4.5): the materialized cell's width when the indices
    /// are constant, the `arrays_2d` element width when they are not. Anything
    /// else (a row, a select inside an element) answers None. A string
    /// element answers 0: its value is self-determined, like a string signal.
    pub(super) fn multi_dim_unpacked_elem_width(&self, lhs: &Expression) -> Option<u32> {
        if let Some(id) = self.const_multi_dim_array_elem_signal_id(lhs) {
            return Some(self.signal_widths[id]);
        }
        let ExprKind::Index { expr, index } = &lhs.kind else {
            return None;
        };
        let (hier, idxs) = self.flatten_index_chain_exprs(expr, index)?;
        if idxs.len() != 2 {
            return None;
        }
        self.arrays_2d_entry(hier).map(|(_, (_, _, w))| w)
    }

    /// Shared row-major addressing for a DYNAMIC 2-D unpacked element
    /// (`a[i][j]`): returns the Dense operand and the register holding
    /// `flat = (i-lo1)*ncols + (j-lo2)`, with an out-of-range index in EITHER
    /// dimension forced one past the operand's range so the element access
    /// itself reports it (§7.4.6: read yields x, write is discarded).
    pub(super) fn compile_2d_flat_index(
        &mut self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
        i_expr: &Expression,
        j_expr: &Expression,
    ) -> Option<(Box<ArrayOperand>, RegId)> {
        let (key, ((lo1, hi1), (lo2, hi2), elem_w)) = self.arrays_2d_entry(hier)?;
        // A queue or dynamic array of rows: see `array_operand`.
        if self.is_dynamic_collection(&key) {
            self.bail("dynamic_collection_elem");
            return None;
        }
        // §7.4.2: a 2-D array kept in packed memory has no element names,
        // only its first cell id, and its cells are row-major like named ones.
        let first_id = match self
            .signal_name_to_id
            .get(format!("{}[{}][{}]", key, lo1, lo2).as_str())
        {
            Some(&id) => id,
            None => {
                let (id, shape) = self.array_nd_first_id?.get(key.as_str())?;
                if shape.as_slice() != [(lo1, hi1), (lo2, hi2)] {
                    return None;
                }
                *id
            }
        };
        let elem_signed = self.array_elem_signed(&key, first_id);
        let ncols = hi2 - lo2 + 1;
        let count = (hi1 - lo1 + 1) * ncols;
        let mut iv = self.compile_expr(i_expr, 0)?;
        let mut jv = self.compile_expr(j_expr, 0)?;
        // Widen to 64 bits, as `array_operand_index` does, so an index past 32
        // bits stays out of range (§7.4.6) instead of wrapping to an element,
        // and so does a narrow negative one (`narrow_signed_reaches`).
        if lo1 < 0 || self.narrow_signed_reaches(i_expr, lo1, hi1) {
            let s = self.alloc_reg();
            self.emit(Insn::MoveResize(s, iv, 64));
            self.emit(Insn::SetSigned(s));
            iv = s;
        }
        if lo2 < 0 || self.narrow_signed_reaches(j_expr, lo2, hi2) {
            let s = self.alloc_reg();
            self.emit(Insn::MoveResize(s, jv, 64));
            self.emit(Insn::SetSigned(s));
            jv = s;
        }
        // In-range test per §7.4.6. The flat index is forced to `count`
        // (one past the Dense range) when either dimension is out of
        // range, and LoadArrayElem's own bounds check turns that into x.
        let mut lo1_v = Value::from_u64(lo1 as u64, 32);
        lo1_v.is_signed = lo1 < 0;
        let lo1_r = self.alloc_reg();
        self.emit(Insn::LoadConst(lo1_r, Box::new(lo1_v)));
        let mut hi1_v = Value::from_u64(hi1 as u64, 32);
        hi1_v.is_signed = lo1 < 0;
        let hi1_r = self.alloc_reg();
        self.emit(Insn::LoadConst(hi1_r, Box::new(hi1_v)));
        let mut lo2_v = Value::from_u64(lo2 as u64, 32);
        lo2_v.is_signed = lo2 < 0;
        let lo2_r = self.alloc_reg();
        self.emit(Insn::LoadConst(lo2_r, Box::new(lo2_v)));
        let mut hi2_v = Value::from_u64(hi2 as u64, 32);
        hi2_v.is_signed = lo2 < 0;
        let hi2_r = self.alloc_reg();
        self.emit(Insn::LoadConst(hi2_r, Box::new(hi2_v)));
        let ok = self.alloc_reg();
        let t = self.alloc_reg();
        self.emit(Insn::Geq(ok, iv, lo1_r));
        self.emit(Insn::Leq(t, iv, hi1_r));
        self.emit(Insn::BitAnd(ok, ok, t));
        self.emit(Insn::Geq(t, jv, lo2_r));
        self.emit(Insn::BitAnd(ok, ok, t));
        self.emit(Insn::Leq(t, jv, hi2_r));
        self.emit(Insn::BitAnd(ok, ok, t));
        // flat = (i-lo1)*ncols + (j-lo2)
        let flat = self.alloc_reg();
        self.emit(Insn::Sub(flat, iv, lo1_r));
        self.emit(Insn::Resize(flat, 32));
        self.emit(Insn::ClearSigned(flat));
        let nc = self.alloc_reg();
        self.emit(Insn::LoadConst(
            nc,
            Box::new(Value::from_u64(ncols as u64, 32)),
        ));
        self.emit(Insn::Mul(flat, flat, nc));
        self.emit(Insn::Resize(flat, 32));
        let jrel = self.alloc_reg();
        self.emit(Insn::Sub(jrel, jv, lo2_r));
        self.emit(Insn::Resize(jrel, 32));
        self.emit(Insn::ClearSigned(jrel));
        self.emit(Insn::Add(flat, flat, jrel));
        self.emit(Insn::Resize(flat, 32));
        // guard: !ok -> flat = count (out of the Dense range -> x)
        let br = self.insns.len();
        self.emit(Insn::BranchIfFalse(ok, 0));
        let after_ok = self.insns.len() as u32 + 2;
        self.emit(Insn::Jump(after_ok));
        let oob = self.insns.len() as u32;
        self.emit(Insn::LoadConst(
            flat,
            Box::new(Value::from_u64(count as u64, 32)),
        ));
        self.insns[br] = Insn::BranchIfFalse(ok, oob);
        let elem_two_state = self.array_elem_two_state(&key, first_id);
        let elem_null_default = self.array_elem_null_default(&key);
        Some((
            Box::new(ArrayOperand::Dense {
                name: key,
                first_id,
                lo: 0,
                hi: count - 1,
                elem_w,
                elem_signed,
                elem_two_state,
                elem_null_default,
            }),
            flat,
        ))
    }

    pub(super) fn array_elem_signed(&self, name: &str, first_id: usize) -> bool {
        if let Some(&sg) = self.signal_signed.get(first_id) {
            return sg;
        }
        let Some(types) = self.var_decl_types else {
            return false;
        };
        let dt = types.get(name).or_else(|| {
            let mut b = name;
            while let Some(p) = b.rfind('[') {
                b = &b[..p];
                if let Some(dt) = types.get(b) {
                    return Some(dt);
                }
            }
            None
        });
        dt.is_some_and(|dt| match self.typedef_types {
            Some(tt) => crate::compiler::elaborate::is_type_signed_resolved(dt, tt),
            None => crate::compiler::elaborate::is_type_signed(dt),
        })
    }

    pub(super) fn array_elem_two_state(&self, name: &str, first_id: usize) -> bool {
        if let Some(ts) = self.signal_two_state
            && let Some(&is_ts) = ts.get(first_id)
        {
            let is_real = self
                .signal_real
                .and_then(|r| r.get(first_id).copied())
                .unwrap_or(false);
            return is_ts && !is_real;
        }
        let Some(types) = self.var_decl_types else {
            return false;
        };
        let dt = types.get(name).or_else(|| {
            let mut b = name;
            while let Some(p) = b.rfind('[') {
                b = &b[..p];
                if let Some(dt) = types.get(b) {
                    return Some(dt);
                }
            }
            None
        });
        dt.is_some_and(|dt| match self.typedef_types {
            Some(tt) => {
                !crate::compiler::elaborate::is_type_real_resolved(dt, tt)
                    && crate::compiler::elaborate::is_type_two_state_resolved(dt, tt)
            }
            None => {
                !crate::compiler::elaborate::is_type_real(dt)
                    && crate::compiler::elaborate::is_type_two_state(dt)
            }
        })
    }

    /// §7.4.6, Table 7-1: whether the elements of the unpacked array
    /// `name` read `null` at an invalid index — a class handle (also
    /// through a typedef, and an interface class), a chandle or a virtual
    /// interface — rather than the `'X` a 4-state integral element reads.
    /// The dense element load's miss arm keys on this; without it
    /// `ca[9] == null` for a module-scope `C ca[4]` was `x`, not true.
    pub(super) fn array_elem_null_default(&self, name: &str) -> bool {
        use crate::ast::types::{DataType, SimpleType};
        let Some(types) = self.var_decl_types else {
            return false;
        };
        let dt = types.get(name).or_else(|| {
            let mut b = name;
            while let Some(p) = b.rfind('[') {
                b = &b[..p];
                if let Some(dt) = types.get(b) {
                    return Some(dt);
                }
            }
            None
        });
        let Some(dt) = dt else {
            return false;
        };
        let scope = name.rsplit_once('.').map(|(scope, _)| scope);
        match self.resolved_decl_type(dt, scope) {
            DataType::Simple {
                kind: SimpleType::Chandle,
                ..
            } => true,
            DataType::Interface { .. } => true,
            DataType::TypeReference { name, .. } => self
                .classes
                .is_some_and(|classes| classes.contains_key(&name.qualified())),
            _ => false,
        }
    }

    /// Resolve a fully-indexed 2D/ND unpacked-array element whose indices are
    /// compile-time constants. Elaboration materializes these cells as scalar
    /// signals named `base[i][j]...`, so generated flop arrays can use the
    /// ordinary scalar bytecode paths instead of falling back to the AST.
    pub(super) fn const_multi_dim_array_elem_signal_id(&self, expr: &Expression) -> Option<usize> {
        if !matches!(expr.kind, ExprKind::Index { .. }) {
            return None;
        }

        fn collect<'e>(
            compiler: &BytecodeCompiler<'_>,
            expr: &'e Expression,
            indices: &mut Vec<u32>,
        ) -> Option<&'e HierarchicalIdentifier> {
            match &expr.kind {
                ExprKind::Index { expr, index } => {
                    let hier = collect(compiler, expr, indices)?;
                    indices.push(compiler.eval_const_self(index)?);
                    Some(hier)
                }
                ExprKind::Paren(inner) => collect(compiler, inner, indices),
                ExprKind::Ident(hier) => Some(hier),
                _ => None,
            }
        }

        let mut indices = Vec::new();
        let hier = collect(self, expr, &mut indices)?;
        if indices.len() < 2 || !self.is_multi_dim_array(hier) {
            return None;
        }

        let raw = Self::hier_raw_name(hier);
        let mut indexed = raw.clone();
        for index in indices {
            indexed.push('[');
            indexed.push_str(&index.to_string());
            indexed.push(']');
        }

        if !raw.contains('.') {
            if let Some(scope) = self.scope_of(hier) {
                if let Some(&id) = self
                    .signal_name_to_id
                    .get(format!("{}.{}", scope, indexed).as_str())
                {
                    return Some(id);
                }
            }
        }
        if let Some(&id) = self.signal_name_to_id.get(indexed.as_str()) {
            return Some(id);
        }
        if let Some(scope) = self.scope_of(hier) {
            if let Some(&id) = self
                .signal_name_to_id
                .get(format!("{}.{}", scope, indexed).as_str())
            {
                return Some(id);
            }
        }
        None
    }

    pub(super) fn flattened_outer_const_signal_id(&self, expr: &Expression) -> Option<usize> {
        let ExprKind::Index { expr: base, index } = &expr.kind else {
            return None;
        };
        // Generated-loop expansion has already selected the unpacked element
        // and baked its index into the hierarchical instance path. The AST
        // retains the now-redundant constant select (`flat[i][bit]`), while
        // the signal table contains `flat` as the selected packed element.
        // Accept every constant here, not only zero; the shape guards below
        // keep real unpacked and multi-dimensional packed arrays out.
        self.eval_const_expr(index)?;
        let ExprKind::Ident(hier) = &base.kind else {
            return None;
        };
        if self.lookup_array_name(hier).is_some() {
            return None;
        }
        // A multi-D PACKED base (`logic [1:0][3:0][7:0] foo`) is NOT a
        // flattening no-op: `foo[0]` selects a slice, so `foo[0][j]` must
        // not degrade to a bit-select of the whole vector (§7.4.1).
        //
        // Ask the SHAPE question, not the width question. `packed_elem_width_of`
        // filters out elem_w == 1, which is right for a single-index select
        // (element `i` of `[N-1:0][0:0]` IS physically bit `i`, so `foo[i]`
        // may fuse as a bit-select) but wrong here: `foo[i][0]` still selects
        // WITHIN element `i`. With the unit-width element filtered away this
        // guard never fired, the whole-vector signal id was returned, and the
        // caller emitted `BlockingAssignBitDyn(foo, 0)` — every `foo[i][0]`
        // wrote bit 0 regardless of `i`. `[N-1:0][1:0]` was correct precisely
        // because the filter let its width through and this guard bailed.
        if self.is_packed_multi_dim(hier) {
            return None;
        }
        // A genuine 2D/ND UNPACKED array (`logic [7:0] m [2][2]`) also carries
        // a bogus scalar signal for its base name; `m[0][j]` must select the
        // element (interpreter path), NOT bit-select that scalar.
        if self.is_multi_dim_array(hier) {
            return None;
        }
        self.lookup_signal_id(hier)
    }

    /// Number of unpacked dimensions declared for `hier`'s dense array. The
    /// returned count lets width analysis distinguish a fully indexed whole
    /// element from one further packed/bit select.
    pub(super) fn unpacked_dim_count(&self, hier: &HierarchicalIdentifier) -> usize {
        let raw = Self::hier_raw_name(hier);
        if let Some(nd) = self.arrays_nd.and_then(|m| m.get(&raw)) {
            return nd.0.len();
        }
        if let Some(dims) = self.unpacked_decl_dims.and_then(|m| m.get(&raw)) {
            return dims.len();
        }
        if self.arrays_2d.and_then(|m| m.get(&raw)).is_some() {
            return 2;
        }
        if self.lookup_array_name(hier).is_some() {
            return 1;
        }
        0
    }

    /// True when `hier`'s base name is a registered 2D/ND unpacked array.
    pub(super) fn is_multi_dim_array(&self, hier: &HierarchicalIdentifier) -> bool {
        let Some(set) = self.multi_dim_arrays else {
            return false;
        };
        let raw = Self::hier_raw_name(hier);
        if set.contains(raw.as_str()) {
            return true;
        }
        if let Some(scope) = self.scope_of(hier) {
            if set.contains(cat_dot(scope, &raw).as_str()) {
                return true;
            }
        }
        if hier.path.len() == 1 && set.contains(hier.path[0].name.name.as_str()) {
            return true;
        }
        false
    }

    pub(super) fn flattened_const_range_target(
        &self,
        expr: &Expression,
        left: &Expression,
        right: &Expression,
    ) -> Option<(usize, u32, u32)> {
        let ExprKind::Index { expr: base, index } = &expr.kind else {
            return None;
        };
        let outer = self.eval_const_self(index)?;
        let ExprKind::Ident(hier) = &base.kind else {
            return None;
        };
        if self.lookup_array_name(hier).is_some() {
            return None;
        }
        if self.is_multi_dim_array(hier) {
            return None;
        }
        let id = self.lookup_signal_id(hier)?;
        let l = self.eval_const_self(left)?;
        let r = self.eval_const_self(right)?;
        let (lo, hi) = if l >= r { (r, l) } else { (l, r) };
        // §7.4.1: the element stride is the DECLARED element width, not the
        // slice width — `d[1][31:0]` on `logic [4:0][63:0] d` targets bits
        // [95:64], not [63:32]. The slice-width fallback stays for signals
        // with no packed metadata (the generated-loop flattening case this
        // helper was built for, where slice == element by construction).
        let (stride, base_bit) = match self.packed_elem_width_of(hier) {
            Some(decl_ew) => {
                if hi >= decl_ew {
                    return None; // slice exceeds the element: not this shape
                }
                let dim = self.packed_outer_dim(hier);
                let lsb = Self::packed_elem_lsb(dim, outer as i64, decl_ew);
                if lsb < 0 {
                    return None;
                }
                (0, lsb as u32)
            }
            None => (hi - lo + 1, 0),
        };
        let flat_lo = if stride == 0 {
            base_bit.checked_add(lo)?
        } else {
            outer.checked_mul(stride)?.checked_add(lo)?
        };
        let flat_hi = if stride == 0 {
            base_bit.checked_add(hi)?
        } else {
            outer.checked_mul(stride)?.checked_add(hi)?
        };
        if flat_hi < self.signal_widths[id] {
            Some((id, flat_hi, flat_lo))
        } else {
            None
        }
    }

    /// Signal id of a multi-dimensional unpacked array element addressed as
    /// `base[i][j]…` with CONSTANT indices. `outer_base` is the expression to
    /// the left of the final index (itself one or more Index nodes over an
    /// Ident); `last_index` is the final subscript. Returns None for a dynamic
    /// index or when no such element is registered.
    pub(super) fn multi_dim_elem_signal_id(
        &self,
        outer_base: &Expression,
        last_index: &Expression,
    ) -> Option<usize> {
        // Only nested indexing can name a multi-dim element.
        if !matches!(outer_base.kind, ExprKind::Index { .. }) {
            return None;
        }
        // §11.5.1: an x/z literal folds to 0 here; it names no element.
        if self.is_xz_literal(last_index) {
            return None;
        }
        let mut subs: Vec<u32> = vec![self.eval_const_self(last_index)?];
        let mut cur = outer_base;
        let hier = loop {
            match &cur.kind {
                ExprKind::Index { expr: b, index: i } => {
                    if self.is_xz_literal(i) {
                        return None;
                    }
                    subs.push(self.eval_const_self(i)?);
                    cur = b;
                }
                ExprKind::Ident(h) => break h,
                _ => return None,
            }
        };
        subs.reverse();
        let raw = Self::hier_raw_name(hier);
        let suffix: String = subs.iter().map(|i| format!("[{}]", i)).collect();
        let mut candidates = vec![format!("{}{}", raw, suffix)];
        if let Some(scope) = self.scope_of(hier) {
            candidates.push(format!("{}.{}{}", scope, raw, suffix));
        }
        if let Some(leaf) = hier.path.last() {
            candidates.push(format!("{}{}", leaf.name.name, suffix));
        }
        candidates
            .iter()
            .find_map(|n| self.lookup_signal_id_by_name(n.as_str()))
    }

    pub(super) fn lookup_array_name(&self, hier: &HierarchicalIdentifier) -> Option<String> {
        // An ASSOCIATIVE array is never a dense array, whatever tables its
        // name also appears in: a dense LoadArrayElem keyed by (say) a string
        // literal reads garbage. Assoc lvalues have their own path
        // (`is_assoc_target`); reads that land here must bail instead.
        if self.is_assoc_target(hier) {
            return None;
        }
        let raw = Self::hier_raw_name(hier);
        let dense = |name: &str| -> bool {
            // An ARRAY OF COLLECTIONS registers its outer shape in `arrays`
            // but each element is its own queue/dynamic/associative container
            // (`int a[2][u8_t]`), living OUTSIDE the dense cells this name
            // resolves to — a compiled LoadArrayElem read the fake backing
            // and `mem[h][addr]` compared against garbage the moment the
            // enclosing loop compiled (found when the new do-while arm
            // compiled a block the old bail had kept on the AST path). The
            // element registrations are keyed `name[lo]`, so probe that.
            let Some((lo, _, _)) = self.arrays.get(name) else {
                return false;
            };
            let elem = format!("{}[{}]", name, lo);
            !(self.assoc_arrays.is_some_and(|m| m.contains_key(&elem))
                || self.queue_vars.is_some_and(|m| m.contains(&elem))
                || self.dynamic_arrays.is_some_and(|m| m.contains(&elem)))
        };
        let canonical = self.signal_name_to_id.canonical_interface_name(&raw);
        if canonical != raw && self.arrays.contains_key(canonical.as_ref()) {
            return dense(&canonical).then(|| canonical.into_owned());
        }
        if self.arrays.contains_key(&raw) {
            return dense(&raw).then_some(raw);
        }
        if let Some(scope) = self.scope_of(hier) {
            let qualified = cat_dot(scope, &raw);
            if self.arrays.contains_key(&qualified) {
                return dense(&qualified).then_some(qualified);
            }
        }
        if hier.path.len() == 1 {
            let leaf = &hier.path[0].name.name;
            if self.arrays.contains_key(leaf) {
                return dense(leaf).then_some(leaf.clone());
            }
        }
        // §6.20.2/§26.3 (issue #425): an UNPACKED-ARRAY package localparam
        // registers under its QUALIFIED key only (`pkg::LIM`, elements
        // `pkg::LIM[i]`) — bare visibility stays with the import machinery,
        // unlike package variables, which hoist bare. `hier_raw_name` joins
        // with '.', so `pkg::LIM` probed as "pkg.LIM" and missed, and the
        // element read degraded to a bit-select of a phantom scalar. Probe
        // the '::'-joined two-segment spelling; a dotted hierarchical name
        // never contains '::', so this cannot capture another name.
        if hier.path.len() == 2
            && hier.path.iter().all(|s| s.selects.is_empty())
            && hier.root.is_none()
        {
            let q = format!("{}::{}", hier.path[0].name.name, hier.path[1].name.name);
            if self.arrays.contains_key(&q) {
                return dense(&q).then_some(q);
            }
        }
        // Top-prefix strip, as `resolve_signal_id` does for scalars: an
        // absolute `<top>.<inst>.<mem>` path names the array registered as
        // `<inst>.<mem>` (top-level instances carry no prefix). Without it a
        // testbench's memory-image loops (`tb.x_soc...ram0.mem[i][7:0] = ...`)
        // bailed to the statement interpreter at ~1.5 us a store.
        if let Some(top) = &self.top_module_name {
            if let Some(stripped) = raw.strip_prefix(&format!("{}.", top)) {
                if self.arrays.contains_key(stripped) {
                    return dense(stripped).then_some(stripped.to_string());
                }
            }
        }
        None
    }

    /// Does `e` name a whole unpacked array, dynamic array or queue (or a
    /// slice of one)? Conservative: any name registered as a collection in
    /// this scope or at the top counts.
    pub(super) fn names_unpacked_collection(&self, e: &Expression) -> bool {
        let e = match &e.kind {
            ExprKind::Paren(i) => i.as_ref(),
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; expr.as_ref() },
            _ => e,
        };
        let ExprKind::Ident(h) = &e.kind else {
            return false;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return false;
        }
        let raw = h
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let is_coll = |n: &str| {
            self.arrays.contains_key(n)
                || self.arrays_2d.is_some_and(|m| m.contains_key(n))
                || self.multi_dim_arrays.is_some_and(|m| m.contains(n))
                || self.dynamic_arrays.is_some_and(|m| m.contains(n))
                || self.queue_vars.is_some_and(|m| m.contains(n))
        };
        if is_coll(&raw) {
            return true;
        }
        self.scope_hint
            .as_ref()
            .is_some_and(|scope| is_coll(&cat_dot(scope, &raw)))
    }

    /// Hoist disjoint full-range `dst[i] <= src[i]` copies out of a canonical
    /// packed loop. All slices are written in the same NBA region and the
    /// sources are side-effect-free signal reads, so a single whole-vector NBA
    /// is equivalent while avoiding loop-control and per-slice queue work.
    /// Every uncertain shape returns None and uses normal lowering.
    pub(super) fn full_range_nba_copy_plan(
        &self,
        init: &[ForInit],
        condition: Option<&Expression>,
        step: &[Expression],
        body: &Statement,
    ) -> Option<(Vec<(usize, usize, u32)>, Statement)> {
        let [
            ForInit::VarDecl {
                name: loop_id,
                init: start_expr,
                ..
            },
        ] = init
        else {
            return None;
        };
        let loop_name = loop_id.name.as_str();
        let start = self.eval_const_expr(start_expr)? as i64;
        let ExprKind::Binary {
            op: cmp,
            left,
            right: bound_expr,
        } = &condition?.kind
        else {
            return None;
        };
        if !matches!(cmp, BinaryOp::Lt | BinaryOp::Leq)
            || Self::plain_loop_ident(left) != Some(loop_name)
        {
            return None;
        }
        let bound = self.eval_const_expr(bound_expr)? as i64;
        let end = if matches!(cmp, BinaryOp::Lt) {
            bound.checked_sub(1)?
        } else {
            bound
        };
        if end < start {
            return None;
        }
        let [step_expr] = step else { return None };
        let ExprKind::Unary { op, operand } = &step_expr.kind else {
            return None;
        };
        if !matches!(op, UnaryOp::PreIncr | UnaryOp::PostIncr)
            || Self::plain_loop_ident(operand) != Some(loop_name)
        {
            return None;
        }
        let count = u32::try_from(end - start + 1).ok()?;
        if count <= 1 {
            return None;
        }

        let (block_name, stmts): (Option<_>, &[Statement]) = match &body.kind {
            StatementKind::SeqBlock { name, stmts } => (name.clone(), stmts),
            _ => (None, std::slice::from_ref(body)),
        };
        // A blocking assignment, timing control, or call-as-statement could
        // change a copied source between iterations. The target loop is all
        // delay-free NBAs, whose queued updates cannot affect later samples.
        if !stmts.iter().all(|st| {
            matches!(
                &st.kind,
                StatementKind::NonblockingAssign { delay: None, .. }
            )
        }) {
            return None;
        }

        let mut candidates: Vec<(usize, usize, usize, u32)> = Vec::new();
        for (si, st) in stmts.iter().enumerate() {
            let StatementKind::NonblockingAssign {
                lvalue,
                delay: None,
                rvalue,
            } = &st.kind
            else {
                continue;
            };
            let Some((dst_h, dst_idx)) = Self::plain_indexed_signal(lvalue) else {
                continue;
            };
            let Some((src_h, src_idx)) = Self::plain_indexed_signal(rvalue) else {
                continue;
            };
            if Self::plain_loop_ident(dst_idx) != Some(loop_name)
                || Self::plain_loop_ident(src_idx) != Some(loop_name)
            {
                continue;
            }
            if self.lookup_array_name(dst_h).is_some() || self.lookup_array_name(src_h).is_some() {
                continue;
            }
            let Some(dst_dim) = self.packed_outer_dim(dst_h) else {
                continue;
            };
            let Some(src_dim) = self.packed_outer_dim(src_h) else {
                continue;
            };
            let covers = |(l, r): (i64, i64)| {
                start == l.min(r) && end == l.max(r) && count as i64 == (l - r).abs() + 1
            };
            // A whole assignment preserves element identity only when source
            // and destination use the same declared orientation.
            if dst_dim != src_dim || !covers(dst_dim) || !covers(src_dim) {
                continue;
            }
            let Some(dst) = self.lookup_signal_id(dst_h) else {
                continue;
            };
            let Some(src) = self.lookup_signal_id(src_h) else {
                continue;
            };
            let Some(&dw) = self.signal_widths.get(dst) else {
                continue;
            };
            let Some(&sw) = self.signal_widths.get(src) else {
                continue;
            };
            let de = self.infer_lhs_width(lvalue).max(1);
            let se = self.infer_lhs_width(rvalue).max(1);
            if dw != sw
                || de != se
                || de.checked_mul(count) != Some(dw)
                || se.checked_mul(count) != Some(sw)
                || dst == src
            {
                continue;
            }
            candidates.push((si, dst, src, dw));
        }
        if candidates.is_empty() {
            return None;
        }
        let mut unique_dests: HashSet<usize> = HashSet::default();
        if candidates
            .iter()
            .any(|(_, dst, _, _)| !unique_dests.insert(*dst))
        {
            return None;
        }
        // Sampling may move ahead of the residual loop only when no copied
        // source is also written by another hoisted copy.
        let dests: HashSet<usize> = candidates.iter().map(|(_, d, _, _)| *d).collect();
        if candidates.iter().any(|(_, _, s, _)| dests.contains(s)) {
            return None;
        }
        let skipped: HashSet<usize> = candidates.iter().map(|(i, ..)| *i).collect();
        // Preserve last-NBA-wins ordering. A non-identity NBA to a candidate
        // destination may occur before or after the identity copy in the
        // original body; moving every identity copy ahead of the loop would
        // otherwise reverse one of those cases.
        for (i, st) in stmts.iter().enumerate() {
            if skipped.contains(&i) {
                continue;
            }
            let StatementKind::NonblockingAssign { lvalue, .. } = &st.kind else {
                return None;
            };
            let Some(root) = Self::plain_selected_signal_root(lvalue) else {
                return None;
            };
            let Some(id) = self.lookup_signal_id(root) else {
                return None;
            };
            if dests.contains(&id) {
                return None;
            }
        }
        let kept: Vec<Statement> = stmts
            .iter()
            .enumerate()
            .filter(|(i, _)| !skipped.contains(i))
            .map(|(_, st)| st.clone())
            .collect();
        let pruned = if matches!(&body.kind, StatementKind::SeqBlock { .. }) {
            Statement::new(
                StatementKind::SeqBlock {
                    name: block_name,
                    stmts: kept.into(),
                },
                body.span,
            )
        } else {
            Statement::new(StatementKind::Null, body.span)
        };
        let plans = candidates
            .into_iter()
            .map(|(_, d, s, w)| (d, s, w))
            .collect();
        Some((plans, pruned))
    }

    /// §7.6: `dst = src;` or `dst <= src;` between two whole fixed-size 1-D
    /// unpacked arrays of the same shape, lowered to one element copy per
    /// position, the leftmost element of `src` going to the leftmost element
    /// of `dst`. This is exactly the code the element loop
    /// `for (...) dst[i] = src[i];` compiles to, with constant indices. The
    /// whole-array read used to have no compiled form (`ident_lookup`), so
    /// the statement ran on the interpreter on every evaluation (#2461).
    ///
    /// Emits nothing and returns false for any other shape; the caller then
    /// takes its usual path.
    pub(super) fn try_compile_whole_array_copy(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        nba: bool,
    ) -> bool {
        // Class scope resolves bare names to members first; keep that path.
        if self.method_mode || self.free_function_mode {
            return false;
        }
        fn strip(e: &Expression) -> Option<(&Expression, &HierarchicalIdentifier)> {
            let mut e = e;
            while let ExprKind::Paren(i) = &e.kind {
                e = i.as_ref();
            }
            match &e.kind {
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => Some((e, h)),
                _ => None,
            }
        }
        let (Some((de, dh)), Some((se, sh))) = (strip(lvalue), strip(rvalue)) else {
            return false;
        };
        // A block-local array shadows a module array of the same name.
        for h in [dh, sh] {
            if h.root.is_none() && h.path.len() == 1 {
                let bare = h.path[0].name.name.as_str();
                if self.local_var_regs.contains_key(bare)
                    || self.local_var_array.contains_key(bare)
                    || self.local_array_regs.contains_key(bare)
                {
                    return false;
                }
            }
            if self.is_event_ident(h)
                || self.is_assoc_target(h)
                || self.is_multi_dim_array(h)
                || self.arrays_2d_entry(h).is_some()
            {
                return false;
            }
        }
        let (Some(dst), Some(src)) = (self.lookup_array_name(dh), self.lookup_array_name(sh))
        else {
            return false;
        };
        if dst == src || self.is_dynamic_collection(&dst) || self.is_dynamic_collection(&src) {
            return false;
        }
        if self.coll_shapes.is_some_and(|c| c.contains_key(&dst) || c.contains_key(&src)) {
            return false;
        }
        // Dense cells only, same element width, no negative bound (the
        // element instructions read a constant index as unsigned).
        let dense = |name: &str| -> Option<(usize, i64, i64, u32)> {
            let &(first_id, lo, hi) = self.array_first_id?.get(name)?;
            let &(_, _, w) = self.arrays.get(name)?;
            (w > 0 && lo.min(hi) >= 0).then_some((first_id, lo, hi, w))
        };
        let (Some((d_first, d_lo, d_hi, dw)), Some((s_first, s_lo, s_hi, sw))) =
            (dense(&dst), dense(&src))
        else {
            return false;
        };
        let count = (d_hi - d_lo).unsigned_abs() + 1;
        if dw != sw || count != (s_hi - s_lo).unsigned_abs() + 1 || count > 256 {
            return false;
        }
        // §7.2: an array of unpacked structs keeps its values in the member
        // signals; its element cells are placeholders that stay 0.
        let Some(structs) = self.unpacked_structs else {
            return false;
        };
        if structs.contains_key(&d_first)
            || self
                .signal_real
                .is_some_and(|r| r.get(d_first) == Some(&true))
        {
            if let Some(pairs) =
                self.typed_array_pairs(&dst, &src, d_first, s_first, count as usize)
            {
                let mut writes = Vec::new();
                for (target, source, width) in pairs {
                    let r = self.alloc_reg();
                    self.emit(Insn::LoadSignal(r, as_sig_id(source)));
                    writes.push((target, r, width));
                }
                for (id, r, w) in writes {
                    self.emit(if nba {
                        Insn::NbaAssign(as_sig_id(id), r, w)
                    } else {
                        Insn::BlockingAssign(as_sig_id(id), r, w)
                    });
                }
                return true;
            }
        }
        if structs.contains_key(&d_first) || structs.contains_key(&s_first) {
            return false;
        }
        // Other typed cells need a storage-specific copy.
        for (name, lo, first) in [(&dst, d_lo.min(d_hi), d_first), (&src, s_lo.min(s_hi), s_first)] {
            if self
                .string_signals
                .is_some_and(|s| s.contains(&format!("{name}[{lo}]")))
                || self.signal_real.is_some_and(|r| r.get(first).copied().unwrap_or(false))
                || self.signal_widths.get(first).copied() != Some(dw)
            {
                return false;
            }
        }
        // Declared (left, right) of the unpacked dimension gives the
        // element order (§7.6, §7.4.2).
        let lr = |e: &Expression| self.fixed_foreach_dims(e).and_then(|d| d.first().copied());
        let (Some((dl, dr)), Some((sl, sr))) = (lr(de), lr(se)) else {
            return false;
        };
        if (dl - dr).unsigned_abs() + 1 != count || (sl - sr).unsigned_abs() + 1 != count {
            return false;
        }
        let dstep: i64 = if dr >= dl { 1 } else { -1 };
        let sstep: i64 = if sr >= sl { 1 } else { -1 };
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let saved_bail = self.bail_reason;
        for k in 0..count as i64 {
            let si = self.alloc_reg();
            self.emit(Insn::LoadConst(si, Box::new(Value::from_u64((sl + k * sstep) as u64, 64))));
            let Some((sarr, si)) = self.array_operand_index(src.clone(), None, si) else {
                break;
            };
            let v = self.alloc_reg();
            self.emit(Insn::LoadArrayElem(LoadArrayElemData::boxed(v, sarr, si)));
            let di = self.alloc_reg();
            self.emit(Insn::LoadConst(di, Box::new(Value::from_u64((dl + k * dstep) as u64, 64))));
            let Some((darr, di)) = self.array_operand_index(dst.clone(), None, di) else {
                break;
            };
            if nba {
                self.emit(Insn::NbaAssignArray(NbaAssignArrayData::boxed(darr, di, v, dw)));
            } else {
                self.emit(Insn::BlockingAssignArray(BlockingAssignArrayData::boxed(
                    darr, di, v, dw,
                )));
            }
            if k == count as i64 - 1 {
                return true;
            }
        }
        // An operand was refused part way: undo and leave the statement to
        // the caller's path.
        self.truncate_insns(start);
        self.next_reg = start_reg;
        self.bail_reason = saved_bail;
        false
    }

    pub(super) fn plain_loop_ident(expr: &Expression) -> Option<&str> {
        match &expr.kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                Some(h.path[0].name.name.as_str())
            }
            ExprKind::Paren(inner) => Self::plain_loop_ident(inner),
            _ => None,
        }
    }

    fn plain_indexed_signal(expr: &Expression) -> Option<(&HierarchicalIdentifier, &Expression)> {
        let ExprKind::Index { expr: base, index } = &expr.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return None;
        }
        Some((h, index))
    }

    fn plain_selected_signal_root(expr: &Expression) -> Option<&HierarchicalIdentifier> {
        match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|seg| seg.selects.is_empty()) => Some(h),
            ExprKind::Paren(inner) => { Self::plain_selected_signal_root(inner) },
            ExprKind::Index { expr: inner, .. } => { Self::plain_selected_signal_root(inner) },
            ExprKind::RangeSelect(bx_range_select1) => { let inner = &bx_range_select1.expr; Self::plain_selected_signal_root(inner) },
            _ => None,
        }
    }
}

impl BytecodeCompiler<'_> {
    fn typed_array_pairs(
        &self,
        dst: &str,
        src: &str,
        d: usize,
        s: usize,
        n: usize,
    ) -> Option<Vec<(usize, usize, u32)>> {
        use crate::ast::types::DataType;
        let arrays = self.arrays;
        if arrays.get(dst)? != arrays.get(src)?
            || self
                .descending_arrays
                .is_some_and(|a| a.contains(dst) != a.contains(src))
        {
            return None;
        }
        let mut pairs = vec![];
        if let Some(real) = self.signal_real
            && (0..n).all(|i| real.get(d + i) == Some(&true) && real.get(s + i) == Some(&true))
        {
            return Some((0..n).map(|i| (d + i, s + i, 64)).collect());
        }
        let decls = self.var_decl_types?;
        let dt = self.resolved_decl_type(decls.get(dst)?, None);
        let DataType::Struct(su) = dt else {
            return None;
        };
        if !std::ptr::eq(self.resolved_decl_type(decls.get(src)?, None), dt) {
            return None;
        }
        let lo = arrays.get(dst)?.0;
        let end = lo.checked_add(n as i64)?;
        for m in &su.members {
            if !matches!(
                m.data_type,
                DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
            ) {
                return None;
            }
            for decl in &m.declarators {
                if !decl.dimensions.is_empty() {
                    return None;
                }
                for i in lo..end {
                    let key = format!("[{i}].{}", decl.name.name);
                    let d = self.lookup_signal_id_by_name(&format!("{dst}{key}"))?;
                    let s = self.lookup_signal_id_by_name(&format!("{src}{key}"))?;
                    let w = *self.signal_widths.get(d)?;
                    if self.signal_widths.get(s) != Some(&w) {
                        return None;
                    }
                    pairs.push((d, s, w));
                }
            }
        }
        (!pairs.is_empty()).then_some(pairs)
    }
}
