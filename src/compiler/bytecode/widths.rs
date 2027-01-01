//! Expression widths and signedness.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    fn array_root_indexes(expr: &Expression) -> Option<(&HierarchicalIdentifier, usize)> {
        let mut current = expr;
        let mut selects = 0usize;
        loop {
            match &current.kind {
                ExprKind::Index { expr: base, .. } => {
                    selects += 1;
                    current = base;
                }
                ExprKind::Paren(inner) => current = inner,
                ExprKind::Ident(hier) => return Some((hier, selects)),
                _ => return None,
            }
        }
    }

    /// The context width of a continuous assignment's target, or 0 when it
    /// is unknown and the assignment must stay in the interpreter (a
    /// part-select whose bounds do not fold, §11.5.1).
    pub fn infer_lhs_width_pub(&mut self, lhs: &Expression) -> u32 {
        let w = self.infer_lhs_width(lhs);
        if self.lhs_width_unresolved.get() {
            self.bail("lhs_range_unresolved");
            return 0;
        }
        w
    }

    /// True when a target met since the compiler was made had a part-select
    /// whose bounds did not fold (see `infer_lhs_width`).
    pub fn lhs_width_unresolved(&self) -> bool {
        self.lhs_width_unresolved.get()
    }

    pub(super) fn infer_lhs_width(&self, lhs: &Expression) -> u32 {
        if let Some((width, _)) = self.fixed_element(lhs) {
            return width;
        }
        if let ExprKind::Index { expr, .. } = &lhs.kind
            && let Some((_, width)) = self.member_sequence(expr)
        {
            return width;
        }
        if self.method_mode
            && let Some(cell) = self.struct_leaf(lhs)
        {
            return cell.width;
        }
        // §7.4.2: an element of a two-dimensional local bank.
        if !self.local_array_regs.is_empty()
            && let Some((bank, _, _)) = self.local_bank2_elem(lhs)
        {
            return bank.width;
        }
        // §7.4, §7.5: an element of a frame array.
        if let Some(var) = self.frame_array_elem(lhs) {
            return var.width;
        }
        // §7.2.1: a member of a register-backed packed-struct local, formal
        // or return variable (`r.data = v`) is as wide as the member. It is
        // no signal, so the lookups below fell to the 32-bit default and the
        // right-hand side was cut to 32 bits before the member store.
        if let Some((_, m)) = self.formal_struct_member(lhs) {
            return m.width;
        }
        if let Some((.., m, _)) = self.formal_elem_member(lhs) {
            return m.width;
        }
        // §7.4.1: two or more selects into a register-backed packed local
        // (`b[x][y] = v`) pick an element or slice of the local, not a signal.
        if let Some(w) = self.local_packed_chain_width(lhs) {
            return w;
        }
        match &lhs.kind {
            ExprKind::Ident(hier) => {
                // Register-backed locals FIRST — they shadow any same-named
                // signal, and they are absent from every signal table, so the
                // fallthrough guessed 32 bits: a 128-bit local accumulator in
                // an inlined task truncated on every assignment.
                if let Some((_, w)) = self.local_var_reg_of(hier) {
                    if w > 0 {
                        return w;
                    }
                    // §8.4, §23.9: use the handle register's representation
                    // even when a caller has a narrower local of this name.
                    // Keep the context for conditionals with a null arm (§11.4.11).
                    if self.method_handle_names.contains(&Self::hier_raw_name(hier)) {
                        return 32;
                    }
                    // A width-0 STRING local is deliberate: falling through
                    // to the 32-bit default truncated the text to 4 chars.
                    if self
                        .local_var_is_string
                        .contains(&Self::hier_raw_name(hier))
                    {
                        return 0;
                    }
                    // §10.7, §11.8.2: so is a width-0 REAL local (a real
                    // formal or result of a compiled method): its right-hand
                    // side is self-determined and converted on the store;
                    // the 32-bit default rounded `held = j / g` to an
                    // integer.
                    if self.local_var_is_real.contains(&Self::hier_raw_name(hier)) {
                        return 0;
                    }
                }
                // Register-bound LOCAL ARRAY element in Ident-with-select
                // shape (`row[0] = …` inside an inlined body).
                if hier.path.len() == 1 && hier.path[0].selects.len() == 1 {
                    if let Some(ab) = self.local_var_array.get(hier.path[0].name.name.as_str()) {
                        return ab.elem_w;
                    }
                }
                // Step 9e: in method mode, a BARE class member store
                // (`m_address = addr`) must evaluate its RHS self-determined
                // (0), exactly like the interpreter's heap store — the module
                // widths fallback said 32 and truncated
                // uvm_tlm_generic_payload::set_address's 64-bit `bit [63:0]`
                // actual to 32 (20extfunc printed 'h90abcdef). §11.6.1: a
                // field of fixed declared width is the context, as for
                // `this.m = rhs`, so `m = (1 << n) - 1` keeps the carry.
                if self.method_mode
                    && hier.root.is_none()
                    && hier.path.len() == 1
                    && hier.path[0].selects.is_empty()
                {
                    let bare = hier.path[0].name.name.as_str();
                    if !self.local_var_regs.contains_key(bare)
                        && self.bare_member_names.contains(bare)
                    {
                        return self.bare_member_width(hier).unwrap_or(0);
                    }
                    // Step 9g: a bare STATIC-property store evaluates its
                    // RHS self-determined — class_static_set stores the
                    // Value verbatim.
                    if !self.local_var_regs.contains_key(bare)
                        && self.static_member_names.contains(bare)
                    {
                        return 0;
                    }
                    // class-perf P2: a bare STRING member store/read is
                    // self-determined — a nonzero width would Resize and
                    // truncate the text from the front.
                    if !self.local_var_regs.contains_key(bare)
                        && self.string_member_names.contains(bare)
                    {
                        return 0;
                    }
                }
                if let Some(id) = self.lookup_signal_id(hier) {
                    self.signal_widths[id]
                } else if let Some((_, _, mw)) = self.packed_struct_member_target(hier) {
                    mw
                } else if let Some((w, _)) = self.class_member_expr_width_signed(lhs) {
                    w
                } else {
                    let raw = Self::hier_raw_name(hier);
                    self.widths.declared_width(&raw).unwrap_or(32)
                }
            }
            ExprKind::Index { expr, index } => {
                if let ExprKind::Ident(hier) = &expr.kind {
                    // Register-bound LOCAL ARRAY element (inlined pure body):
                    // its declared element width. Missing this returned the
                    // 1-bit default, whose Resize destroyed the value (a REAL
                    // element resized-to-1 collapsed to 1.0).
                    if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
                        if let Some(ab) = self.local_var_array.get(hier.path[0].name.name.as_str())
                        {
                            return ab.elem_w;
                        }
                    }
                    // Register-bank local array element: the declared element
                    // width. Missing this returned the 1-bit default and a
                    // bank store truncated every value to its LSB.
                    if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
                        if let Some(&LocalArrayBank { width: ew, .. }) =
                            self.local_array_regs.get(&hier.path[0].name.name)
                        {
                            return ew;
                        }
                    }
                    // Register-backed PACKED-of-packed local (`u8_vec16_t y`
                    // in an inlined body): `y[i]` selects an ew-bit element,
                    // not one bit. Falling through compiled the RHS at width
                    // 1 and the splice wrote the value's LSB only.
                    if let Some(&ew) = self.local_var_elem.get(&Self::hier_raw_name(hier)) {
                        if ew > 1 {
                            return ew;
                        }
                    }
                    if let Some(name) = self.lookup_array_name(hier) {
                        if let Some(idx) = self.eval_const_bound(index)
                            && let Some(id) =
                                self.lookup_signal_id_by_name(&format!("{name}[{idx}]"))
                            && let Some(&w) = self.signal_widths.get(id)
                            && w > 0
                        {
                            return w;
                        }
                        if let Some((_, _, elem_w)) = self.arrays.get(&name) {
                            return *elem_w;
                        }
                    }
                    let raw = Self::hier_raw_name(hier);
                    if let Some((_, _, elem_w)) = self.arrays.get(&raw) {
                        return *elem_w;
                    }
                    // Packed multi-D vector: element is N bits, not 1.
                    if let Some(elem_w) = self.packed_elem_widths_for(hier).and_then(|m| {
                        self.packed_shape_at(m, &raw)
                            .copied()
                            .or_else(|| hier.path.last().and_then(|s| m.get(s.name.name.as_str()).copied()))
                    }) {
                        if elem_w > 1 {
                            return elem_w;
                        }
                    }
                    // An ASSOCIATIVE array's element: its width lives in its
                    // own map (assoc elements have no signal-table entry, so
                    // `arrays` does not carry them).
                    if let Some(elem_w) = self.assoc_elem_widths.and_then(|m| {
                        m.get(raw.as_str()).copied().or_else(|| {
                            hier.path
                                .last()
                                .and_then(|s| m.get(s.name.name.as_str()).copied())
                        })
                    }) {
                        if elem_w > 0 {
                            return elem_w;
                        }
                    }
                    // Not an array — bit-select on a plain packed signal; width = 1.
                    1
                } else if let Some(w) = self.local_select_elem_width(expr) {
                    // §7.4.1: an element below the outer dimension of a
                    // register-backed packed local (`t3[1][2] = v`).
                    w
                } else if self.plain_unpacked_elem(expr).is_some() {
                    // A bit of one unpacked-array element (`arr[i][j]`): the
                    // context width of its RHS is 1 (§11.6.1), not 32.
                    1
                } else if let Some(w) = self.chained_packed_select_width(lhs) {
                    // `d[i][j] = v` on a multi-D packed vector selects a whole
                    // sub-array (§7.4.1). The 32-bit default below truncated
                    // the RHS of a continuous assign or always_comb write to
                    // a wider element before the store ever saw it.
                    w
                } else {
                    // §7.4.5, §11.6.1: `a[i][j] <= v` on a multidimensional
                    // unpacked array. The 32-bit default below cut the value
                    // before the store, whatever the element's type.
                    self.multi_dim_unpacked_elem_width(lhs).unwrap_or(32)
                }
            }
            ExprKind::RangeSelect(bx_range_select) => {let (base, left, right, kind) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right, &bx_range_select.kind);
                let count = match kind {
                    RangeKind::IndexedUp | RangeKind::IndexedDown => self.eval_const_self(right),
                    RangeKind::Constant => self
                        .eval_const_bound(left)
                        .zip(self.eval_const_bound(right))
                        .map(|(l, r)| {
                            // Signed bounds: `x[4:-1]` is 6 bits wide, not the
                            // u32-wrapped 4294967292 that clamped to the cap.
                            let (hi, lo) = if l >= r { (l, r) } else { (r, l) };
                            (hi - lo + 1).clamp(1, u32::MAX as i64) as u32
                        }),
                };
                match count {
                    // §7.4.3: `count` whole elements of the selected
                    // dimension. Sizing the target by the label count wrote
                    // 6 of the 48 bits of `assign a[0][5:0] = b` on
                    // `logic [3:0][5:0][7:0] a`.
                    // §7.4.1: a register-backed local's own shape first; the
                    // design's tables describe signals.
                    Some(n) => match self
                        .local_select_elem_width(base)
                        .or_else(|| self.part_select_elem(base).map(|(_, ew)| ew))
                    {
                        Some(ew) => n.saturating_mul(ew),
                        None => n,
                    },
                    // §11.5.1, §11.6.1: the bounds are constant expressions
                    // this compiler cannot fold (a size or type cast, a
                    // parameter wider than 64 bits). A 32-bit guess filled
                    // `'1` and cut the right-hand side to 32 bits while the
                    // store wrote the whole range; the statement is refused.
                    None => {
                        self.lhs_width_unresolved.set(true);
                        32
                    }
                }
            }
            ExprKind::Concatenation(parts) => parts.iter().map(|p| self.infer_lhs_width(p)).sum(),
            // §11.6.1: a heap-field store's context is the field's declared
            // width, for every admitted receiver, not just `this`, so
            // `d.f = a + b` keeps the carry. Fields without a fixed integral
            // width (strings, reals, parameter-sized) stay self-determined
            // (0) and StoreClassMember fits them; a guessed 32-bit context
            // truncated strings and wide values.
            ExprKind::MemberAccess(bx_member_access) if self.method_mode => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                // class-perf D.5: a bare unpacked-struct instance-property
                // member store (`p.id = e`) is a struct cell of declared
                // width `w`; sizing the RHS to that width (not the 32-bit
                // fallback) keeps a >32-bit value intact before the cell
                // store's `resize_for_assign(w)`.
                if let ExprKind::Ident(h) = &expr.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                {
                    let p = h.path[0].name.name.as_str();
                    let key = format!("{}.{}", p, member.name);
                    if !self.local_var_regs.contains_key(p)
                        && let Some((w, _)) = self.method_admission.as_ref().and_then(|facts| {
                            facts
                                .instance_struct_cell_widths
                                .get(self.method_class.as_deref().unwrap_or(""))
                                .and_then(|m| m.get(&key))
                                .copied()
                        })
                    {
                        return w;
                    }
                }
                if let Some(plan) = self.vif_read_plan(expr, &member.name) {
                    return plan.width;
                }
                if self.method_handle_chain_ok(expr)
                    && self.method_instance_field_ok(expr, &member.name)
                {
                    self.method_handle_chain_class(expr)
                        .and_then(|class| {
                            self.method_admission
                                .as_ref()?
                                .instance_field_widths
                                .get(&class)?
                                .get(&member.name)
                                .copied()
                        })
                        .or_else(|| self.class_member_expr_width_signed(lhs).map(|(w, _)| w))
                        .unwrap_or(0)
                } else {
                    self.class_member_expr_width_signed(lhs)
                        .map(|(w, _)| w)
                        .unwrap_or_else(|| self.member_signal_width(lhs))
                }
            }
            // §7.2, §7.4.2: a member select through constant element selects
            // (`s.e[1].dw[0].value`) is as wide as its layout entry, which
            // sizes the right-hand side before the compiled store.
            ExprKind::MemberAccess(_bx_member_access1) => { self
                .packed_const_member_path_target(lhs)
                .map(|(_, _, _, _, w)| w)
                .or_else(|| self.packed_elem_member_width(lhs))
                .or_else(|| self.class_member_expr_width_signed(lhs).map(|(w, _)| w))
                .unwrap_or_else(|| self.member_signal_width(lhs)) },
            _ => 32,
        }
    }

    /// §7.2, §23.6, §11.6.1: in a subroutine, a target that `member_signal`
    /// finds is as wide as that signal. Any other gets no guess: 32 bits cut a
    /// wider value, a string and a real before the store saw them, and kept
    /// the carry of a narrower one, so the statement is refused. Other code
    /// names such a signal by a dotted identifier.
    fn member_signal_width(&self, lhs: &Expression) -> u32 {
        if !self.in_subroutine() || self.members_as_int.get() {
            return 32;
        }
        self.member_signal(lhs)
            .and_then(|(id, _)| self.signal_widths.get(id).copied())
            .unwrap_or_else(|| {
                self.lhs_width_unresolved.set(true);
                32
            })
    }

    /// §11.6.1: the width that a store of `rvalue` to `lvalue` has, which is
    /// also the context of `rvalue`.
    ///
    /// It depends on `rvalue` only if `lvalue` names a member that
    /// `member_signal` finds. Such a member has its own width if `rvalue` has
    /// no operator. With one, that context isn't safe while the width or sign
    /// of an operand may be wrong: at more than 32 bits a signed operand can be
    /// extended in an unsigned expression (§11.8.1), and at fewer a shift can
    /// lose bits that it reads. Then the member counts as an `int` in the
    /// context, in the split of a concatenation and in the conversion of a
    /// real, as it did before these members had their own widths.
    pub(super) fn store_width(&mut self, lvalue: &Expression, rvalue: &Expression) -> u32 {
        let as_int = self.names_member_signal(lvalue) && !Self::has_no_operator(rvalue);
        self.members_as_int.set(as_int);
        self.infer_lhs_width(lvalue)
    }

    /// Whether `lhs` is, or has as a part, a member that `member_signal` finds
    /// and that is no string.
    fn names_member_signal(&self, lhs: &Expression) -> bool {
        match &lhs.kind {
            ExprKind::MemberAccess(_) => {
                self.in_subroutine()
                    && self.member_signal(lhs).is_some()
                    && !self.lvalue_is_string_target_static(lhs)
            }
            ExprKind::Concatenation(parts) => parts.iter().any(|p| self.names_member_signal(p)),
            _ => false,
        }
    }

    /// Whether `e` has no operator, also inside casts, braces and arguments.
    /// An index doesn't count: it is computed on its own. A kind of expression
    /// that isn't listed here counts as an operator, and so does an assignment
    /// used as a value (`a = (b = c)`, §11.4.1).
    fn has_no_operator(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::TypeLiteral(_)
            | ExprKind::Ident(_)
            | ExprKind::This => true,
            ExprKind::Paren(x) | ExprKind::Index { expr: x, .. } => Self::has_no_operator(x),
            ExprKind::MemberAccess(m) => Self::has_no_operator(&m.expr),
            ExprKind::TypedPattern { pattern, .. } => Self::has_no_operator(pattern),
            ExprKind::RangeSelect(r) => Self::has_no_operator(&r.expr),
            ExprKind::Concatenation(parts) => parts.iter().all(Self::has_no_operator),
            ExprKind::Replication(r) => r.exprs.iter().all(Self::has_no_operator),
            ExprKind::AssignmentPattern(items) => {
                items.iter().all(|i| Self::has_no_operator(i.expr()))
            }
            ExprKind::SystemCall(c) => c.args.iter().all(Self::has_no_operator),
            ExprKind::Call(c) => c.args.iter().all(Self::has_no_operator),
            _ => false,
        }
    }

    /// §7.2.1, §10.7: the width of a member of a packed-struct ELEMENT
    /// selected with any index (`arr[k].m`, `q[i].hdr.len`): the layout entry
    /// of the member path in the element type. Without it such a target
    /// sized its right-hand side at 32 bits, and a wider member lost its
    /// upper bits (`arr[k].addr = 64'h1234_5678_9abc_def0` stored
    /// `'h9abcdef0`).
    fn packed_elem_member_width(&self, lhs: &Expression) -> Option<u32> {
        let mut path: Vec<&str> = Vec::new();
        let mut cur = lhs;
        while let ExprKind::MemberAccess(bx_member_access2) = &cur.kind {let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member);
            path.push(member.name.as_str());
            cur = expr;
        }
        if !matches!(cur.kind, ExprKind::Index { .. }) {
            return None;
        }
        while let ExprKind::Index { expr, .. } = &cur.kind {
            cur = expr;
        }
        let ExprKind::Ident(hier) = &cur.kind else {
            return None;
        };
        path.reverse();
        let (_, layout) = self.packed_struct_layout_for_hier(hier)?;
        layout
            .get(&path.join("."))
            .map(|f| f.width)
            .filter(|&w| w > 0)
    }

    /// LRM §11.6.1 SELF-determined width — max-of-operands with NO carry
    /// headroom (expr_max_width deliberately over-reports so temporaries
    /// never truncate; a shift/divide OPERAND must take the LRM width or the
    /// dropped carry returns: `(a<<4)>>2` at 8 bits read 0x8c for 0x0c).
    pub(crate) fn lrm_self_width(&mut self, e: &Expression) -> u32 {
        if let Some((width, _)) = self.fixed_element(e) {
            return width;
        }
        if let ExprKind::MemberAccess(member) = &e.kind
            && let ExprKind::Ident(base) = &member.expr.kind
            && base.path.len() == 1 && base.path[0].selects.is_empty()
            && !self.local_var_regs.contains_key(&base.path[0].name.name)
            && let Some(id) = self.lookup_signal_id_by_name(
                &format!("{}.{}", base.path[0].name.name, member.member.name))
        {
            return self.signal_widths[id];
        }
        super::elaborate::expression_self_width(e, self)
    }

    /// Static signedness of an expression operand (§11.8.1), where knowable.
    /// `Some(false)` is the only answer that changes codegen (it forces a
    /// zero-extending widen); anything uncertain returns `None` and keeps the
    /// historical sign-by-value-flag behavior.
    /// True when compiling `e` provably leaves an UNSIGNED value in its
    /// register at RUNTIME — stronger than §11.8.1's static judgment, which
    /// says what the flag SHOULD be, not what the exec arms produce. The
    /// §11.8.1 sites scrub such an operand with `ClearSigned`; when this
    /// returns true that scrub is a no-op and is elided (16.5% of executed
    /// insns on a comb-dense fabric were these scrubs).
    ///
    /// Proof obligations, per accepted shape:
    /// - bit/part select of a plain signal: `Value::bit_select` /
    ///   `range_select` construct `is_signed: false` on every path (fast,
    ///   slow, zext, Wide→Wide — verified in value.rs).
    /// - plain load of an unsigned signal: `LoadSignal` copies the table
    ///   Value, and every table write path re-stamps `is_signed` from
    ///   `signal_signed` before committing.
    /// Idents that name params (compiled as `LoadConst` of the param value)
    /// or arrays (element values keep their own flag) are REJECTED, as is
    /// everything this fn doesn't recognise — a false `false` only keeps a
    /// redundant scrub.
    pub(super) fn operand_scrub_is_noop(&self, e: &Expression) -> bool {
        let plain_unsigned_signal = |h: &crate::ast::expr::HierarchicalIdentifier| -> bool {
            if !h.path.iter().all(|s| s.selects.is_empty()) {
                return false;
            }
            let name = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
            if self.arrays.contains_key(name)
                || self.multi_dim_arrays.is_some_and(|m| m.contains(name))
                || self.assoc_arrays.is_some_and(|m| m.contains_key(name))
            {
                return false;
            }
            if self.lookup_param_value(h).is_some() {
                return false;
            }
            self.lookup_signal_id(h)
                .is_some_and(|id| !self.signal_signed[id])
        };
        // Root of a select/member chain. A select is compiled as a
        // value-select (unsigned result) UNLESS the chain roots in a
        // CONTAINER name — array / assoc / multi-dim — whose element LOAD
        // copies the stored element's own flag. A non-ident root (concat,
        // binary result, call, …) always selects a plain register value.
        fn chain_root(e: &Expression) -> Option<&crate::ast::expr::HierarchicalIdentifier> {
            match &e.kind {
                ExprKind::Paren(inner) => chain_root(inner),
                ExprKind::Index { expr, .. } => { chain_root(expr) },
            ExprKind::RangeSelect(bx_range_select1) => { let expr = &bx_range_select1.expr; chain_root(expr) },
            ExprKind::MemberAccess(bx_member_access3) => { let expr = &bx_member_access3.expr; chain_root(expr) },
                ExprKind::Ident(h) => Some(h),
                _ => None,
            }
        }
        let root_is_container = |e: &Expression| -> bool {
            match chain_root(e) {
                None => false,
                Some(h) => {
                    let name = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                    // Path-segment selects mean the flattened key differs
                    // from `name` — refuse rather than mis-key the check.
                    !h.path.iter().all(|s| s.selects.is_empty())
                        || self.arrays.contains_key(name)
                        || self.multi_dim_arrays.is_some_and(|m| m.contains(name))
                        || self.assoc_arrays.is_some_and(|m| m.contains_key(name))
                        || self.string_signals.is_some_and(|m| m.contains(name))
                }
            }
        };
        match &e.kind {
            ExprKind::Paren(inner) => self.operand_scrub_is_noop(inner),
            ExprKind::Index { expr, .. } => {
                // Selects are unsigned on every exec path (bit_select /
                // range_select construct is_signed:false) — regardless of
                // the base's own flag — unless the "select" is really a
                // container-element load.
                !root_is_container(expr)
                    && !(self.method_mode && self.member_coll_elem_target(expr).is_some())
             },
            ExprKind::RangeSelect(bx_range_select2) => {let expr = &bx_range_select2.expr;
                // Selects are unsigned on every exec path (bit_select /
                // range_select construct is_signed:false) — regardless of
                // the base's own flag — unless the "select" is really a
                // container-element load.
                !root_is_container(expr)
                    && !(self.method_mode && self.member_coll_elem_target(expr).is_some())
             }
            ExprKind::Ident(h) => plain_unsigned_signal(h),
            _ => false,
        }
    }

    pub(crate) fn expr_signedness(&mut self, e: &Expression) -> Option<bool> {
        super::elaborate::expression_signedness(e, self)
    }

    /// The leaf part of §11.8.1 signedness: everything `expr_signedness`
    /// resolved from a declared name/member/call/index/number, which the
    /// shared operator-shape oracle recurses into here (operator shapes are
    /// consumed by the oracle itself and never reach this match).
    pub(super) fn expr_leaf_signedness(&mut self, e: &Expression) -> Option<bool> {
        if let Some((_, signed)) = self.fixed_element(e) {
            return Some(signed);
        }
        if !self.local_array_regs.is_empty()
            && let Some((bank, _, _)) = self.local_bank2_elem(e)
        {
            return bank.signed;
        }
        if let Some(var) = self.frame_array_elem(e) {
            return var.signed;
        }
        if let Some((_, m)) = self.formal_struct_member(e) {
            return Some(m.signed);
        }
        if let Some((.., m, _)) = self.formal_elem_member(e) {
            return Some(m.signed);
        }
        if self.formal_member_chain(e).is_some() {
            return Some(false);
        }
        match &e.kind {
            ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {  signed, ..  } = &**bx_number else { unreachable!() }; Some(*signed) },
            ExprKind::Number(bx_number1) if matches!(&**bx_number1, NumberLiteral::UnbasedUnsized(_)) => Some(false),
            // §20/§21: an `int`/`integer`-valued system function is SIGNED
            // (`$countones(x) - 8 < 0` is a signed compare); `bit`, `time`
            // and the unsigned-int ones are not; `$past`/`$sampled` carry
            // their operand's signedness.
            ExprKind::SystemCall(bx_system_call)
                if matches!(bx_system_call.name.as_str(), "$past" | "$sampled") =>
            {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                args.first().and_then(|a| self.expr_signedness(a))
            }
            ExprKind::SystemCall(bx_system_call1) if system_function_result(&bx_system_call1.name).is_some() => {let name = &bx_system_call1.name;
                system_function_result(name).map(|(_, signed)| signed)
            }
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                // A register-backed local of a known integral type carries its
                // declared signedness (`emit_local_fit` stamps it on every
                // write); an untyped one stays unknown.
                if let Some((reg, _)) = self.local_var_reg_of(h) {
                    return match self.local_kinds.get(&reg) {
                        Some(LocalKind::Int { signed, .. }) => Some(*signed),
                        _ => None,
                    };
                }
                // A bare instance member of the method's class.
                if self.bare_member_width(h).is_some() {
                    let class = self.method_class.as_deref()?;
                    return Some(self.class_field_signed(class, &h.path[0].name.name));
                }
                self.named_operand_signedness(h)
            }
            // §11.8.1: a package parameter (`pkg::P`), an interface variable
            // (`i0.u`), a hierarchical reference (`lf.u`) or a flattened
            // unpacked-structure member (`unp.u`) has its declared type's
            // signedness, so an unsigned one makes the expression unsigned.
            ExprKind::Ident(h)
                if h.path.len() > 1 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let name = Self::hier_raw_name(h);
                if let Some(&known) = self.dotted_ident_sign.get(&name) {
                    return known;
                }
                let sign = if self.lookup_signal_id(h).is_none()
                    && let Some((key, member)) = self.packed_member_of_hier(h)
                {
                    // §7.2.1: a packed-structure member has its declared type.
                    self.packed_member_signed(&key, &member)
                } else if self.lookup_signal_id(h).is_none()
                    && let Some((base, member)) = name.rsplit_once('.')
                    && let Some(signed) = self.packed_member_signed(base, member)
                {
                    // The layout map above omits mixed 2-state/4-state structs,
                    // so resolve a flattened member's declared sign directly.
                    Some(signed)
                } else if self.lookup_signal_id(h).is_none()
                    && let Some((_, signed)) = self.class_member_expr_width_signed(e)
                {
                    Some(signed)
                } else {
                    self.named_operand_signedness(h)
                };
                self.dotted_ident_sign.insert(name, sign);
                sign
            }
            // §11.5, §13.4.1: a function call has its return type's sign.
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                if let Some((_, signed)) = self
                    .coll_count_return_type(func, args)
                    .or_else(|| self.class_method_return_type(func))
                {
                    return Some(signed);
                }
                let ExprKind::Ident(h) = &func.kind else {
                    return None;
                };
                if h.root.is_some() {
                    return None;
                }
                // §26.3: `P::name` resolves as the inliner resolves it.
                let name = self.resolve_sra_callee(func)?;
                let fd = self.functions.and_then(|f| f.get(&name))?;
                self.decl_signedness(&fd.return_type, Some(name.as_str()))
            }
            ExprKind::MemberAccess(bx_member_access4) if self.method_mode => {let (base, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                if let Some(v) = self.member_constant(e) {
                    return Some(v.is_signed);
                }
                if let Some(plan) = self.vif_read_plan(base, &member.name) {
                    return Some(plan.signed);
                }
                if self.handle_member_width(base, &member.name).is_none() {
                    // Not an admitted handle member: check module/free-fn class
                    // member or packed member read.
                    return self
                        .class_member_expr_width_signed(e)
                        .map(|(_, signed)| signed)
                        .or_else(|| self.packed_member_read_signed(e))
                        .or_else(|| self.member_signal(e).and_then(|(id, _)| self.signal_signed.get(id).copied()));
                }
                let class = self.method_handle_chain_class(base)?;
                Some(self.class_field_signed(&class, &member.name))
            }
            ExprKind::MemberAccess(_) => self
                .class_member_expr_width_signed(e)
                .map(|(_, signed)| signed)
                .or_else(|| self.packed_member_read_signed(e))
                .or_else(|| self.member_signal(e).and_then(|(id, _)| self.signal_signed.get(id).copied())),
            // Part-selects, concatenations and replications are UNSIGNED
            // regardless of their operands (§11.8.1).
            ExprKind::Index { .. } if self.packed_named_select_signed(e) => Some(true),
            ExprKind::Index { expr, .. } => {
                // Index expressions do not affect the declared element sign.
                if let ExprKind::Index {expr: base, index} = &e.kind
                    && let Some((h, indices)) = self.flatten_index_chain_exprs(base, index)
                    && indices.len() >= 2
                    && let Some((key, ((lo, _), (col, _), _))) = self.arrays_2d_entry(h)
                {
                    if indices.len() > 2 { return Some(false); }
                    let first = self.array_nd_first_id.and_then(|m| m.get(key.as_str()).map(|x| x.0))
                        .or_else(|| self.signal_name_to_id.get(format!("{key}[{lo}][{col}]").as_str()).copied())?;
                    return Some(self.array_elem_signed(&key, first));
                }
                // §7.4.1, §11.8.1: a select of a member reached through
                // member selects (`a.R[k].d[2]`, `a.R[k].ts[1]`), as its read
                // stamps it.
                if let Some(signed) = self.member_select_signed(e) {
                    return Some(signed);
                }
                // §11.8.1: a select inside an element of a one-dimensional
                // unpacked array (`q[i][3]`) is unsigned, whatever the
                // element's sign: `q[i] + q[i][3]` of `logic signed [15:0]
                // q [4]` sign-extended `q[i]`.
                if let ExprKind::Index { expr: arr, .. } = &expr.kind
                    && let ExprKind::Ident(h) = &arr.kind
                    && self.lookup_array_name(h).is_some()
                    && !self.is_multi_dim_array(h)
                {
                    return Some(false);
                }
                // §7.4: an unpacked element retains its declared type; only
                // a packed bit-select is necessarily unsigned (§11.8.1). A
                // block-local bank's element too: without its sign an
                // `int unsigned` element left `a[1] + c[0]` signed.
                if let ExprKind::Ident(h) = &expr.kind
                    && let Some(signed) = self
                        .local_var_array
                        .get(&Self::hier_raw_name(h))
                        .and_then(|ab| ab.elem_signed)
                {
                    return Some(signed);
                }
                if let ExprKind::Ident(h) = &expr.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && let Some(signed) = self
                        .local_array_regs
                        .get(h.path[0].name.name.as_str())
                        .and_then(|bank| bank.signed)
                {
                    return Some(signed);
                }
                if let ExprKind::Ident(h) = &expr.kind
                    && let Some((_, signed)) = self.local_coll_elem_of(h)
                {
                    return signed;
                }
                if let Some((root, selects)) = Self::array_root_indexes(e) {
                    let dims = self.unpacked_dim_count(root);
                    if dims > 0 {
                        let raw = Self::hier_raw_name(root);
                        if selects > dims {
                            return Some(false);
                        }
                        if selects == dims {
                            let first = self
                                .array_first_id
                                .and_then(|m| m.get(raw.as_str()))
                                .map(|entry| entry.0)
                                .or_else(|| {
                                    self.array_nd_first_id
                                        .and_then(|m| m.get(raw.as_str()))
                                        .map(|entry| entry.0)
                                });
                            if let Some(first) = first {
                                return Some(self.array_elem_signed(&raw, first));
                            }
                        }
                    }
                }
                if let Some(id) = self.const_multi_dim_array_elem_signal_id(e) {
                    return self.signal_signed.get(id).copied();
                }
                if let ExprKind::Ident(h) = &expr.kind
                    && let Some(name) = self.lookup_array_name(h)
                {
                    let first = self.array_first_id?.get(name.as_str())?.0;
                    return self.signal_signed.get(first).copied();
                }
                // A class member collection element (`d[0]` of `int d[]`)
                // has the element type's sign (§7.4).
                if self.method_mode
                    && let Some((coll, _, recv)) = self.member_coll_elem_target(expr)
                {
                    let class = self.coll_owner_class(recv.as_ref())?;
                    let colls = self.method_admission.as_ref()?.instance_colls.get(&class)?;
                    return if colls.signed_elems.contains(&coll) {
                        Some(true)
                    } else if colls.unsigned_elems.contains(&coll) {
                        Some(false)
                    } else {
                        None
                    };
                }
                self.operand_scrub_is_noop(e).then_some(false)
            }
            ExprKind::SystemCall(bx_system_call2) => { let (name, args) = (&bx_system_call2.name, &bx_system_call2.args); match name.as_str() {
                // §6.24.1: a SIZE cast preserves the operand's signedness.
                "$__xz_size_cast" => args.get(1).and_then(|a| self.expr_signedness(a)),
                // §6.24.1: a cast to an integral type (`shortint'(x)`,
                // `time'(x)`) has that type's sign.
                "$__xz_type_cast" => Self::integral_cast_type(args)
                    .map(crate::compiler::elaborate::is_type_signed),
                // §6.24.1: a type cast (`u8_t'(x)`) has the type's sign; a
                // size cast through a parameter (`N'(x)`) keeps the operand's.
                "$__xz_named_cast" => {
                    let key = self.named_cast_key(args.first()?)?;
                    if let Some(&(_, signed)) = self.cast_widths.and_then(|m| m.get(&key)) {
                        Some(signed)
                    } else if self.params.is_some_and(|p| p.contains_key(&key)) {
                        args.get(1).and_then(|a| self.expr_signedness(a))
                    } else {
                        None
                    }
                }
                // `$signed`/`$unsigned` and the pure operator shapes are
                // handled by the shared oracle; any other system function is
                // unsigned or unknown.
                _ => None,
            } },
            // §11.4.13: a set membership is a 1-bit unsigned result, as an
            // equality is, whatever the signedness of its operands.
            ExprKind::Inside(_) => Some(false),
            // §11.4.14, §11.8.1: a streaming concatenation is unsigned, as
            // any concatenation is.
            ExprKind::StreamOp(_) => Some(false),
            _ => None,
        }
    }

    /// §7.2.1, §11.8.1: the sign of a packed member read (`a[0].f`,
    /// `a.R[k].sd`): its declared type's, from the structure layout of the
    /// name the container is an element of, or else from the declared-type
    /// walk. None when neither resolves it. The compiled read
    /// stamps the sign this gives, so a mixed expression sees the same sign
    /// at compile time as the value carries at run time.
    pub(super) fn packed_member_read_signed(&mut self, e: &Expression) -> Option<bool> {
        let ExprKind::MemberAccess(m) = &e.kind else {
            return None;
        };
        if let Some(hier) = Self::member_base_name(&m.expr)
            && let Some((key, layout)) = self.packed_struct_layout_for_hier(hier)
            && layout.get(&m.member.name).is_some()
            && let Some(signed) = self
                .packed_member_signed(&key, &m.member.name)
                .or_else(|| self.packed_member_signed(&Self::hier_raw_name(hier), &m.member.name))
        {
            return Some(signed);
        }
        self.member_chain_signed(e)
    }

    /// The name a member's container is an element of (`a` of `a[0]`, or
    /// of `a` itself), or None when the container is a member (`a.R[k]`).
    pub(super) fn member_base_name(base: &Expression) -> Option<&HierarchicalIdentifier> {
        let mut root = base;
        while let ExprKind::Index { expr, .. } | ExprKind::Paren(expr) = &root.kind {
            root = &**expr;
        }
        match &root.kind {
            ExprKind::Ident(h) => Some(h),
            _ => None,
        }
    }

    /// §11.8.1: the signedness of a named operand with no select: a signal
    /// (module variable, interface variable, hierarchical reference or a
    /// flattened unpacked member) has its declared sign, a parameter its
    /// value's (§6.20.2). Unknown when the name resolves to neither.
    fn named_operand_signedness(&self, h: &HierarchicalIdentifier) -> Option<bool> {
        if let Some(id) = self.lookup_signal_id(h) {
            return self.signal_signed.get(id).copied();
        }
        self.lookup_param_value(h)
            .filter(|v| !v.is_real)
            .map(|v| v.is_signed)
    }

    /// §7.4, §6.19: the sign of an unpacked array's element type: an
    /// integral type's (`decl_signedness`), with an enum's taken from its
    /// base type through any typedef (`typedef byte sb_t; typedef enum sb_t
    /// {..}`).
    pub(super) fn elem_type_signedness(
        &self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
    ) -> Option<bool> {
        if let crate::ast::types::DataType::Enum(e) = self.resolved_decl_type(dt, scope) {
            // §7.4.1: a packed array of enums is unsigned as a whole.
            if !e.dimensions.is_empty() {
                return Some(false);
            }
            // §6.19: the default base type is `int`.
            return match e.base_type.as_deref() {
                Some(base) => self.decl_signedness(base, scope),
                None => Some(true),
            };
        }
        self.decl_signedness(dt, scope)
    }

    /// §6.11.3: the signedness a declared integral type gives its values;
    /// None for a real, string or unresolved type.
    pub(super) fn decl_signedness(
        &self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
    ) -> Option<bool> {
        use crate::ast::types::DataType as D;
        let resolved = self.resolved_decl_type(dt, scope);
        match resolved {
            D::IntegerAtom { .. } | D::IntegerVector { .. } | D::Enum(_) | D::Implicit { .. } => {
                Some(crate::compiler::elaborate::is_type_signed(resolved))
            }
            D::Struct(su) if su.packed => {
                Some(crate::compiler::elaborate::is_type_signed(resolved))
            }
            _ => None,
        }
    }

    /// Self-determined width of a system function's RESULT (IEEE 1800-2017
    /// §20/§21) — see `system_function_result`; `$signed`/`$unsigned`/
    /// `$past`/`$sampled` carry their argument's width. Real- and
    /// string-valued functions report None (no integral width to contribute
    /// to a context).
    fn system_function_width(&self, name: &str, args: &[Expression]) -> Option<u32> {
        if system_function_carries_arg(name) {
            return args.first().map(|a| self.expr_max_width(a));
        }
        system_function_result(name).map(|(w, _)| w)
    }

    /// The register of a bare string local (`s`, not `s[i]` or a member).
    pub(super) fn string_local_reg(&self, e: &Expression) -> Option<RegId> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let name = h.path[0].name.name.as_str();
        if !self.local_var_is_string.contains(name) {
            return None;
        }
        self.local_var_regs.get(name).map(|&(r, _)| r)
    }

    /// Method mode: the declared width of the bare instance member `hier`
    /// names (not a local or formal), when it is a fixed-width integral.
    pub(super) fn bare_member_width(&self, hier: &HierarchicalIdentifier) -> Option<u32> {
        if !self.method_mode
            || hier.root.is_some()
            || hier.path.len() != 1
            || !hier.path[0].selects.is_empty()
        {
            return None;
        }
        let name = hier.path[0].name.name.as_str();
        if self.local_var_regs.contains_key(name) || !self.bare_member_names.contains(name) {
            return None;
        }
        self.this_field_widths
            .get(name)
            .copied()
            .or_else(|| self.class_field_width(self.method_class.as_deref()?, name))
    }

    /// Method mode: the declared width of `base.member` through an admitted
    /// handle chain, when it is a fixed-width integral.
    fn handle_member_width(&self, base: &Expression, member: &str) -> Option<u32> {
        if let Some(plan) = self.vif_read_plan(base, member) {
            return Some(plan.width);
        }
        if !self.method_handle_chain_ok(base) || !self.method_instance_field_ok(base, member) {
            return None;
        }
        if matches!(base.kind, ExprKind::This)
            && let Some(&w) = self.this_field_widths.get(member)
        {
            return Some(w);
        }
        self.class_field_width(&self.method_handle_chain_class(base)?, member)
    }

    fn class_field_signed(&self, class: &str, field: &str) -> bool {
        (self.method_class.as_deref() == Some(class) && self.this_field_signed.contains(field))
            || self.method_admission.as_ref().is_some_and(|admission| {
                admission
                    .instance_field_signed
                    .get(class)
                    .is_some_and(|fields| fields.contains(field))
            })
    }

    fn class_field_width(&self, class: &str, field: &str) -> Option<u32> {
        self.method_admission
            .as_ref()?
            .instance_field_widths
            .get(class)?
            .get(field)
            .copied()
    }

    fn var_class_name(&self, name: &str) -> Option<String> {
        use crate::ast::types::DataType;
        let classes = self.classes?;
        if classes.is_empty() {
            return None;
        }
        let resolve_class_dt = |dt: &DataType, scope: Option<&str>| -> Option<String> {
            let DataType::TypeReference { name: ty, .. } = self.resolved_decl_type(dt, scope)
            else {
                return None;
            };
            let qual = ty.qualified();
            if classes.contains_key(&qual) {
                return Some(qual);
            }
            let bare = &ty.name.name;
            classes.contains_key(bare).then(|| bare.clone())
        };
        if self.method_mode {
            if name == "this" {
                return self.method_class.clone();
            }
            if let Some(cls) = self.method_handle_local_types.get(name) {
                return Some(cls.clone());
            }
            if self.local_var_regs.contains_key(name) {
                if let Some(ports) = self.method_formal_types
                    && let Some(port) = ports.iter().find(|p| p.name.name == name)
                {
                    return resolve_class_dt(&port.data_type, self.method_class.as_deref());
                }
                return None;
            }
            if self.bare_member_names.contains(name)
                && let Some(cls) = self.method_class.as_deref()
                && let Some((_, dt)) = self.class_field_decl(cls, name)
                && let Some(field_cls) = resolve_class_dt(dt, Some(cls))
            {
                return Some(field_cls);
            }
        }
        let types = self.var_decl_types?;
        let lookup = |key: &str| {
            let dt = types.get(key)?;
            let scope = key.rsplit_once('.').map(|(s, _)| s);
            resolve_class_dt(dt, scope)
        };
        if let Some(scope) = self.scope_hint.as_deref()
            && let Some(found) = super::with_dotted(scope, name, lookup)
        {
            return Some(found);
        }
        lookup(name).or_else(|| {
            let top = self.top_module_name.as_deref()?;
            let bare = name.strip_prefix(top)?.strip_prefix('.')?;
            lookup(bare)
        })
    }

    fn class_field_decl<'b>(
        &'b self,
        class: &str,
        field: &str,
    ) -> Option<(
        &'b crate::compiler::elaborate::ElaboratedClass,
        &'b crate::ast::types::DataType,
    )> {
        let classes = self.classes?;
        let mut cur = Some(class);
        for _ in 0..64 {
            let cd = classes.get(cur?)?;
            if cd.properties.contains_key(field) {
                let dt = cd.property_types.get(field)?;
                return Some((cd, dt));
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    fn class_dt_has_unresolved_param_dims(
        &self,
        cd: &crate::compiler::elaborate::ElaboratedClass,
        dt: &crate::ast::types::DataType,
    ) -> bool {
        use crate::ast::types::{DataType, PackedDimension};
        if cd.param_order.is_empty() && cd.type_param_names.is_empty() {
            return false;
        }
        match dt {
            DataType::TypeReference { name, .. } => {
                !name.has_scope() && cd.type_param_names.contains(&name.name.name)
            }
            DataType::IntegerVector { dimensions, .. } | DataType::Implicit { dimensions, .. } => {
                dimensions.iter().any(|d| match d {
                    PackedDimension::Range { left, right, .. } => {
                        crate::compiler::elaborate::const_eval_i64_with_params(left, self.params)
                            .is_none()
                            || crate::compiler::elaborate::const_eval_i64_with_params(
                                right,
                                self.params,
                            )
                            .is_none()
                    }
                    PackedDimension::Unsized(_) => true,
                })
            }
            _ => false,
        }
    }

    fn resolve_class_member_width_signed(
        &self,
        class: &str,
        path: &[&str],
    ) -> Option<(u32, bool)> {
        use crate::ast::types::DataType;
        let classes = self.classes?;
        let (&first, rest) = path.split_first()?;
        let (cd, mut dt) = self.class_field_decl(class, first)?;
        if cd.array_properties.contains_key(first)
            || cd.array_nd_properties.contains_key(first)
            || cd.queue_properties.contains_key(first)
            || cd.assoc_properties.contains_key(first)
            || cd.string_properties.contains(first)
        {
            return None;
        }
        if rest.is_empty() {
            let sig = cd.properties.get(first)?;
            if sig.is_real || self.class_dt_has_unresolved_param_dims(cd, dt) {
                return None;
            }
            let signed = self.decl_signedness(dt, None)?;
            let w = self.decl_width_in(dt, None);
            let w = if w > 0 { w } else { sig.width };
            return (w > 0).then_some((w, signed));
        }
        for (idx, &seg) in rest.iter().enumerate() {
            let resolved = self.resolved_decl_type(dt, None);
            if let DataType::TypeReference { name: ty, .. } = resolved {
                let next_cls = if classes.contains_key(&ty.qualified()) {
                    Some(ty.qualified())
                } else if classes.contains_key(&ty.name.name) {
                    Some(ty.name.name.clone())
                } else {
                    None
                };
                if let Some(next_cls) = next_cls {
                    return self.resolve_class_member_width_signed(&next_cls, &rest[idx..]);
                }
            }
            let DataType::Struct(su) = resolved else {
                return None;
            };
            let m = su.members.iter().find(|m| {
                m.declarators
                    .iter()
                    .any(|d| d.name.name == seg && d.dimensions.is_empty())
            })?;
            dt = &m.data_type;
        }
        let signed = self.decl_signedness(dt, None)?;
        let w = self.decl_width_in(dt, None);
        (w > 0).then_some((w, signed))
    }

    /// §11.6.1, §11.8.1: declared bit width and signedness of a class-property
    /// or struct-member-of-class-property operand (`o.addr`, `o.u`, `o.s.f`),
    /// usable both in and outside `method_mode` (e.g. `always` blocks and free
    /// functions).
    pub(super) fn class_member_expr_width_signed(
        &self,
        expr: &Expression,
    ) -> Option<(u32, bool)> {
        if self.classes.is_none_or(|c| c.is_empty()) {
            return None;
        }
        let mut members: Vec<&str> = Vec::new();
        let mut cur = expr;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(ma) => {
                    members.push(ma.member.name.as_str());
                    cur = &ma.expr;
                }
                ExprKind::Paren(inner) => cur = inner,
                _ => break,
            }
        }
        match &cur.kind {
            ExprKind::This if self.method_mode && !members.is_empty() => {
                members.reverse();
                let cls = self.method_class.as_deref()?;
                self.resolve_class_member_width_signed(cls, &members)
            }
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let mut segs: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                segs.extend(members.into_iter().rev());
                if segs.len() < 2 {
                    return None;
                }
                if let Some(cls) = self.var_class_name(segs[0]) {
                    return self.resolve_class_member_width_signed(&cls, &segs[1..]);
                }
                if self.method_mode
                    && !self.local_var_regs.contains_key(segs[0])
                    && self.bare_member_names.contains(segs[0])
                    && let Some(cls) = self.method_class.as_deref()
                {
                    return self.resolve_class_member_width_signed(cls, &segs);
                }
                None
            }
            _ => {
                if !self.method_mode || members.is_empty() {
                    return None;
                }
                let cls = self
                    .method_handle_chain_class(cur)
                    .filter(|c| c != UNTYPED)?;
                members.reverse();
                self.resolve_class_member_width_signed(&cls, &members)
            }
        }
    }

    fn class_method_return_type(&self, func: &Expression) -> Option<(u32, bool)> {
        if !self.method_mode {
            return None;
        }
        let admission = self.method_admission.as_ref()?;
        match &func.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && self.class_method_names.contains(h.path[0].name.name.as_str()) =>
            {
                let class = self.method_class.as_ref()?;
                let base = class.split('#').next().unwrap_or(class.as_str());
                admission
                    .method_return_types
                    .get(&(class.clone(), h.path[0].name.name.clone()))
                    .or_else(|| {
                        admission
                            .method_return_types
                            .get(&(base.to_string(), h.path[0].name.name.clone()))
                    })
                    .copied()
            }
            ExprKind::MemberAccess(bx_member_access6) => {let (base, member) = (&bx_member_access6.expr, &bx_member_access6.member);
                let class = if matches!(&base.kind, ExprKind::Ident(h)
                    if h.path.len() == 1
                        && h.path[0].selects.is_empty()
                        && h.path[0].name.name == "super")
                {
                    self.method_class_parent.clone()?
                } else {
                    self.method_handle_chain_class(base)?
                };
                let base_cls = class.split('#').next().unwrap_or(class.as_str());
                admission
                    .method_return_types
                    .get(&(class.clone(), member.name.clone()))
                    .or_else(|| {
                        admission
                            .method_return_types
                            .get(&(base_cls.to_string(), member.name.clone()))
                    })
                    .copied()
            }
            _ => None,
        }
    }

    /// §6.24.1 / §11.6.1: a cast is self-determined at its target width.
    /// That width is what a parent `+` or `>` must see —
    /// `((9)'(cnt) + step) > 8'hff` adds at 9 bits, so 255+1 saturates
    /// instead of wrapping. The system-call fallback reported 0, the sum
    /// stayed 8 bits, and the compare saw 0. A named target (`W'(x)`,
    /// `(W)'(x)`) contributes the parameter value or the typedef width.
    fn cast_self_width(&self, name: &str, args: &[Expression]) -> Option<u32> {
        let literal = args.first().and_then(|a| self.literal_cast_size(a));
        match name {
            "$__xz_size_cast" => literal.or_else(|| {
                args.first()
                    .and_then(|a| self.eval_const_self(a))
                    .map(|n| n.max(1))
            }),
            "$__xz_named_cast" => literal.or_else(|| {
                if let Some(w) = self.member_cast_size(args.first()?) {
                    return Some(w);
                }
                let key = self.named_cast_key(args.first()?)?;
                self.cast_widths
                    .and_then(|m| m.get(&key).map(|&(w, _)| w.max(1)))
                    .or_else(|| {
                        self.params
                            .and_then(|p| p.get(&key))
                            .and_then(|v| v.to_u64())
                            .map(|n| (n as u32).max(1))
                    })
            }),
            // §6.24.1: `int'(x)`, `logic [7:0]'(x)` is as wide as its
            // integral target type. Without it the width oracle had 0 for
            // the cast, and a shift took its left operand at that unknown
            // width: `int'(sb) >> 1` into 64 bits shifted at 32 and
            // zero-filled the top (§11.4.10, §11.6.1). How the cast is then
            // extended follows the sign of the whole expression (§11.8.2).
            "$__xz_type_cast" => Self::integral_cast_type(args).map(|dt| {
                crate::compiler::elaborate::resolve_type_width(dt, self.params, None).max(1)
            }),
            _ => None,
        }
    }

    /// The target of a cast to an integral type (`shortint'(x)`, `int'(x)`,
    /// `bit'(x)`); None for a real, string or other target.
    fn integral_cast_type(args: &[Expression]) -> Option<&crate::ast::types::DataType> {
        let ExprKind::TypeLiteral(dt) = &args.first()?.kind else {
            return None;
        };
        matches!(
            dt.as_ref(),
            crate::ast::types::DataType::IntegerAtom { .. }
                | crate::ast::types::DataType::IntegerVector { .. }
        )
        .then_some(dt.as_ref())
    }

    /// §6.24.1: a cast whose casting type is a constant primary is a SIZE
    /// cast. A field of a struct parameter (`pt.DEPTH'(x)`, also written
    /// `(pt.DEPTH)'(x)`) parses like a scoped type name, so it reaches the
    /// named-cast arm; it names a value, never a type. Its folded value, or
    /// None when the target is not such a field.
    pub(super) fn member_cast_size(&self, target: &Expression) -> Option<u32> {
        let v = match &target.kind {
            ExprKind::Paren(inner) => return self.member_cast_size(inner),
            // An instance's names arrive with the instance folded into the
            // first segment (`u.pt` . `DEPTH`), or rooted and spelled out
            // (`$root.u.pt.DEPTH`). Elaboration keys each member of a struct
            // parameter by that whole path. The instance's own parameter
            // (`u.pt`) has no layout entry, so the layout walk below found
            // one only through a same-named top-level parameter, whose type
            // may differ.
            ExprKind::Ident(h) if h.path.len() >= 2 && matches!(h.root.as_deref(), None | Some("$root")) => {
                let mut flat = h.clone();
                flat.root = None;
                self.params
                    .and_then(|p| p.get(Self::hier_raw_name(&flat).as_str()).cloned())
                    .or_else(|| self.const_param_member_path(&flat))?
            }
            ExprKind::MemberAccess(bx_member_access7) => {let (expr, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                self.const_param_member(expr, &member.name)?
            }
            _ => return None,
        };
        if v.has_xz() || v.is_real {
            return None;
        }
        v.to_u64()
            .filter(|&n| n > 0)
            .and_then(|n| u32::try_from(n).ok())
    }

    /// Value of a cast-size literal (`9` in `9'(x)`), not the literal's
    /// own bit width.
    fn literal_cast_size(&self, e: &Expression) -> Option<u32> {
        let ExprKind::Number(n) = &e.kind else {
            return None;
        };
        self.eval_number_static(n)
            .and_then(|v| v.to_u64())
            .map(|bits| (bits as u32).max(1))
    }

    /// Name a `$__xz_named_cast` target resolves to. Same key the cast
    /// compiler uses, so the width reported here is the width it resizes to.
    fn named_cast_key(&self, target: &Expression) -> Option<String> {
        match &target.kind {
            ExprKind::Paren(inner) => self.named_cast_key(inner),
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let n = h.path.len();
                let prefix = h.path[n - 2].name.name.as_str();
                let key = format!("{}::{}", prefix, h.path[n - 1].name.name);
                let known = self.cast_widths.is_some_and(|m| m.contains_key(&key))
                    || self.params.is_some_and(|p| p.contains_key(&key));
                if known {
                    Some(key)
                } else if self.deferred_packages.is_some_and(|pkgs| pkgs.contains(prefix))
                    && !self.cast_widths.is_some_and(|m| m.contains_key(prefix))
                {
                    Some(h.path[n - 1].name.name.clone())
                } else {
                    None
                }
            }
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.clone()),
            ExprKind::MemberAccess(bx_member_access8) => {let (expr, member) = (&bx_member_access8.expr, &bx_member_access8.member);
                let ExprKind::Ident(h) = &expr.kind else {
                    return None;
                };
                let prefix = h.path.last()?.name.name.as_str();
                let key = format!("{}::{}", prefix, member.name);
                let known = self.cast_widths.is_some_and(|m| m.contains_key(&key))
                    || self.params.is_some_and(|p| p.contains_key(&key));
                if known {
                    Some(key)
                } else if self.deferred_packages.is_some_and(|pkgs| pkgs.contains(prefix))
                    && !self.cast_widths.is_some_and(|m| m.contains_key(prefix))
                {
                    Some(member.name.clone())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The width of a name the code being compiled declares itself, which
    /// hides a design signal of that name (§6.21, §13.4): an unrolled loop
    /// variable, or a register-backed local, formal or result of an inlined
    /// body. Without it, `arr[(i << 6) + off]` sized `i` at one bit.
    fn bound_name_width(&self, hier: &HierarchicalIdentifier) -> Option<u32> {
        if !hier.module_scoped && hier.root.is_none()
            && let [seg] = hier.path.as_slice()
            && seg.selects.is_empty()
            && let Some(v) = self.local_const_vars.get(&seg.name.name)
        {
            return (!v.is_real).then_some(v.width);
        }
        self.local_var_reg_of(hier).map(|(_, w)| w)
    }

    pub(super) fn expr_max_width(&self, expr: &Expression) -> u32 {
        if matches!(expr.kind, ExprKind::Index { .. })
            && let Some(dims) = self.scoped_cell_dims(expr)
        {
            return dims
                .iter()
                .try_fold(1u32, |w, &(l, r)| {
                    w.checked_mul(u32::try_from(l.abs_diff(r)).ok()?.checked_add(1)?)
                })
                .unwrap_or(1);
        }
        if let Some((width, _)) = self.fixed_element(expr) {
            return width;
        }
        if let Some(q) = self.own_pkg_qualified(expr) {
            return self.expr_max_width(&q);
        }
        // §7.4.2: an element of a two-dimensional local bank.
        if !self.local_array_regs.is_empty()
            && let Some((bank, _, _)) = self.local_bank2_elem(expr)
        {
            return bank.width;
        }
        // §7.4, §7.5: an element of a frame array.
        if let Some(var) = self.frame_array_elem(expr) {
            return var.width;
        }
        if let Some((_, m)) = self.formal_struct_member(expr) {
            return m.width;
        }
        if let Some((.., m, _)) = self.formal_elem_member(expr) {
            return m.width;
        }
        if let Some((_, m, idx)) = self.formal_member_chain(expr)
            && let Some(dims) = m.elems.as_deref()
        {
            return Self::formal_member_chain_width_of(dims, idx.len());
        }
        match &expr.kind {
            // A BLOCK-LOCAL declaration — a `for (int i = ...)` header
            // variable, a `begin`-block temp, an inlined function's formal or
            // result — is a REGISTER, not a signal. The old fallback of 0
            // made every self-determined use of it 1 bit wide. In an array
            // INDEX (compiled at ctx_width 0) that collapsed a shift's
            // operand width to `max(0, 0).max(1)` = 1, so
            // `arr[(i << 6) + off]` truncated `i` to one bit and the shift
            // masked the result away: every iteration read `arr[off]`.
            // `local_var_regs` already carries the declared width. §23.9: it
            // shadows a signal of its name, as `compile_expr` reads it, so it
            // is looked up first: a `longint k` formal beside a 4-bit module
            // `k` sized `(k - 1) >> 32` at 32 bits.
            ExprKind::Ident(hier) => self
                .bound_name_width(hier)
                .or_else(|| self.lookup_signal_id(hier).map(|id| self.signal_widths[id]))
                // A packed-struct MEMBER read (`req.addr`) is not a signal of
                // its own, so the lookup above misses and the old fallback of
                // 0 made every SELF-DETERMINED use of it 1 bit wide: inside a
                // concatenation, `{(req.addr >> 5), lsbs}` resized the shift's
                // operand to 1 bit and the whole term evaluated to 0.
                .or_else(|| self.packed_struct_member_target(hier).map(|(_, _, mw)| mw))
                // A bare instance member in a method body has its declared
                // width too; 0 here sized `(burst << 3) != line` (members on
                // both sides) at one bit and truncated the shift.
                .or_else(|| self.bare_member_width(hier))
                .or_else(|| self.class_member_expr_width_signed(expr).map(|(w, _)| w))
                .or_else(|| self.constant_width(hier))
                .unwrap_or(0),
            ExprKind::MemberAccess(bx_member_access9) if self.method_mode => { let (base, member) = (&bx_member_access9.expr, &bx_member_access9.member); self
                .handle_member_width(base, &member.name)
                .or_else(|| self.class_scoped_enum(base, &member.name).map(|v| v.width))
                .or_else(|| self.member_constant(expr).map(|v| v.width))
                .or_else(|| self.class_member_expr_width_signed(expr).map(|(w, _)| w))
                .unwrap_or(0) },
            ExprKind::Number(n) => self.eval_number_static(n).map(|v| v.width).unwrap_or(32),
            ExprKind::Binary { op, left, right } => {
                // Relational, equality, and logical operators always
                // produce a 1-bit result regardless of operand width.
                // Returning operand width here pollutes the ctx_width
                // passed into a sibling bitwise operand of `&&`/`||`,
                // causing it to be resized up and XNOR-then-NOT to
                // produce ~0 in the upper bits — manifests as
                // `(a ^~ b) && (c < d)` returning 1 instead of 0 when
                // a^~b should be 0. (c910 BJU branch_blt_taken bug.)
                if matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::CaseEq
                        | BinaryOp::CaseNeq
                        | BinaryOp::WildcardEq
                        | BinaryOp::WildcardNeq
                        | BinaryOp::Lt
                        | BinaryOp::Leq
                        | BinaryOp::Gt
                        | BinaryOp::Geq
                        | BinaryOp::LogAnd
                        | BinaryOp::LogOr
                        | BinaryOp::LogImplies
                        | BinaryOp::LogEquiv
                ) {
                    1
                } else if matches!(
                    op,
                    BinaryOp::ShiftLeft
                        | BinaryOp::ShiftRight
                        | BinaryOp::ArithShiftLeft
                        | BinaryOp::ArithShiftRight
                        | BinaryOp::Power
                ) {
                    // §11.4.10/§11.6.1: a shift result and a `**` result have
                    // the LEFT operand's width; the self-determined right
                    // operand (shift amount / exponent) cannot widen it.
                    // Without the Power case, `a ** e` with a 4-bit base and
                    // 16-bit exponent probed 16 bits and the comparison
                    // widened the computed power — issue #2028 #7.
                    self.expr_max_width(left)
                } else {
                    self.expr_max_width(left).max(self.expr_max_width(right))
                }
            }
            ExprKind::Unary { op, operand } => {
                // Self-determined unary: reductions and logical NOT all
                // produce 1 bit regardless of operand width.
                if matches!(
                    op,
                    UnaryOp::BitAnd
                        | UnaryOp::BitNand
                        | UnaryOp::BitOr
                        | UnaryOp::BitNor
                        | UnaryOp::BitXor
                        | UnaryOp::BitXnor
                        | UnaryOp::LogNot
                ) {
                    1
                } else {
                    self.expr_max_width(operand)
                }
            }
            ExprKind::Paren(inner) => self.expr_max_width(inner),
            ExprKind::Call(bx_call1) => {let (func, args) = (&bx_call1.func, &bx_call1.args);
                // §11.6.1: a function call is as wide as its return type; its
                // arguments are sized by the formals, not by the call's
                // context (`f(16'(a))` with an 8-bit result is 8 bits).
                if let Some((w, _)) = self
                    .coll_count_return_type(func, args)
                    .or_else(|| self.class_method_return_type(func))
                    && w > 0
                {
                    return w;
                }
                // §26.3: `P::name` resolves as the inliner resolves it.
                if let ExprKind::Ident(h) = &func.kind
                    && h.root.is_none()
                    && let Some(name) = self.resolve_sra_callee(func)
                    && let Some(fd) = self.functions.and_then(|f| f.get(&name))
                    && !matches!(fd.return_type, crate::ast::types::DataType::Void(_))
                {
                    let w = self.decl_width_in(&fd.return_type, Some(name.as_str()));
                    if w > 0 {
                        return w;
                    }
                }
                args.iter()
                    .map(|a| self.expr_max_width(a))
                    .max()
                    .unwrap_or(0)
            }
            // A system FUNCTION has the result type the LRM gives it, not the
            // width of its arguments — and certainly not 0, which the old
            // catch-all returned: `out_step <= $countones(be) >> 3` with a
            // 4-bit target then compiled the shift at the target's width and
            // truncated a count of 24 to 8 before shifting.
            ExprKind::SystemCall(bx_system_call3) => { let (name, args) = (&bx_system_call3.name, &bx_system_call3.args); self
                .cast_self_width(name, args)
                .or_else(|| self.system_function_width(name, args))
                .unwrap_or(0) },
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                // Verilog: result of `cond ? then : else` is max(then, else).
                // Condition is self-determined (does NOT contribute to result width).
                self.expr_max_width(then_expr)
                    .max(self.expr_max_width(else_expr))
            }
            ExprKind::Concatenation(parts) => parts.iter().map(|p| self.expr_max_width(p)).sum(),
            ExprKind::RangeSelect(bx_range_select3) => {let (base, left, right, kind) = (&bx_range_select3.expr, &bx_range_select3.left, &bx_range_select3.right, &bx_range_select3.kind);
                // §7.4.3: a select of whole elements is that many elements wide.
                // A register-backed local's own shape comes first: the
                // design's tables describe signals (§7.4.1).
                let ew = self
                    .local_select_elem_width(base)
                    .or_else(|| self.part_select_elem(base).map(|(_, w)| w))
                    .unwrap_or(1);
                match kind {
                    RangeKind::Constant => {
                        if let (Some(l), Some(r)) =
                            (self.eval_const_bound(left), self.eval_const_bound(right))
                        {
                            (((l as i64 - r as i64).unsigned_abs() as u32) + 1).saturating_mul(ew)
                        } else {
                            // Fallback when bounds aren't const-evaluable:
                            // use the base signal's full width. Returning a
                            // tiny value here (the old `unwrap_or(0)` path)
                            // truncated bit-AND operands via ctx_width.
                            self.expr_max_width(base)
                        }
                    }
                    RangeKind::IndexedUp | RangeKind::IndexedDown => self
                        .eval_const_self(right)
                        .map(|n| n.saturating_mul(ew))
                        .unwrap_or_else(|| self.expr_max_width(base)),
                }
            }
            // A bit-select of a plain vector is 1 bit — but an ELEMENT select
            // of a packed multi-dimensional array is the whole element
            // (`s[1]` on `logic [1:0][11:0] s` is 12 bits). Reporting 1 here
            // under-sized the shift/divide context above, whose whole job is
            // `ctx_width.max(expr_max_width(left))`: the left operand was then
            // compiled at the ASSIGNMENT's width and the source's high bits
            // were truncated BEFORE the shift, so
            // `d[2] = s[1] >> N` (d's element narrower than s's) lost N extra
            // high bits. The procedural interpreter got this right, so the bug
            // only showed inside `always_comb`/compiled blocks.
            // §6.16, §6.16.3 (#1792, #1829): a character select on a string
            // local, design string variable, or string class property is one
            // byte wide (8 bits), not 1 bit.
            ExprKind::Index { expr: base, .. }
                if self.string_local_reg(base).is_some()
                    || self.module_string_select_base(base).is_some()
                    || self.string_array_elem_select_base(base).is_some()
                    || self.string_member_select_base(base)
                    || self.member_string_coll_elem_base(base) =>
            {
                8
            }
            // §7.4.1: an element select of a register-backed packed local
            // (`t[2]`, `t3[1][2]`) is the element its dimension holds; the
            // design's tables below describe signals, and a block local
            // named like none of them was sized as one bit.
            ExprKind::Index { expr: base, .. } if self.local_select_elem_width(base).is_some() => {
                self.local_select_elem_width(base).unwrap_or(1)
            }
            ExprKind::Index { expr: base, index } => match &base.kind {
                // An index select is ONE BIT only when the base is a plain
                // vector. A packed-array element has its element width — and
                // so does an UNPACKED-array element, which this arm used to
                // miss: `(addr_i[0] & mask[0]) == base[0]` sized the compare
                // operands at max(1,1), truncated both sides of the `&` to a
                // single bit, and ibex's bus decoder never matched an address
                // once its enclosing block compiled. The sibling of the
                // `expr_max_width returned 1 for every index select` bug fixed
                // in the simulator earlier — same disease, other table.
                // A local array held in registers is in none of the design's
                // tables: `(q[0] + q[1]) >> 7` was added at one bit.
                ExprKind::Ident(hier) => self
                    .local_array_elem_width(hier)
                    .or_else(|| self.local_coll_elem_of(hier).map(|(w, _)| w))
                    // Before the packed element width, which is that of one
                    // packed element inside it (`d[0]` on
                    // `logic [1:0][8:0] d [2]` is 18 bits, not 9).
                    .or_else(|| {
                        self.lookup_array_name(hier)
                            .and_then(|n| self.arrays.get(&n).map(|&(_, _, w)| w))
                    })
                    .or_else(|| self.packed_elem_width_of(hier))
                    .or_else(|| {
                        self.lookup_array_name(hier)
                            .and_then(|n| self.assoc_elem_widths.and_then(|m| m.get(&n).copied()))
                    })
                    .or_else(|| self.member_coll_elem_decl_width(hier))
                    // A member of the element-access plan set whose element
                    // is a plain vector (`int unsigned base[5]`, read as
                    // `base[i]`): the read lowers to `LoadCollElem`, but
                    // none of the tables above carries its element width
                    // (packed dims: none recorded; module array tables:
                    // module scope only), so the select sized at 1 bit —
                    // and a self-determined context (`(base[i] < base[j])
                    // ? …`) then resized both element reads to their LSBs,
                    // comparing 0 < 0. The plan's element-width fact
                    // (`coll_elem_widths`) is the missing table.
                    .or_else(|| self.member_elem_plan_width_of(hier))
                    .or_else(|| self.member_coll_elem_width(base))
                    .unwrap_or(1),
                // issue-301: a select INTO a member-collection element
                // (`arr[i][2]` on `bit [8:0][7:0] arr[3]`) — the width is
                // the first packed dim's ELEMENT width (ew bits), not 1.
                // Reporting 1 here narrowed the SELF-DETERMINED compare
                // context (`arr[i][2] != i` resized the 8-bit slice down
                // to one bit and misjudged the equality), so only the
                // store-backed shapes above were safe.
                // §7.4.5: a fully indexed element of a multidimensional
                // unpacked array (`mv[0][0]` on `bit [63:0] mv[1][1]`) is
                // the element type's width. Sized as 1 bit, a compare
                // with a narrower operand (`mv[0][0] == -1`) extended that
                // operand only to 32 bits (§11.6.1, §11.8.2) and was false.
                // Past the unpacked dimensions an index takes a packed
                // element (`d[0][1]` on `logic [1:0][8:0] d [2]`).
                ExprKind::Index { expr: root, .. } => self
                    .member_coll_elem_index_width(root)
                    .or_else(|| self.multi_dim_unpacked_elem_width(expr).filter(|&w| w > 0))
                    .or_else(|| self.unpacked_elem_select_width(base, index))
                    .or_else(|| self.chained_packed_select_width(expr))
                    // §7.4.1: an element of a member (`a.R[1].t[1][2]`).
                    .or_else(|| self.member_chain_width(expr))
                    .unwrap_or(1),
                // `this.base[i]`: the same width sources as the bare
                // spelling, in the same order — multi-dim packed dims
                // first, then the plan element-width fact.
                ExprKind::MemberAccess(bx_member_access10)
                    if matches!(bx_member_access10.expr.kind, ExprKind::This) =>
                {let (_recv, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                    self.coll_elem_packed_dims
                        .get(&member.name)
                        .map(|dims| dims.iter().map(|(l, r)| (l - r).abs() as u32 + 1).product())
                        .or_else(|| self.member_elem_plan_width(&member.name, true))
                        .or_else(|| {
                            self.method_mode
                                .then(|| self.struct_leaf(expr).map(|l| l.width))
                                .flatten()
                        })
                        .unwrap_or(1)
                }
                // A collection reached through a handle has the element
                // width of the receiver's declared class.
                // §7.4.1: an element of a member with several packed
                // dimensions (`a.R[1].m[1]`) is that element.
                ExprKind::MemberAccess(_bx_member_access11) => self
                    .member_coll_elem_width(base)
                    .or_else(|| self.member_chain_width(expr))
                    .or_else(|| {
                        self.method_mode
                            .then(|| {
                                self.struct_leaf(expr)
                                    .map(|l| l.width)
                                    .or_else(|| self.vif_expr_plan(expr).map(|p| p.width))
                            })
                            .flatten()
                    })
                    .unwrap_or(1),
                _ => 1,
            },
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                let n = self.eval_const_self(count).unwrap_or(0);
                let inner: u32 = exprs.iter().map(|e| self.expr_max_width(e)).sum();
                n * inner
            }
            // `base.member` in MemberAccess spelling — the same packed-struct
            // member width as the dotted-Ident form above.
            ExprKind::MemberAccess(bx_member_access12) => {let (base, member) = (&bx_member_access12.expr, &bx_member_access12.member);
                if let Some((w, _)) = self.class_member_expr_width_signed(expr) {
                    return w;
                }
                // §7.2, §11.6: a flattened unpacked member has its own
                // width just like the equivalent dotted identifier.
                if let Some((id, _)) = self.member_signal(expr)
                    && let Some(&width) = self.signal_widths.get(id)
                {
                    return width;
                }
                // §7.2.1: a member reached through an element select
                // (`a.R[k].d`, `u[1].n.h`) has its declared type's width.
                let ExprKind::Ident(bh) = &base.kind else {
                    return self.member_chain_width(expr).or_else(|| self.packed_elem_member_width(expr)).unwrap_or(0);
                };
                let mut h = bh.clone();
                h.path.push(crate::ast::expr::HierPathSegment {
                    name: member.clone(),
                    selects: Vec::new(),
                    scoped: false,
                });
                self.packed_struct_member_target(&h)
                    .map(|(_, _, mw)| mw)
                    .or_else(|| self.member_constant(expr).map(|v| v.width))
                    .unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// Is the width of `expr` a guess? `expr_max_width` counts an element whose
    /// type no table sizes (a chandle, a virtual interface) as one bit, and a
    /// method whose result is no plain vector as wide as its arguments.
    pub(super) fn width_is_guessed(&self, expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Paren(inner) => self.width_is_guessed(inner),
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => self.width_is_guessed(then_expr) || self.width_is_guessed(else_expr),
            ExprKind::Index { expr: base, .. } => {
                let bare = match &base.kind {
                    ExprKind::Ident(h) => self
                        .local_coll_elem_of(h)
                        .map(|(w, _)| w)
                        .or_else(|| self.member_elem_plan_width_of(h)),
                    _ => None,
                };
                self.method_mode
                    && self.expr_max_width(expr) == 1
                    && self.member_coll_elem_target(base).is_some()
                    && bare.or_else(|| self.member_coll_elem_width(base)).is_none()
            }
            ExprKind::Call(call) => {
                let method = match &call.func.kind {
                    ExprKind::Ident(h) => {
                        h.root.is_none()
                            && h.path.len() == 1
                            && self.class_method_names.contains(h.path[0].name.name.as_str())
                    }
                    ExprKind::MemberAccess(access) => {
                        self.method_handle_chain_class(&access.expr).is_some()
                    }
                    _ => false,
                };
                method
                    && self
                        .coll_count_return_type(&call.func, &call.args)
                        .or_else(|| self.class_method_return_type(&call.func))
                        .is_none()
            }
            _ => false,
        }
    }

    /// §26.3: the constant that a member access names in a subroutine body,
    /// where `pkg::P` and `pkg::S.m` parse as accesses on the bare name
    /// `pkg`. None when a local or a signal has that name.
    fn member_constant(&self, expr: &Expression) -> Option<Value> {
        let mut members = Vec::new();
        let mut base = expr;
        while let ExprKind::MemberAccess(access) = &base.kind {
            members.push(&access.member);
            base = &access.expr;
        }
        let ExprKind::Ident(root) = &base.kind else {
            return None;
        };
        if members.is_empty()
            || root.root.is_some()
            || root.path.iter().any(|s| !s.selects.is_empty())
            || self.local_var_reg_of(root).is_some()
            || self.lookup_signal_id(root).is_some()
        {
            return None;
        }
        let mut key = format!("{}::", root.path[0].name.name);
        let tail = root.path[1..].iter().map(|s| &s.name);
        for (i, name) in tail.chain(members.into_iter().rev()).enumerate() {
            if i > 0 {
                key.push('.');
            }
            key.push_str(&name.name);
        }
        self.params?
            .get(key.as_str())
            .or_else(|| self.pkg_enum_consts.and_then(|m| m.get(&key)))
            .filter(|v| !v.is_real)
            .cloned()
    }

    /// §11.6.1, §26.3: the width of a parameter, a package's constant
    /// (`pkg::P`) or enum member, or a member of a struct parameter. Counted
    /// as 0 bits, `(a + b) > pkg::P` added at the width of `a` and `b`.
    fn constant_width(&self, h: &HierarchicalIdentifier) -> Option<u32> {
        self.lookup_param_value(h)
            .or_else(|| self.const_param_member_path(h))
            .filter(|v| !v.is_real)
            .map(|v| v.width)
    }
}

/// The bytecode compiler supplies its declared-type leaf signedness to the
/// shared §11.8.1 oracle (see `expr_leaf_signedness`).
impl<'a> super::elaborate::TypeEnv for BytecodeCompiler<'a> {
    fn leaf_signedness(&mut self, e: &Expression) -> Option<bool> {
        self.expr_leaf_signedness(e)
    }

    #[inline]
    fn leaf_width(&mut self, e: &Expression) -> u32 {
        if let Some((width, _)) = self.fixed_element(e) {
            return width;
        }
        self.expr_max_width(e)
    }
}
