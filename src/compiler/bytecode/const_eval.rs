//! Constant folding and constant evaluation.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    /// Bind the constant names that occur in a relational expression before
    /// passing it to the same width-aware evaluator used during elaboration.
    fn bind_relational_constants(
        &self,
        e: &Expression,
        bindings: &mut HashMap<String, Value>,
    ) -> Option<()> {
        match &e.kind {
            ExprKind::Number(_) => Some(()),
            ExprKind::Ident(h) if h.root.is_none() => {
                let [seg] = h.path.as_slice() else { return None };
                if !seg.selects.is_empty() {
                    return None;
                }
                let value = if let Some(&i) = self.const_var_binds.get(&seg.name.name) {
                    let mut value = Value::from_u64(u64::from(i as u32), 32);
                    value.is_signed = true;
                    value
                } else {
                    self.fold_const(e)?
                };
                bindings.insert(seg.name.name.clone(), value);
                Some(())
            }
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                self.bind_relational_constants(inner, bindings)
            }
            ExprKind::Binary { left, right, .. } => {
                self.bind_relational_constants(left, bindings)?;
                self.bind_relational_constants(right, bindings)
            }
            ExprKind::Conditional { condition, then_expr, else_expr } => {
                self.bind_relational_constants(condition, bindings)?;
                self.bind_relational_constants(then_expr, bindings)?;
                self.bind_relational_constants(else_expr, bindings)
            }
            ExprKind::SystemCall(call) if call.name == "$__xz_type_cast" => {
                use crate::ast::types::{DataType, PackedDimension};
                let [target, operand] = call.args.as_slice() else { return None };
                let ExprKind::TypeLiteral(target) = &target.kind else { return None };
                match target.as_ref() {
                    DataType::IntegerAtom { .. } => {}
                    DataType::IntegerVector { dimensions, .. } => {
                        for dimension in dimensions {
                            let PackedDimension::Range { left, right, .. } = dimension else {
                                return None;
                            };
                            self.bind_relational_constants(left, bindings)?;
                            self.bind_relational_constants(right, bindings)?;
                        }
                    }
                    _ => return None,
                }
                self.bind_relational_constants(operand, bindings)
            }
            _ => None,
        }
    }

    /// Fold `e` to a compile-time constant, consulting unrolled loop vars.
    /// Conservative: 4-state-clean integers only.
    pub(super) fn fold_const(&self, e: &Expression) -> Option<Value> {
        let v = match &e.kind {
            ExprKind::Number(n) => self.eval_number_static(n)?,
            ExprKind::Paren(i) => return self.fold_const(i),
            ExprKind::Ident(h) => {
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() {
                    if let Some(v) = self.local_const_vars.get(&h.path[0].name.name) {
                        v.clone()
                    } else if self.local_var_reg_of(h).is_some() {
                        return None;
                    } else {
                        self.lookup_param_value(h)?
                    }
                } else {
                    self.lookup_param_value(h)
                        .or_else(|| self.const_param_member_path(h))?
                }
            }
            ExprKind::Unary { op, operand } => {
                let v = self.fold_const(operand)?;
                match op {
                    UnaryOp::Plus => v,
                    // §11.4.3/§11.8.1: negation keeps its operand's
                    // signedness — `-1` is a signed constant, so `i > -1`
                    // on a signed `i` compares signed.
                    UnaryOp::Minus => {
                        let mut r = Value::zero(v.width.max(32)).sub(&v);
                        r.is_signed = v.is_signed;
                        r
                    }
                    UnaryOp::BitNot => v.bitwise_not(),
                    UnaryOp::LogNot => v.logic_not(),
                    // LRM §11.4.9 reductions. `Value::reduce_and/or/xor`
                    // reduce over the operand's OWN self-determined width
                    // and honour 4-state semantics (`&4'b1111` is 1, an
                    // X/Z makes the result X). The nand/nor/xnor forms are
                    // the bitwise complement of the plain reduction.
                    //
                    // The old `eval_const_expr` folded these on the raw
                    // `u64` without the operand width, so `&4'b1111` tested
                    // `v == u64::MAX` (15 != MAX) and wrongly gave 0 — the
                    // `&4'b1111 == 0` divergence that the Chapter 11 audit
                    // (#2025 / #2030 Part 3.2) flagged as a duplicated-
                    // evaluator drift.
                    UnaryOp::BitAnd => v.reduce_and(),
                    UnaryOp::BitNand => v.reduce_and().bitwise_not(),
                    UnaryOp::BitOr => v.reduce_or(),
                    UnaryOp::BitNor => v.reduce_or().bitwise_not(),
                    UnaryOp::BitXor => v.reduce_xor(),
                    UnaryOp::BitXnor => v.reduce_xor().bitwise_not(),
                    _ => return None,
                }
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.fold_const(left)?;
                let r = self.fold_const(right)?;
                match op {
                    BinaryOp::Add => l.add(&r),
                    BinaryOp::Sub => l.sub(&r),
                    BinaryOp::Mul => l.mul(&r),
                    BinaryOp::Div => l.div(&r),
                    BinaryOp::Mod => l.modulo(&r),
                    BinaryOp::ShiftLeft | BinaryOp::ArithShiftLeft => l.shift_left(&r),
                    BinaryOp::ShiftRight => l.shift_right(&r),
                    BinaryOp::BitAnd => l.bitwise_and(&r),
                    BinaryOp::BitOr => l.bitwise_or(&r),
                    BinaryOp::BitXor => l.bitwise_xor(&r),
                    BinaryOp::Lt => l.less_than(&r),
                    BinaryOp::Leq => l.less_equal(&r),
                    BinaryOp::Gt => l.greater_than(&r),
                    BinaryOp::Geq => l.greater_equal(&r),
                    BinaryOp::Eq => l.is_equal(&r),
                    BinaryOp::Neq => l.is_not_equal(&r),
                    _ => return None,
                }
            }
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                self.const_param_member(expr, &member.name)?
            }
            // §20.8.1: as the interpreter computes it, a 32-bit result, signed
            // as `system_function_result` types it (`$clog2(1) - 1 < 0`).
            ExprKind::SystemCall(bx_system_call) if bx_system_call.name == "$clog2" && bx_system_call.args.len() == 1 => {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                let log = self.fold_clog2(&args[0])?;
                let mut r = Value::from_u64(u64::from(log), 32);
                r.is_signed = true;
                r
            }
            // §6.24.1: evaluate the operand in the target's width, then
            // apply the target's signedness using the elaborator's evaluator.
            ExprKind::SystemCall(call) if call.name == "$__xz_type_cast" => {
                let mut bindings = HashMap::default();
                self.bind_relational_constants(e, &mut bindings)?;
                crate::compiler::elaborate::eval_const_expr_val_env(e, &bindings)
            }
            _ => return None,
        };
        (!v.has_xz() && !v.is_real).then_some(v)
    }

    /// Whether the constant `e` is true as an operand of `&&`, `||` or `!`
    /// (§11.4.7). None when it is not constant, and when its value depends on
    /// a width that `fold_const` does not model: that evaluates each operator
    /// at the widths of its operands, but the sum in `N + 4'd1 == 5'd16` has
    /// five bits (§11.6.1). So this reads only the operands that
    /// `const_leaf` knows, alone or as the two sides of a comparison, and
    /// `!`, `&&` and `||` over them.
    pub(super) fn const_condition(&self, e: &Expression) -> Option<bool> {
        match &e.kind {
            ExprKind::Paren(inner) => self.const_condition(inner),
            ExprKind::Unary {
                op: UnaryOp::LogNot,
                operand,
            } => Some(!self.const_condition(operand)?),
            // The right operand need not be constant if the left one decides.
            ExprKind::Binary {
                op: BinaryOp::LogAnd,
                left,
                right,
            } => Some(self.const_condition(left)? && self.const_condition(right)?),
            ExprKind::Binary {
                op: BinaryOp::LogOr,
                left,
                right,
            } => Some(self.const_condition(left)? || self.const_condition(right)?),
            ExprKind::Binary { op, left, right } => {
                let compare = match op {
                    BinaryOp::Eq => Value::is_equal,
                    BinaryOp::Neq => Value::is_not_equal,
                    BinaryOp::Lt => Value::less_than,
                    BinaryOp::Leq => Value::less_equal,
                    BinaryOp::Gt => Value::greater_than,
                    BinaryOp::Geq => Value::greater_equal,
                    _ => return None,
                };
                compare(&self.const_leaf(left)?, &self.const_leaf(right)?).is_nonzero()
            }
            _ => self.const_leaf(e)?.is_nonzero(),
        }
    }

    /// The value of `e` if no width around it can change it: that of a
    /// literal, a parameter, a member of a structure parameter, or `$clog2` of
    /// one of these. None for anything else, such as an operator, `'1` or the
    /// variable of an unrolled loop, and for a real or x/z value.
    fn const_leaf(&self, e: &Expression) -> Option<Value> {
        let is_leaf = match &e.kind {
            ExprKind::Paren(inner) => return self.const_leaf(inner),
            ExprKind::Number(_) | ExprKind::MemberAccess(_) => true,
            ExprKind::Ident(h) => !matches!(h.path.as_slice(), [name]
                if self.local_const_vars.contains_key(&name.name.name)),
            ExprKind::SystemCall(call) => {
                call.name == "$clog2"
                    && matches!(call.args.as_slice(), [arg] if self.const_leaf(arg).is_some())
            }
            _ => false,
        };
        let value = is_leaf.then(|| self.fold_const(e)).flatten()?;
        (!value.is_fill).then_some(value)
    }

    /// §11.4.3 Table 11-4: `left ** right` folded as the Pow insn computes
    /// it: the base widened to the operation width `opw` (unsigned when the
    /// expression is) and the exponent self-determined. The base must be a
    /// simple operand: a context-determined operator inside it (`4'd8 +
    /// 4'd8`, `~4'd0`) is evaluated at the context width, which a
    /// self-determined fold does not reproduce, and a negative one would
    /// need to know whether its leaves extend signed. Those stay at run time.
    pub(super) fn fold_power(
        &mut self,
        left: &Expression,
        right: &Expression,
        opw: u32,
        unsigned: bool,
    ) -> Option<Value> {
        fn simple(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Paren(inner) => simple(inner),
                ExprKind::Number(_) => true,
            ExprKind::Ident(_) => true,
            ExprKind::MemberAccess(_bx_member_access1) => true,
            ExprKind::SystemCall(_bx_system_call1) => true,
                ExprKind::Unary {
                    op: UnaryOp::Minus | UnaryOp::Plus,
                    operand,
                } => simple(operand),
                _ => false,
            }
        }
        if !simple(left) {
            return None;
        }
        let mut base = self.fold_power_operand(left)?;
        let exp = self.fold_power_operand(right)?;
        if base.width < opw {
            if base.width == 0
                || base.get_bit(base.width as usize - 1) != xezim_core::value::LogicBit::Zero
            {
                return None;
            }
            base = base.resize_for_assign(opw);
        }
        if unsigned {
            base.is_signed = false;
        }
        Some(base.power(&exp))
    }

    /// A `fold_const` operand of `**`, reading an unrolled `foreach` index
    /// as the `int` it is (§12.7.3).
    fn fold_power_operand(&mut self, e: &Expression) -> Option<Value> {
        if let ExprKind::Ident(h) = &e.kind
            && h.root.is_none()
            && let [seg] = h.path.as_slice()
            && seg.selects.is_empty()
            && let Some(&k) = self.const_var_binds.get(seg.name.name.as_str())
        {
            let mut v = Value::from_u64(u64::from(k as u32), 32);
            v.is_signed = true;
            return Some(v);
        }
        self.fold_const(e)
    }

    /// §6.20.2, §7.2.1: a member of a struct-typed parameter (`Cfg.LW`) is a
    /// constant — the parameter's value sliced by its registered layout. None
    /// of the constant folders had a MemberAccess arm, so a part-select bound
    /// written through one (`q[Cfg.LW/Cfg.AW-1:1]` on a `[1:0][63:0]` array)
    /// counted as dynamic and took the flat BIT-range path: CVA6's AXI adapter
    /// returned its cache line shifted by 63 bits and the core never fetched a
    /// second instruction.
    pub(super) fn const_param_member(&self, base: &Expression, member: &str) -> Option<Value> {
        let mut base = base;
        while let ExprKind::Paren(inner) = &base.kind {
            base = inner;
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        self.const_param_member_hier(h, member)
    }

    /// The inliner spells an instance's `Cfg.LW` as ONE hierarchical
    /// identifier whose last segment is the member (`u1.Cfg` . `LW`).
    pub(super) fn const_param_member_path(&self, h: &HierarchicalIdentifier) -> Option<Value> {
        // §23.9: `cfg.width` of a variable `cfg` is not a member of the
        // parameter `cfg` that the variable hides.
        if h.path.len() < 2 || self.names_closer_variable(h) {
            return None;
        }
        let member = h.path.last()?.name.name.as_str();
        let base = HierarchicalIdentifier {
            root: h.root.clone(),
            module_scoped: h.module_scoped,
            path: h.path[..h.path.len() - 1].to_vec(),
            span: h.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        };
        self.const_param_member_hier(&base, member)
    }

    fn const_param_member_hier(&self, h: &HierarchicalIdentifier, member: &str) -> Option<Value> {
        if h.root.is_some() || h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let pv = self.lookup_param_value(h)?;
        let (key, layout) = self.packed_struct_layout_for_hier(h)?;
        let f = layout.get(member)?;
        let (off, w) = (f.offset, f.width);
        if w == 0 || off.checked_add(w)? > pv.width {
            return None;
        }
        let mut v = pv.range_select((off + w - 1) as usize, off as usize);
        // §7.2.1, §6.11.3: the member has its declared sign.
        v.is_signed = self
            .param_decl_types
            .and_then(|t| t.get(&key).or_else(|| t.get(&h.path.last()?.name.name)))
            .and_then(|dt| self.decl_member_signed(dt, member))
            .unwrap_or(false);
        Some(v)
    }

    /// `fold_const` as a signed 64-bit integer (x/z or too wide: None).
    pub(super) fn fold_const_i64(&mut self, e: &Expression) -> Option<i64> {
        let v = self.fold_const(e)?;
        if v.has_xz() || v.is_real || v.width == 0 || v.width > 64 {
            return None;
        }
        let u = v.to_u64()?;
        Some(
            if v.is_signed && v.width < 64 && (u >> (v.width - 1)) & 1 == 1 {
                (u | (u64::MAX << v.width)) as i64
            } else {
                u as i64
            },
        )
    }

    /// Signed constant for a part-select bound. `eval_const_expr` folds in
    /// u32, so a literal `-1`, `LO-1` or a negative parameter wrapped to
    /// 4294967295 and a write like `x[4:-1] = v` was dropped with a width
    /// of -4 (§11.5.1 keeps the in-range bits).
    pub(super) fn eval_const_bound(&self, e: &Expression) -> Option<i64> {
        // §11.6.1: a bound is evaluated at its own width, so in
        // `v[(3'd7 + 3'd2):3'd7]` the sum is 1. One that lies outside `i64`
        // names no bit of any vector and does not fold.
        match self.fold_self_index(e) {
            Some(v) => i64::try_from(v).ok(),
            // §11.5.1: an x or z bit names no bit either; folded in 64 bits
            // as 0, `d[PX]` with a `PX` of `4'bx` read `d[0]`.
            None if self.const_has_xz(e) => None,
            // §20.6.2: nor does an operator over `$bits` that
            // `fold_self_index` does not model; the 64-bit fold gives its
            // other operands the wrong width. One over `$clog2` alone keeps
            // that fold, which a bound beside a parameter wider than 64 bits
            // needs.
            None if Self::operator_holds_call(e, &["$bits"]) => None,
            None => self.eval_const_bound_wide(e),
        }
    }

    /// Whether a constant index or bound has a literal or parameter operand
    /// with an x or z bit: a package parameter and a member of a structure
    /// parameter included.
    fn const_has_xz(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(n) => self.eval_number_static(n).is_some_and(|v| v.has_xz()),
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                if self.const_var_binds.contains_key(name) {
                    return false;
                }
                match self.local_const_vars.get(name) {
                    Some(v) => v.has_xz(),
                    None if self.frame_bound_target(e) || self.local_var_reg_of(h).is_some() => {
                        false
                    }
                    None => self.lookup_param_value(h).is_some_and(|v| v.has_xz()),
                }
            }
            ExprKind::Ident(h) => self
                .lookup_param_value(h)
                .or_else(|| self.const_param_member_path(h))
                .is_some_and(|v| v.has_xz()),
            ExprKind::MemberAccess(m) => self
                .const_param_member(&m.expr, &m.member.name)
                .is_some_and(|v| v.has_xz()),
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                self.const_has_xz(inner)
            }
            ExprKind::Binary { left, right, .. } => {
                self.const_has_xz(left) || self.const_has_xz(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.const_has_xz(condition)
                    || self.const_has_xz(then_expr)
                    || self.const_has_xz(else_expr)
            }
            _ => false,
        }
    }

    /// §20.6.2: `$bits` of an operand whose type elaboration fixes: the
    /// number of bits of that type, a constant. An operator expression is
    /// sized by the §11.6.1 rules of the shared oracle over its operands,
    /// each of them
    /// - a name, sized by its declaration (`name_bits`);
    /// - a select of a variable (`x[i]`, `select_bits`);
    /// - a member of a packed-structure variable (`s.f`, `member_bits`).
    ///
    /// The operand has to be free of calls, assignments and increments: the
    /// interpreter evaluates it to learn its width. `None` for every other
    /// shape and for a type sized at run time (a string, a class handle, a
    /// collection or a row of one); those keep the interpreter.
    pub(super) fn static_bits(&self, e: &Expression) -> Option<u32> {
        if let Some((w, _)) = self.fixed_element(e) {
            return Some(w);
        }
        if let ExprKind::StringLiteral(s) = &e.kind {
            return Some(Value::from_sv_string_literal(s).width);
        }
        if !matches!(e.kind, ExprKind::Ident(_)) && !Self::incdec_operand_pure(e) {
            return None;
        }
        // §11.3.1, §11.8.1: an operator with a real, shortreal or realtime
        // operand gives a real, whatever the width of the other operand
        // (`$bits(r + w)` with a 128-bit `w` is 64). The oracle sizes
        // integral operands only.
        if self.operator_operand_may_be_real(e) {
            return None;
        }
        let mut env = StaticBits(self);
        super::elaborate::expression_self_width_opt(e, &mut env).filter(|&w| w > 0)
    }

    /// Whether an operator in `e` has an operand that may be real: a real,
    /// shortreal or realtime variable, parameter, literal or element, or a
    /// shape `value_may_be_real` cannot type. A name or select on its own is
    /// not an operator; `static_bits` sizes it by its declaration.
    fn operator_operand_may_be_real(&self, e: &Expression) -> bool {
        // A member access, or a name with a select before its last segment.
        fn through_scope(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::MemberAccess(_) => true,
                ExprKind::Ident(h) => {
                    h.path.len() > 1 && h.path.iter().any(|s| !s.selects.is_empty())
                }
                _ => false,
            }
        }
        fn operands(c: &BytecodeCompiler<'_>, e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => operands(c, x),
                ExprKind::Binary { left, right, .. } => operands(c, left) || operands(c, right),
                // §23.6: a name reached through a selected scope
                // (`gb[0].u.w`) has the type of the variable it names, the
                // declaration `name_bits` sizes it by; one that names no
                // variable may still be real. A name whose first name a
                // local or formal hides is typed as any other.
                _ if through_scope(e) => c.hier_query_name(e).map_or_else(
                    || c.value_may_be_real(e),
                    |nm| {
                        c.signal_name_to_id
                            .get(nm.as_str())
                            .is_none_or(|&id| c.signal_is_real(id))
                    },
                ),
                _ => c.value_may_be_real(e),
            }
        }
        match &e.kind {
            ExprKind::Paren(x) => self.operator_operand_may_be_real(x),
            ExprKind::Unary { .. } | ExprKind::Binary { .. } => operands(self, e),
            _ => false,
        }
    }

    /// `static_bits` of a name: a variable, a type or a constant.
    fn name_bits(&self, a: &Expression) -> Option<u32> {
        // §20.6.2, §23.6: a hierarchical name is sized by the
        // declaration it names, as a local name is.
        if let Some(nm) = self.hier_query_name(a) {
            return self.declared_bits(&nm);
        }
        match &a.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let nm = &h.path[0].name.name;
                // §8.5, §20.6.2: in a method a bare name of the
                // class's own members is that property, not a
                // design variable of the same name; its size is
                // read at run time.
                if self.method_mode
                    && (self.bare_member_names.contains(nm.as_str())
                        || self.class_shadow_names.contains(nm.as_str()))
                {
                    return None;
                }
                // §20.6.2: a string, a dynamic array, a queue, an
                // associative array or a collection of collections (or a
                // property a method names like one) is sized by its
                // current contents at run time.
                if self.sized_at_run_time(nm) {
                    return None;
                }
                self.cast_widths
                    .and_then(|m| m.get(nm).map(|&(w, _)| w))
                    .or_else(|| {
                        // §20.6.2, §11.4.14.1: a class handle is
                        // sized by its object at run time, not
                        // by the handle's storage.
                        if self.decl_names_class(nm) {
                            return None;
                        }
                        self.lookup_signal_id(h).map(|id| self.signal_widths[id])
                    })
                    .or_else(|| self.constant_bits(h))
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() > 1
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                self.member_bits(h)
            }
            _ => None,
        }
    }

    /// §20.6.2, §6.20: `$bits` of a parameter, a local parameter or an enum
    /// literal is the width of its value, which is what the interpreter
    /// reads (a subroutine's local of the same name hides it).
    fn constant_bits(&self, h: &HierarchicalIdentifier) -> Option<u32> {
        let nm = h.path[0].name.name.as_str();
        if self.method_mode
            || self.names_local(nm)
            || self.local_const_vars.contains_key(nm)
            || self.const_var_binds.contains_key(nm)
        {
            return None;
        }
        let v = self.lookup_param_value(h)?;
        (!v.is_real && !v.is_fill && v.width > 0).then_some(v.width)
    }

    /// §7.2.1, §20.6.2: `$bits(s.f)` of a member of a packed-structure
    /// variable is the member's width in the structure's layout.
    fn member_bits(&self, h: &HierarchicalIdentifier) -> Option<u32> {
        if self.method_mode || self.names_local(h.path[0].name.name.as_str()) {
            return None;
        }
        self.packed_struct_member_target(h).map(|(_, _, w)| w)
    }

    /// §7.4.1, §7.4.6, §20.6.2: `$bits(x[i])` of a select of a variable: an
    /// element of a one-dimensional unpacked array, one element of the
    /// outermost dimension of a packed array, or one bit of a vector. These
    /// are the widths the compiled read gives the select whatever the index:
    /// an index out of range or with an x or z bit reads an element of x.
    /// A row of a multi-dimensional array, a collection, a string, a real,
    /// a class handle and a subroutine's local are refused.
    fn select_bits(&self, base: &Expression) -> Option<u32> {
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if self.method_mode
            || h.root.is_some()
            || h.path.len() != 1
            || !h.path[0].selects.is_empty()
        {
            return None;
        }
        let nm = h.path[0].name.name.as_str();
        if self.names_local(nm)
            || self.local_var_array.contains_key(nm)
            || self.local_var_elem.contains_key(nm)
            || self.local_const_vars.contains_key(nm)
            || self.const_var_binds.contains_key(nm)
            || self.frame_bound_target(base)
            || self.is_assoc_target(h)
            || self.sized_at_run_time(nm)
            || self.names_multi_dim_array(nm)
        {
            return None;
        }
        if let Some(name) = self.lookup_array_name(h) {
            if self.is_dynamic_collection(&name)
                || self.sized_at_run_time(&name)
                || self.names_multi_dim_array(&name)
            {
                return None;
            }
            return self.arrays.get(&name).map(|&(_, _, ew)| ew);
        }
        if let Some(ew) = self.packed_elem_width_of(h) {
            return Some(ew);
        }
        let id = self.lookup_signal_id(h)?;
        if self
            .signal_real
            .is_some_and(|r| r.get(id).copied().unwrap_or(false))
        {
            return None;
        }
        Some(1)
    }

    /// §20.6.2: a name whose size is a property of its current contents or
    /// object: a collection, a string or a class handle.
    pub(super) fn sized_at_run_time(&self, nm: &str) -> bool {
        self.assoc_arrays.is_some_and(|a| a.contains_key(nm))
            || self.coll_shapes.is_some_and(|c| c.contains_key(nm))
            || self.dynamic_arrays.is_some_and(|d| d.contains(nm))
            || self.queue_vars.is_some_and(|q| q.contains(nm))
            || self.string_signals.is_some_and(|s| s.contains(nm))
            || self.decl_names_class(nm)
    }

    /// An unpacked array of two or more dimensions, whose element select is
    /// a row.
    fn names_multi_dim_array(&self, nm: &str) -> bool {
        self.arrays_2d.is_some_and(|m| m.contains_key(nm))
            || self.arrays_nd.is_some_and(|m| m.contains_key(nm))
            || self.multi_dim_arrays.is_some_and(|m| m.contains(nm))
    }

    /// §11.5.1, §11.6.1: a constant that nothing around it sizes: an index, a
    /// bound or the width of a select, a replication count, the size of a
    /// cast. It is evaluated at its own width as a bound is: `(2'd3 + 2'd3)`
    /// is 2. `None` unless it folds to a value that fits `u32`.
    pub(super) fn eval_const_self(&self, e: &Expression) -> Option<u32> {
        match self.fold_self_index(e) {
            Some(v) => u32::try_from(v).ok(),
            None => self.eval_const_expr(e),
        }
    }

    /// §11.5.1, §11.6.1: a constant index, base or width of a select at its
    /// own width, as `eval_const_bound` takes a bound; as `fold_const` has it
    /// for what `fold_self_index` does not model. A constant folded from the
    /// leaves up gives each operator its operands' width, so in
    /// `(P + P) / 1` with a 3-bit `P` of 5 the sum was 2 instead of 10.
    pub(crate) fn fold_select_i64(&mut self, e: &Expression) -> Option<i64> {
        match self.fold_self_index(e) {
            Some(v) => i64::try_from(v).ok(),
            None => self.fold_const_i64(e),
        }
    }

    /// `eval_const_bound` in 64-bit integers, for an expression with a part
    /// that `fold_self_index` does not model. Its other parts fold here too:
    /// their own widths are not the whole expression's (§11.6.1).
    fn eval_const_bound_wide(&self, e: &Expression) -> Option<i64> {
        match &e.kind {
            ExprKind::Paren(inner) => self.eval_const_bound_wide(inner),
            ExprKind::Unary {
                op: UnaryOp::Minus,
                operand,
            } => Some(self.eval_const_bound_wide(operand)?.wrapping_neg()),
            ExprKind::Unary {
                op: UnaryOp::Plus,
                operand,
            } => self.eval_const_bound_wide(operand),
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) =>
            {
                let l = self.eval_const_bound_wide(left)?;
                let r = self.eval_const_bound_wide(right)?;
                Some(match op {
                    BinaryOp::Add => l.wrapping_add(r),
                    BinaryOp::Sub => l.wrapping_sub(r),
                    _ => l.wrapping_mul(r),
                })
            }
            ExprKind::Ident(hier) if hier.path.len() == 1 && hier.path[0].selects.is_empty() => {
                if let Some(&v) = self.const_var_binds.get(hier.path[0].name.name.as_str()) {
                    return Some(v as i64);
                }
                let pv = self.lookup_param_value(hier)?;
                if pv.is_signed {
                    pv.to_i64()
                } else {
                    pv.to_u64().map(|u| u as i64)
                }
            }
            // §20.8.1: `$clog2` of a constant is a constant (`a[$clog2(N)-1:3]`).
            ExprKind::SystemCall(bx_system_call2) if bx_system_call2.name == "$clog2" && bx_system_call2.args.len() == 1 => {let (_name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                Some(i64::from(self.fold_clog2(&args[0])?))
            }
            // §6.24.1, §11.2.1: a cast of a constant is a constant
            // (`a[unsigned'(lane)*W +: W]`, `c[int'(63):0]`). A bound the
            // cast leaves unchanged folds to its operand: a nonnegative value
            // under `unsigned'`, one that fits the target under an integer
            // type cast. A bound that did not fold sized the target as 32
            // bits, so `assign a[unsigned'(63):0] = v` wrote half of `a`.
            ExprKind::SystemCall(bx_system_call3) if bx_system_call3.name.as_str() == "$unsigned" && bx_system_call3.args.len() == 1 => {
                self.eval_const_bound_wide(&bx_system_call3.args[0]).filter(|&v| v >= 0)
            }
            ExprKind::SystemCall(call) if call.name == "$__xz_type_cast" => {
                let value = self.fold_const(e)?;
                if value.is_signed {
                    value.to_i64()
                } else {
                    i64::try_from(value.to_u64()?).ok()
                }
            }
            _ => self.eval_const_expr(e).map(|v| v as i64),
        }
    }

    /// §11.5.1, §11.6.1, §11.8.1: the value of a constant index or
    /// part-select bound, evaluated at its own self-determined width and
    /// signedness: `P7 + 3'd1` with a 3-bit `P7` of 7 is 0, `-3'd1` is 7,
    /// `3'sb111` is -1 and `33'h1_0000_0003` keeps bit 32. `eval_const_bound_wide`
    /// folds in 64-bit integers and `eval_const_expr` in 32 bits, so neither
    /// gives that value. `None` for an operand with an x or z bit, one wider
    /// than 64 bits, and any operator not modelled here; such an index stays
    /// a run-time one.
    pub(super) fn fold_self_index(&self, e: &Expression) -> Option<i128> {
        let (w, signed) = self.self_index_type(e)?;
        self.self_index_value(e, w, signed)
    }

    /// The bits, width and signedness of a constant operand of an index: a
    /// literal, a parameter or an unrolled loop's index.
    fn self_index_leaf(&self, e: &Expression) -> Option<(u64, u32, bool)> {
        let v = match &e.kind {
            ExprKind::Number(n) => self.eval_number_static(n)?,
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                // A `foreach` index is an `int` (§12.7.3).
                if let Some(&k) = self.const_var_binds.get(name) {
                    return Some((u64::from(k as u32), 32, true));
                }
                match self.local_const_vars.get(name) {
                    Some(v) => v.clone(),
                    None if self.frame_bound_target(e) || self.local_var_reg_of(h).is_some() => {
                        return None;
                    }
                    None => self.lookup_param_value(h)?,
                }
            }
            ExprKind::Ident(h) => self
                .lookup_param_value(h)
                .or_else(|| self.const_param_member_path(h))?,
            ExprKind::MemberAccess(m) => self.const_param_member(&m.expr, &m.member.name)?,
            _ => return None,
        };
        if v.has_xz() || v.is_real || v.is_fill || v.width == 0 || v.width > 64 {
            return None;
        }
        Some((v.to_u64()?, v.width, v.is_signed))
    }

    /// §11.6.1, §11.8.1: the self-determined width and signedness of a
    /// constant index expression `fold_self_index` evaluates.
    fn self_index_type(&self, e: &Expression) -> Option<(u32, bool)> {
        let t = match &e.kind {
            ExprKind::Number(_) | ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                let (_, w, s) = self.self_index_leaf(e)?;
                (w, s)
            }
            ExprKind::Paren(inner) => self.self_index_type(inner)?,
            ExprKind::Unary {
                op: UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitNot,
                operand,
            } => self.self_index_type(operand)?,
            ExprKind::Binary { op, left, right } => match op {
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Mod
                | BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::BitXnor => {
                    let (lw, ls) = self.self_index_type(left)?;
                    let (rw, rs) = self.self_index_type(right)?;
                    (lw.max(rw), ls && rs)
                }
                // The shift amount and the exponent are self-determined
                // (§11.4.10, §11.6.1).
                BinaryOp::Power
                | BinaryOp::ShiftLeft
                | BinaryOp::ShiftRight
                | BinaryOp::ArithShiftLeft
                | BinaryOp::ArithShiftRight => {
                    self.self_index_type(right)?;
                    self.self_index_type(left)?
                }
                // A comparison or logical operator gives one unsigned bit.
                BinaryOp::Eq
                | BinaryOp::Neq
                | BinaryOp::CaseEq
                | BinaryOp::CaseNeq
                | BinaryOp::Lt
                | BinaryOp::Leq
                | BinaryOp::Gt
                | BinaryOp::Geq
                | BinaryOp::LogAnd
                | BinaryOp::LogOr => {
                    self.self_index_type(left)?;
                    self.self_index_type(right)?;
                    (1, false)
                }
                _ => return None,
            },
            // §11.4.9: a reduction gives one unsigned bit, as `!` does.
            ExprKind::Unary {
                op:
                    UnaryOp::LogNot
                    | UnaryOp::BitAnd
                    | UnaryOp::BitNand
                    | UnaryOp::BitOr
                    | UnaryOp::BitNor
                    | UnaryOp::BitXor
                    | UnaryOp::BitXnor,
                operand,
            } => {
                self.self_index_type(operand)?;
                (1, false)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.self_index_type(condition)?;
                let (tw, ts) = self.self_index_type(then_expr)?;
                let (ew, es) = self.self_index_type(else_expr)?;
                (tw.max(ew), ts && es)
            }
            ExprKind::Concatenation(parts) if !parts.is_empty() => {
                let mut w = 0u32;
                for p in parts {
                    w += self.self_index_type(p)?.0;
                }
                (w, false)
            }
            ExprKind::SystemCall(call) if call.args.len() == 1 => match call.name.as_str() {
                "$clog2" => (32, true),
                name @ ("$signed" | "$unsigned") => {
                    (self.self_index_type(&call.args[0])?.0, name == "$signed")
                }
                name if Self::is_int_query(name) => (32, true),
                _ => return None,
            },
            ExprKind::SystemCall(call) if Self::is_int_query(call.name.as_str()) => (32, true),
            ExprKind::SystemCall(call)
                if call.name.as_str() == "$__xz_type_cast" && call.args.len() == 2 =>
            {
                self.self_index_type(&call.args[1])?;
                let ExprKind::TypeLiteral(dt) = &call.args[0].kind else {
                    return None;
                };
                if !matches!(
                    dt.as_ref(),
                    crate::ast::types::DataType::IntegerAtom { .. }
                ) {
                    return None;
                }
                let width = crate::compiler::elaborate::resolve_type_width(dt, self.params, None);
                (width, crate::compiler::elaborate::is_type_signed(dt))
            }
            _ => return None,
        };
        (t.0 > 0 && t.0 <= 64).then_some(t)
    }

    /// The value of `e` with its context-determined operands extended to
    /// `w` bits, signed or not (§11.8.2), and every result kept to `w` bits.
    fn self_index_value(&self, e: &Expression, w: u32, signed: bool) -> Option<i128> {
        let mask = (1i128 << w) - 1;
        let fit = |v: i128| {
            let v = v & mask;
            if signed && (v >> (w - 1)) & 1 == 1 {
                v - (1i128 << w)
            } else {
                v
            }
        };
        // An operand evaluated at its own width and signedness.
        let own = |x: &Expression| {
            let (xw, xs) = self.self_index_type(x)?;
            Some((self.self_index_value(x, xw, xs)?, xw))
        };
        Some(match &e.kind {
            ExprKind::Number(_) | ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                let (bits, lw, _) = self.self_index_leaf(e)?;
                let v = i128::from(bits);
                // Signed only when the whole expression is (§11.8.1).
                if signed && (bits >> (lw - 1)) & 1 == 1 {
                    fit(v - (1i128 << lw))
                } else {
                    fit(v)
                }
            }
            ExprKind::Paren(inner) => self.self_index_value(inner, w, signed)?,
            ExprKind::Unary {
                op: UnaryOp::LogNot,
                operand,
            } => i128::from(own(operand)?.0 == 0),
            ExprKind::Unary {
                op:
                    op @ (UnaryOp::BitAnd
                    | UnaryOp::BitNand
                    | UnaryOp::BitOr
                    | UnaryOp::BitNor
                    | UnaryOp::BitXor
                    | UnaryOp::BitXnor),
                operand,
            } => {
                let (v, xw) = own(operand)?;
                let all = (1i128 << xw) - 1;
                let bits = v & all;
                i128::from(match op {
                    UnaryOp::BitAnd => bits == all,
                    UnaryOp::BitNand => bits != all,
                    UnaryOp::BitOr => bits != 0,
                    UnaryOp::BitNor => bits == 0,
                    UnaryOp::BitXor => bits.count_ones() % 2 == 1,
                    _ => bits.count_ones() % 2 == 0,
                })
            }
            ExprKind::Unary { op, operand } => {
                let v = self.self_index_value(operand, w, signed)?;
                match op {
                    UnaryOp::Plus => v,
                    UnaryOp::Minus => fit(v.wrapping_neg()),
                    UnaryOp::BitNot => fit(!v),
                    _ => return None,
                }
            }
            ExprKind::Binary {
                op: op @ (BinaryOp::LogAnd | BinaryOp::LogOr),
                left,
                right,
            } => {
                let (l, r) = (own(left)?.0 != 0, own(right)?.0 != 0);
                let and = *op == BinaryOp::LogAnd;
                i128::from(if and { l && r } else { l || r })
            }
            // §11.8.1: the operands of a comparison take their common width
            // and sign among themselves.
            ExprKind::Binary {
                op:
                    op @ (BinaryOp::Eq
                    | BinaryOp::Neq
                    | BinaryOp::CaseEq
                    | BinaryOp::CaseNeq
                    | BinaryOp::Lt
                    | BinaryOp::Leq
                    | BinaryOp::Gt
                    | BinaryOp::Geq),
                left,
                right,
            } => {
                let (lw, ls) = self.self_index_type(left)?;
                let (rw, rs) = self.self_index_type(right)?;
                let (cw, cs) = (lw.max(rw), ls && rs);
                let l = self.self_index_value(left, cw, cs)?;
                let r = self.self_index_value(right, cw, cs)?;
                i128::from(match op {
                    BinaryOp::Eq | BinaryOp::CaseEq => l == r,
                    BinaryOp::Neq | BinaryOp::CaseNeq => l != r,
                    BinaryOp::Lt => l < r,
                    BinaryOp::Leq => l <= r,
                    BinaryOp::Gt => l > r,
                    _ => l >= r,
                })
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.self_index_value(left, w, signed)?;
                match op {
                    // §11.4.3: a negative exponent is left to the run time.
                    BinaryOp::Power => {
                        let (mut n, _) = own(right)?;
                        if n < 0 {
                            return None;
                        }
                        let (mut base, mut power) = (l & mask, 1i128);
                        while n > 0 {
                            if n & 1 == 1 {
                                power = Self::mul_mod_bits(power, base, w);
                            }
                            base = Self::mul_mod_bits(base, base, w);
                            n >>= 1;
                        }
                        fit(power)
                    }
                    BinaryOp::ShiftLeft
                    | BinaryOp::ShiftRight
                    | BinaryOp::ArithShiftLeft
                    | BinaryOp::ArithShiftRight => {
                        // The amount is unsigned whatever its type (§11.4.10).
                        let (a, aw) = own(right)?;
                        let a = (a & ((1i128 << aw) - 1)) as u128;
                        let arith = signed && *op == BinaryOp::ArithShiftRight;
                        match op {
                            _ if a >= u128::from(w) => {
                                if arith && l < 0 {
                                    -1
                                } else {
                                    0
                                }
                            }
                            BinaryOp::ShiftLeft | BinaryOp::ArithShiftLeft => fit(l << a),
                            _ if arith => l >> a,
                            _ => fit((l & mask) >> a),
                        }
                    }
                    _ => {
                        let r = self.self_index_value(right, w, signed)?;
                        match op {
                            BinaryOp::Add => fit(l.wrapping_add(r)),
                            BinaryOp::Sub => fit(l.wrapping_sub(r)),
                            BinaryOp::Mul => fit(l.wrapping_mul(r)),
                            // §11.4.2: a zero divisor gives x.
                            BinaryOp::Div => fit(l.checked_div(r)?),
                            BinaryOp::Mod => fit(l.checked_rem(r)?),
                            BinaryOp::BitAnd => fit(l & r),
                            BinaryOp::BitOr => fit(l | r),
                            BinaryOp::BitXor => fit(l ^ r),
                            BinaryOp::BitXnor => fit(!(l ^ r)),
                            _ => return None,
                        }
                    }
                }
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                let pick = if own(condition)?.0 != 0 {
                    then_expr
                } else {
                    else_expr
                };
                self.self_index_value(pick, w, signed)?
            }
            ExprKind::Concatenation(parts) => {
                let mut v = 0i128;
                for p in parts {
                    let (pv, pw) = own(p)?;
                    v = (v << pw) | (pv & ((1i128 << pw) - 1));
                }
                fit(v)
            }
            ExprKind::SystemCall(call) => match call.name.as_str() {
                "$clog2" => fit(i128::from(self.fold_clog2(&call.args[0])?)),
                // §20.6.2: `$bits` of an operand of fixed type is the number
                // of bits of that type.
                "$bits" if call.args.len() == 1 => {
                    fit(i128::from(self.static_bits(&call.args[0])?))
                }
                name if Self::is_int_query(name) => return None,
                // §6.24.1: the value a variable of the type holds once the
                // operand is assigned to it, so the operand is evaluated at
                // the wider of the two (§10.7).
                "$__xz_type_cast" => {
                    let (tw, ts) = self.self_index_type(e)?;
                    let (xw, xs) = self.self_index_type(&call.args[1])?;
                    let v = self.self_index_value(&call.args[1], tw.max(xw), xs)?;
                    let bits = v & ((1i128 << tw) - 1);
                    // Signed only when the whole expression is (§11.8.1).
                    if ts && signed && (bits >> (tw - 1)) & 1 == 1 {
                        fit(bits - (1i128 << tw))
                    } else {
                        fit(bits)
                    }
                }
                _ => {
                    let (v, aw) = own(&call.args[0])?;
                    let bits = v & ((1i128 << aw) - 1);
                    if signed && (bits >> (aw - 1)) & 1 == 1 {
                        fit(bits - (1i128 << aw))
                    } else {
                        fit(bits)
                    }
                }
            },
            _ => return None,
        })
    }

    /// §20.6.2, §20.7, §20.9: a system function that returns an `int`. Only
    /// its type is known here (and the value of a `$bits` that `static_bits`
    /// sizes), which is enough where its value isn't used: in the arm that a
    /// constant condition does not select.
    fn is_int_query(name: &str) -> bool {
        matches!(
            name,
            "$bits"
                | "$size"
                | "$left"
                | "$right"
                | "$low"
                | "$high"
                | "$increment"
                | "$dimensions"
                | "$unpacked_dimensions"
                | "$countones"
                | "$countbits"
        )
    }

    /// The low `w` (at most 64) bits of `a * b`, both within `w` bits.
    fn mul_mod_bits(a: i128, b: i128, w: u32) -> i128 {
        ((a as u128).wrapping_mul(b as u128) & ((1u128 << w) - 1)) as i128
    }

    /// §20.8.1: the operand of a `$clog2` that folds, as the unsigned value
    /// the interpreter's `$clog2` reads: a full-width literal, a parameter,
    /// an unrolled loop's index, optionally in parentheses, or an operator
    /// expression of those. An operator expression is self-determined
    /// (§11.6.1), so it is evaluated at its own width and signedness
    /// (`fold_self_index`): with a 3-bit `P` of 5, `(P + P) / 1` is 10 and
    /// `P + P` is 2; `8'hff + 9'h01` is 256 and `64'd1 << 33` keeps bit 33.
    /// A negative value is read as unsigned at that width (`$clog2(-3)` of
    /// an `int` is 32). Folding from the leaves up (`fold_const`) gives each
    /// operator its operands' width instead, so an operator
    /// `fold_self_index` does not model keeps the interpreter's call. So
    /// does a frame local that hides a parameter (§23.9), and an x/z value.
    fn fold_clog2(&self, e: &Expression) -> Option<u32> {
        let v = match &e.kind {
            ExprKind::Paren(inner) => return self.fold_clog2(inner),
            ExprKind::Number(n) => self.eval_number_static(n)?,
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                // A `foreach` index is an `int` (§12.7.3).
                if let Some(&k) = self.const_var_binds.get(name) {
                    return Some(Value::from_u64(u64::from(k as u32), 32).clog2_unsigned());
                }
                match self.local_const_vars.get(name) {
                    Some(v) => v.clone(),
                    None if self.frame_bound_target(e) => return None,
                    None => self.lookup_param_value(h)?,
                }
            }
            // §11.2.1, §11.6.1: an operator expression of constants
            // (`$clog2(512 / 256)`), at its own width.
            _ => {
                let (w, signed) = self.self_index_type(e)?;
                if w == 0 || w > 64 {
                    return None;
                }
                let v = self.self_index_value(e, w, signed)?;
                let bits = (v as u128) & ((1u128 << w) - 1);
                Value::from_u64(u64::try_from(bits).ok()?, w)
            }
        };
        if v.has_xz() || v.is_real {
            return None;
        }
        Some(v.clog2_unsigned())
    }

    /// §20.6.2, §20.8.1: whether `e` is an operator expression, a cast or a
    /// conversion with a call of one of `names` among its operands. A bare
    /// call of one is not.
    fn operator_holds_call(e: &Expression, names: &[&str]) -> bool {
        fn holds(e: &Expression, names: &[&str]) -> bool {
            match &e.kind {
                ExprKind::SystemCall(call) => {
                    names.contains(&call.name.as_str()) || call.args.iter().any(|a| holds(a, names))
                }
                ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => holds(x, names),
                ExprKind::Binary { left, right, .. } => holds(left, names) || holds(right, names),
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => holds(condition, names) || holds(then_expr, names) || holds(else_expr, names),
                ExprKind::Concatenation(parts) => parts.iter().any(|p| holds(p, names)),
                ExprKind::MemberAccess(m) => holds(&m.expr, names),
                ExprKind::Index { expr, index } => holds(expr, names) || holds(index, names),
                ExprKind::Ident(h) => h
                    .path
                    .iter()
                    .any(|s| s.selects.iter().any(|x| holds(x, names))),
                _ => false,
            }
        }
        match &e.kind {
            ExprKind::Paren(x) => Self::operator_holds_call(x, names),
            ExprKind::SystemCall(call) if names.contains(&call.name.as_str()) => false,
            _ => holds(e, names),
        }
    }

    pub(super) fn eval_const_expr(&self, e: &Expression) -> Option<u32> {
        // §11.6.1, §20.6.2, §20.8.1: an operator over `$bits` or `$clog2`
        // folds at its own width (`fold_self_index`) or stays at run time.
        // The 64-bit folds give its operands no width, so
        // `$bits(v) << (3'd7 + 3'd1)` shifted by 8 instead of 0.
        if Self::operator_holds_call(e, &["$bits", "$clog2"]) {
            return self.fold_self_index(e).and_then(|v| u32::try_from(v).ok());
        }
        self.eval_const_expr_u64(e)
    }

    /// `eval_const_expr` in 64-bit integers, of an expression with no
    /// operator over `$bits` or `$clog2`; no part of it holds one either.
    fn eval_const_expr_u64(&self, e: &Expression) -> Option<u32> {
        match &e.kind {
            ExprKind::Number(n) => self.eval_number_static(n)?.to_u64().map(|v| v as u32),
            ExprKind::Paren(inner) => self.eval_const_expr_u64(inner),
            ExprKind::Ident(hier) => {
                if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
                    if let Some(&v) = self.const_var_binds.get(hier.path[0].name.name.as_str()) {
                        return Some(v as u32);
                    }
                }
                self.lookup_param_value(hier)
                    .or_else(|| self.const_param_member_path(hier))?
                    .to_u64()
                    .map(|u| u as u32)
            }
            ExprKind::MemberAccess(bx_member_access2) => { let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member); self
                .const_param_member(expr, &member.name)?
                .to_u64()
                .map(|u| u as u32) },
            // Fold simple parameter arithmetic so slice bounds like
            // `[ENTRY_NUM-1:0]` resolve. Without this, expr_max_width on a
            // sliced range returned 1 (unwrap_or(0)), which then clobbered
            // bit-AND operand widths down to 1 via ctx_width propagation,
            // producing wrong results for `|(a[N-1:0] & b[N-1:0])`-shape
            // expressions. (Bug seen on c910 axi_fifo pop_req.)
            ExprKind::Binary { op, left, right } => {
                // §11.8.1: the operands of a comparison take their common
                // width and sign among themselves, and those of `&&` and
                // `||` their own, whatever is around them.
                if matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::CaseEq
                        | BinaryOp::CaseNeq
                        | BinaryOp::Lt
                        | BinaryOp::Leq
                        | BinaryOp::Gt
                        | BinaryOp::Geq
                        | BinaryOp::LogAnd
                        | BinaryOp::LogOr
                ) && let Some(v) = self.fold_self_index(e)
                {
                    return u32::try_from(v).ok();
                }
                if matches!(op, BinaryOp::Lt | BinaryOp::Leq | BinaryOp::Gt | BinaryOp::Geq) {
                    let mut bindings = HashMap::default();
                    self.bind_relational_constants(e, &mut bindings)?;
                    let value = crate::compiler::elaborate::eval_const_expr_val_env(e, &bindings);
                    return (!value.has_xz()).then(|| u32::from(value.is_true()));
                }
                // LRM §11.4 operator set, evaluated in u64 (then truncated to
                // u32 for the slice-bound use-case). Logical && / || short-
                // circuit on the LHS to match §11.4.7.
                match op {
                    BinaryOp::LogAnd => {
                        let l = self.eval_const_expr_u64(left)? as u64;
                        if l == 0 {
                            return Some(0);
                        }
                        let r = self.eval_const_expr_u64(right)? as u64;
                        return Some(if r != 0 { 1 } else { 0 });
                    }
                    BinaryOp::LogOr => {
                        let l = self.eval_const_expr_u64(left)? as u64;
                        if l != 0 {
                            return Some(1);
                        }
                        let r = self.eval_const_expr_u64(right)? as u64;
                        return Some(if r != 0 { 1 } else { 0 });
                    }
                    _ => {}
                }
                let l = self.eval_const_expr_u64(left)? as u64;
                let r = self.eval_const_expr_u64(right)? as u64;
                let v: u64 = match op {
                    BinaryOp::Add => l.wrapping_add(r),
                    BinaryOp::Sub => l.wrapping_sub(r),
                    BinaryOp::Mul => l.wrapping_mul(r),
                    BinaryOp::Div => {
                        if r == 0 {
                            return None;
                        } else {
                            l / r
                        }
                    }
                    BinaryOp::Mod => {
                        if r == 0 {
                            return None;
                        } else {
                            l % r
                        }
                    }
                    // LRM §11.4.3 power — silently dropped before this fix.
                    BinaryOp::Power => {
                        let e = u32::try_from(r as i64).ok()?;
                        (l as i64).checked_pow(e)? as u64
                    }
                    BinaryOp::ShiftLeft | BinaryOp::ArithShiftLeft => l.checked_shl(r as u32)?,
                    BinaryOp::ShiftRight => l.checked_shr(r as u32)?,
                    BinaryOp::ArithShiftRight => ((l as i64).wrapping_shr(r as u32)) as u64,
                    BinaryOp::BitAnd => l & r,
                    BinaryOp::BitOr => l | r,
                    BinaryOp::BitXor => l ^ r,
                    BinaryOp::BitXnor => !(l ^ r),
                    BinaryOp::Eq | BinaryOp::CaseEq => {
                        if l == r {
                            1
                        } else {
                            0
                        }
                    }
                    BinaryOp::Neq | BinaryOp::CaseNeq => {
                        if l != r {
                            1
                        } else {
                            0
                        }
                    }
                    _ => return None,
                };
                Some(v as u32)
            }
            ExprKind::Unary { op, operand } => {
                // LRM §11.4.9 reductions must reduce over the operand's OWN
                // self-determined width, honouring 4-state bits — the
                // `v == u64::MAX` shortcut was wrong for any literal narrower
                // than 64 bits (`&4'b1111` is 1, not 0). Delegate to the
                // width-aware `fold_const`. Non-reduction unary ops (Plus /
                // Minus / BitNot / LogNot) continue to fold in u64.
                let is_reduction = matches!(
                    op,
                    UnaryOp::BitAnd
                        | UnaryOp::BitNand
                        | UnaryOp::BitOr
                        | UnaryOp::BitNor
                        | UnaryOp::BitXor
                        | UnaryOp::BitXnor
                );
                if !is_reduction {
                    let v = self.eval_const_expr_u64(operand)? as u64;
                    let r: u64 = match op {
                        UnaryOp::Plus => v,
                        UnaryOp::Minus => 0u64.wrapping_sub(v),
                        UnaryOp::BitNot => !v,
                        UnaryOp::LogNot => {
                            if v == 0 {
                                1
                            } else {
                                0
                            }
                        }
                        _ => return None,
                    };
                    return Some(r as u32);
                }
                let r = self.fold_const(e)?;
                // fold_const rejects values with X/Z, so the reduction result is
                // a clean 0/1.
                u32::try_from(r.to_u64()?).ok()
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                // §11.4.11: the condition is self-determined.
                let c = match self.fold_self_index(condition) {
                    Some(v) => v != 0,
                    None => self.eval_const_expr_u64(condition)? != 0,
                };
                if c {
                    self.eval_const_expr_u64(then_expr)
                } else {
                    self.eval_const_expr_u64(else_expr)
                }
            }
            // §6.24.1: `unsigned'(e)` / `signed'(e)` keep the operand's bits,
            // and an integer type cast keeps the bits the type holds.
            ExprKind::SystemCall(bx_system_call5)
                if (bx_system_call5.name.as_str() == "$unsigned" || bx_system_call5.name.as_str() == "$signed") && bx_system_call5.args.len() == 1 =>
            {
                self.eval_const_expr_u64(&bx_system_call5.args[0])
            }
            ExprKind::SystemCall(call) if call.name == "$__xz_type_cast" => {
                self.fold_const(e)?.to_i64().map(|value| value as u32)
            }
            // §20.8.1: `$clog2` of a constant is a constant, as a replication
            // count (`{$clog2(N){1'b0}}`) or the width of a select
            // (`a[i +: $clog2(M)]`).
            ExprKind::SystemCall(call) if call.name == "$clog2" && call.args.len() == 1 => {
                self.fold_clog2(&call.args[0])
            }
            // §20.6.2: `$bits` of an operand of fixed type is a constant
            // (`{(W - $bits(x)){x[$bits(x) - 1]}}`).
            ExprKind::SystemCall(call) if call.name == "$bits" && call.args.len() == 1 => {
                self.static_bits(&call.args[0])
            }
            _ => None,
        }
    }

    pub(super) fn eval_number_static(&self, num: &NumberLiteral) -> Option<Value> {
        match num {
            NumberLiteral::Integer {
                size,
                signed,
                base,
                value,
                cached_val,
            } => {
                // §5.7.1 self-determined literal width, from the shared
                // oracle (Part 3.2 ConstEnv consolidation) — identical to
                // `Value::unsized_integer_width` for unsized literals.
                let w = super::elaborate::number_literal_width(num);
                // §5.7.1: unsized all-x/all-z literal is a FILL (see
                // `Value::unsized_xz_fill_char`) — replicate to context.
                let xz_fill = size.is_none() && Value::unsized_xz_fill_char(value).is_some();
                if let Some((vb, xz, cw)) = cached_val.get() {
                    if cw == w {
                        let mut v = Value::from_inline(vb, xz, w);
                        v.is_signed = *signed;
                        v.is_fill = xz_fill;
                        return Some(v);
                    }
                }
                let r = match base {
                    NumberBase::Binary => 2,
                    NumberBase::Octal => 8,
                    NumberBase::Hex => 16,
                    NumberBase::Decimal => 10,
                };
                let mut v = Value::from_literal_text(value, r, w);
                // Same inline cache the AST evaluator keeps on this node: a
                // literal in a declared range is re-evaluated for every
                // reference to the signal.
                if w <= 64 {
                    if let Some((vb, xz)) = v.inline_bits() {
                        cached_val.set(Some((vb, xz, w)));
                    }
                }
                v.is_signed = *signed;
                v.is_fill = xz_fill;
                Some(v)
            }
            // A real literal must keep its fractional value as IEEE-754 bits so
            // the VM's real-aware arithmetic sees a real operand. The old
            // `*f as u64` truncated `4.4`→`4` and `5.5`→`5`, turning a comb/
            // cont-assign `(1.0/4.4)*1000.0` into integer `1/4*1000 = 0` (the
            // PLL clamp-mode `vcofbperiod` went to 0 → a #0 vclk livelock).
            NumberLiteral::Real(f) => Some(Value::from_f64(*f)),
            // A time literal's VALUE depends on the active scope's timescale
            // (§5.8: `30000ps` under 1ns/1ps is 30, not 30000 ns ticks) —
            // context this compiler does not carry. The old hardcoded ×1e9
            // silently mis-scaled every non-ns scope; decline instead so the
            // AST path (which scales per scope) stays authoritative.
            NumberLiteral::Time(_) => None,
            // §5.7.1: unbased-unsized literal — a 1-bit FILL value; the Value
            // binary ops and resize replicate it to the consuming context.
            NumberLiteral::UnbasedUnsized(c) => Some(Value::fill_of(*c)),
        }
    }
}

/// The leaves of `static_bits` for the shared §11.6.1 operator oracle.
struct StaticBits<'c, 'a>(&'c BytecodeCompiler<'a>);

impl super::elaborate::TypeEnv for StaticBits<'_, '_> {
    fn leaf_signedness(&mut self, _: &Expression) -> Option<bool> {
        None
    }

    fn leaf_width_opt(&mut self, e: &Expression) -> Option<u32> {
        match &e.kind {
            // §23.6: `gb[1].u.mem` names a variable through a selected
            // scope, as `u.mem` does.
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) => self.0.name_bits(e),
            ExprKind::Index { expr, .. } => self.0.select_bits(expr),
            _ => None,
        }
    }
}
