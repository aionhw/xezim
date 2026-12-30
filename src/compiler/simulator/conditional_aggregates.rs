//! IEEE 1800-2023 §11.4.11: conditional values retain their aggregate type.

use super::*;

#[derive(Clone, Copy)]
enum AggregateContext<'a> {
    Storage(&'a Expression),
    Declared(&'a DataType, &'a [crate::ast::types::UnpackedDimension]),
}

#[derive(Clone)]
struct AggregateValue {
    data_type: DataType,
    kind: AggregateKind,
}

#[derive(Clone)]
enum AggregateKind {
    Scalar {
        value: Value,
        default: Value,
    },
    Array {
        indices: Vec<i64>,
        values: Vec<AggregateValue>,
        dynamic: bool,
    },
    Struct(Vec<(String, AggregateValue)>),
    Assoc {
        entries: Vec<(String, AggregateValue)>,
        string_keyed: bool,
        default: Option<Value>,
    },
}

impl AggregateValue {
    fn equivalent(&self, rhs: &Self) -> bool {
        match (&self.kind, &rhs.kind) {
            (AggregateKind::Scalar { value: a, .. }, AggregateKind::Scalar { value: b, .. }) => {
                a.is_equal(b).is_true()
            }
            (AggregateKind::Array { values: a, .. }, AggregateKind::Array { values: b, .. }) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.equivalent(b))
            }
            (AggregateKind::Struct(a), AggregateKind::Struct(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|((an, a), (bn, b))| an == bn && a.equivalent(b))
            }
            (
                AggregateKind::Assoc {
                    entries: a,
                    default: ad,
                    ..
                },
                AggregateKind::Assoc {
                    entries: b,
                    default: bd,
                    ..
                },
            ) => {
                ad == bd
                    && a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|((ak, av), (bk, bv))| ak == bk && av.equivalent(bv))
            }
            _ => false,
        }
    }

    fn defaulted(mut self) -> Self {
        match &mut self.kind {
            AggregateKind::Scalar { value, default } => *value = default.clone(),
            AggregateKind::Array {
                values,
                indices,
                dynamic,
            } => {
                if *dynamic {
                    values.clear();
                    indices.clear();
                } else {
                    for v in values {
                        *v = v.clone().defaulted();
                    }
                }
            }
            AggregateKind::Struct(fields) => {
                for (_, v) in fields {
                    *v = v.clone().defaulted();
                }
            }
            AggregateKind::Assoc { entries, .. } => entries.clear(),
        }
        self
    }

    fn ambiguous(mut self, rhs: Self) -> Self {
        if self.equivalent(&rhs) {
            return self;
        }
        // §11.4.11: aggregate array elements match as WHOLE values; a
        // differing element gets its type's default, not an integral bit merge.
        if let (AggregateKind::Array { values: a, .. }, AggregateKind::Array { values: b, .. }) =
            (&mut self.kind, &rhs.kind)
            && a.len() == b.len()
        {
            for (a, b) in a.iter_mut().zip(b) {
                if !a.equivalent(b) {
                    *a = a.clone().defaulted();
                }
            }
            return self;
        }
        self.defaulted()
    }
}

impl Simulator {
    /// §10.10: unpacked struct elements are member values, not packed
    /// placeholders. Snapshot every operand before writing a possibly aliased
    /// destination, preserving strings, reals and nested member arrays.
    pub(super) fn assign_struct_concat(&mut self, name: &str, items: Vec<&Expression>) -> bool {
        let Some(su) = self.queue_elem_struct(name) else {
            return false;
        };
        let dt = DataType::Struct(su);
        let mut values = Vec::new();
        for item in items {
            self.snapshot_struct_concat_item(item, &dt, &mut values);
        }
        let dynamic = self.has_dynamic_array(name);
        let (lo, hi, _) = self.array_bounds_opt(name).unwrap_or((0, -1, 32));
        let descending = self.module.descending_arrays.contains(name);
        for (pos, value) in values.iter().enumerate() {
            if !dynamic && pos as i64 > hi - lo {
                break;
            }
            let idx = if descending {
                hi - pos as i64
            } else {
                lo + pos as i64
            };
            self.store_conditional_aggregate(&format!("{name}[{idx}]"), value);
        }
        if dynamic {
            self.set_queue_size(name, values.len() as u64);
        }
        true
    }

    fn snapshot_struct_concat_item(
        &mut self,
        item: &Expression,
        dt: &DataType,
        values: &mut Vec<AggregateValue>,
    ) {
        let item = Self::unparen(item);
        if let Some(selected) = self.selected_aggregate_rhs(None, item) {
            self.snapshot_struct_concat_item(&selected, dt, values);
            return;
        }
        let frozen = self.freeze_conditional_path(item, true);
        let (source, slice) = match &frozen.kind {
            ExprKind::RangeSelect(bx_range_select) => {let (expr, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right);
                let base = self.freeze_conditional_path(expr, true);
                let source = self.queue_actual_storage(&base);
                let upper = source.as_deref().map_or(-1, |n| {
                    if self.has_dynamic_array(n) {
                        self.get_queue_size(n) as i64 - 1
                    } else {
                        self.array_bounds_opt(n).map_or(-1, |a| a.1)
                    }
                });
                self.dollar_bound.push(upper);
                let l = self.eval_expr(left).to_i64();
                let r = self.eval_expr(right).to_i64();
                self.dollar_bound.pop();
                let slice = l.zip(r).map(|(l, r)| match kind {
                    RangeKind::Constant => (l, r),
                    RangeKind::IndexedUp => (l, l.saturating_add(r).saturating_sub(1)),
                    RangeKind::IndexedDown => (l.saturating_sub(r).saturating_add(1), l),
                });
                (source, Some(slice))
            }
            _ => (self.queue_actual_storage(&frozen), None),
        };
        if let Some(source) = source {
            let (lo, hi, _) = self.array_bounds_opt(&source)
                .unwrap_or((0, -1, 32));
            let hi = if self.has_dynamic_array(&source) {
                self.get_queue_size(&source) as i64 - 1
            } else {
                hi
            };
            let mut indices: Vec<i64> = match slice {
                Some(Some((l, r))) => (l.max(lo)..=r.min(hi)).collect(),
                Some(None) => Vec::new(),
                None => (lo..=hi).collect(),
            };
            if self.module.descending_arrays.contains(&source) {
                indices.reverse();
            }
            let base = Self::hier_ident_expr(
                vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: source,
                        span: item.span,
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                item.span,
            );
            for idx in indices {
                values.push(self.snapshot_aggregate_shape(
                    &Self::index_expr(&base, idx),
                    dt,
                    &[],
                    false,
                    None,
                ));
            }
        } else {
            if matches!(frozen.kind, ExprKind::Call(_))
                && let Some(value) = self.snapshot_aggregate_operand(&frozen, None)
            {
                values.push(value);
                return;
            }
            let item = self.unpacked_pattern(&frozen).clone();
            values.push(self.snapshot_aggregate_shape(&item, dt, &[], false, None));
        }
    }

    pub(super) fn is_unpacked_aggregate_operand(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(inner) => return self.is_unpacked_aggregate_operand(inner),
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                return self.is_unpacked_aggregate_operand(then_expr)
                    && self.is_unpacked_aggregate_operand(else_expr);
            }
            ExprKind::Call(bx_call) => {let func = &bx_call.func;
                return self.call_return_type(func).is_some_and(|dt| {
                    self.type_is_unpacked_collection(&dt) || self.unpacked_struct_of(&dt).is_some()
                });
            }
            ExprKind::Ident(_) => { },
            ExprKind::MemberAccess(_bx_member_access) => { },
            ExprKind::Index { .. } => { }
            _ => return false,
        }
        // Frame-local scalar/class names hide unrelated collection metadata.
        // Fixed formals have a marker; dynamic locals have a rename entry.
        if let ExprKind::Ident(h) = &e.kind
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            let name = &h.path[0].name.name;
            let array_formal = format!("\u{1}array_formal:{name}");
            let local_array = self.dyn_name_lookup_innermost(name).is_some()
                || self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(&array_formal));
            if !local_array {
                if self.local_class_type_of(name).is_some() {
                    return false;
                }
                if self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(name))
                {
                    return self
                        .local_typedef_type_of(name)
                        .and_then(|t| self.module.typedef_types.get(&t))
                        .is_some_and(|dt| self.unpacked_struct_of(dt).is_some());
                }
            }
        }
        // Type probes must not execute selectors in an unselected arm.
        let probe = self.freeze_conditional_path(e, false);
        let e = &probe;
        // Type probes must not execute a receiver call in an unselected arm.
        if Self::recv_chain_call(e).is_some() {
            return false;
        }
        if self.queue_actual_storage(e).is_some() || self.fixed_array_operand(e).is_some() {
            return true;
        }
        if let Some(name) = self.flat_member_name(e) {
            if self.foreach_dims(&name).is_some() || self.flat_path_has_unpacked_dims(&name) {
                return true;
            }
            if self.struct_copy_target_ref(&name).1.is_some() {
                return true;
            }
            // §7.4.5 / §11.4.11: a whole packed-unpacked or unpacked
            // collection variable (`map_t mr;`, `int q[$]`) is an aggregate
            // operand: a conditional on it takes an aggregate result, not a
            // flat packed merge.
            if self
                .p_elem_type_ref(name.as_str())
                .is_some_and(|dt| self.type_is_unpacked_collection(dt))
            {
                return true;
            }
        }
        // §7.2.2, §11.4.11: an element of a class property's collection of
        // structs (`q[2]`, `this.arr[k]`, `arr[k].inner`) is a whole
        // structure; its members live in the object (`<handle>#q[2].<m>`),
        // not under its spelling.
        if (matches!(e.kind, ExprKind::Index { .. })
            || matches!(&e.kind, ExprKind::MemberAccess(__z)
                if self.struct_member_name_possible(&__z.member.name)))
            && !self.no_class_objects()
            && self.chain_may_name_struct_prop(e)
            && self.struct_elem_type(e).is_some()
        {
            return true;
        }
        // §7.2.2, §11.4.11: a plain unpacked struct variable, formal, local
        // or member (`rec_t p, q;`) is a whole structure — its conditional
        // result is an aggregate, not a packed scalar, so an ambiguous
        // condition yields the result type's Table 7-1 member defaults.
        // struct_storage_of takes the member-array/`<%d>.m` paths too, but
        // the index/member match above already covered collections; reach
        // only scalar struct variables here so a whole-struct conditional
        // does not fall through to a flat packed merge.
        let fnm = self.flat_member_name(e);
        let struct_root = fnm.as_deref().is_some_and(|n0| self.struct_root_possible(n0));
        if struct_root && self.struct_storage_of(e).is_some() {
            return true;
        }
        self.class_prop_struct_of(e).is_some()
    }

    pub(super) fn aggregate_query_needs_value(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(inner) => self.aggregate_query_needs_value(inner),
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                self.aggregate_query_needs_value(then_expr)
                    || self.aggregate_query_needs_value(else_expr)
            }
            ExprKind::Call(bx_call1) => { let func = &bx_call1.func; self
                .call_return_type(func)
                .is_some_and(|dt| self.type_is_unpacked_collection(&dt)) },
            _ => {
                let probe = self.freeze_conditional_path(e, false);
                self.queue_actual_storage(&probe)
                    .is_some_and(|n| self.has_dynamic_array(&n))
            }
        }
    }

    pub(super) fn selected_aggregate_rhs(
        &mut self,
        target: Option<&Expression>,
        rhs: &Expression,
    ) -> Option<Expression> {
        self.select_aggregate_rhs(target.map(AggregateContext::Storage), rhs)
    }

    pub(super) fn selected_aggregate_formal_rhs(
        &mut self,
        data_type: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
        rhs: &Expression,
    ) -> Option<Expression> {
        self.select_aggregate_rhs(Some(AggregateContext::Declared(data_type, dims)), rhs)
    }

    fn select_aggregate_rhs(
        &mut self,
        context: Option<AggregateContext<'_>>,
        rhs: &Expression,
    ) -> Option<Expression> {
        let mut rhs = rhs;
        while let ExprKind::Paren(inner) = &rhs.kind {
            rhs = inner;
        }
        let ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } = &rhs.kind
        else {
            return None;
        };
        if !context.is_some_and(|c| match c {
            AggregateContext::Storage(e) => self.is_unpacked_aggregate_operand(e),
            AggregateContext::Declared(_, _) => true,
        }) && !(self.is_unpacked_aggregate_operand(then_expr)
            && self.is_unpacked_aggregate_operand(else_expr))
        {
            return None;
        }
        let selected = match self.eval_expr(condition).is_nonzero() {
            Some(true) => Some(&**then_expr),
            Some(false) => Some(&**else_expr),
            None => None,
        };
        let selected = selected.map(|mut e| {
            while let ExprKind::Paren(inner) = &e.kind {
                e = inner;
            }
            e
        });
        if let Some(selected) = selected
            && !matches!(selected.kind, ExprKind::Call(_))
        {
            return Some(self.freeze_conditional_path(selected, true));
        }
        // §11.4.11, §13.4.1: a selected call returning an unpacked struct is
        // the value itself — the call's return hands its dynamic members
        // over, which a snapshot of the leaves does not carry.
        if xezim_core::vhdl::enabled() && let Some(selected) = selected
            && self.expr_is_unpacked_struct(selected)
        {
            return Some(selected.clone());
        }
        // Snapshot the arms in order: either one may call a function or
        // alias storage changed by the other. The predicate runs once.
        let snapshot = if let Some(selected) = selected {
            self.snapshot_aggregate_operand(selected, context)
        } else {
            let a = self.snapshot_aggregate_operand(then_expr, context);
            let b = self.snapshot_aggregate_operand(else_expr, context);
            a.zip(b).map(|(a, b)| a.ambiguous(b))
        };
        let Some(value) = snapshot else {
            // Never fall through after consuming an effectful predicate.
            self.emit_severity_text("Fatal", "Cannot resolve conditional aggregate storage");
            self.fatal_finish_number = Some(1);
            self.finished = true;
            return Some(self.make_intra_saved_expr(Value::new(1), rhs.span));
        };
        let name = format!("__xz_cond_aggregate_{}_{}__", rhs.span.start, rhs.span.end);
        self.store_conditional_aggregate(&name, &value);
        Some(Self::hier_ident_expr(
            vec![crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier {
                    name,
                    span: rhs.span,
                },
                selects: Vec::new(),
                scoped: false,
            }],
            rhs.span,
        ))
    }

    /// Freeze path selectors before querying storage or rebuilding member
    /// reads. An ambiguous condition reads each operand once (§11.4.11).
    pub(super) fn freeze_conditional_path(&mut self, e: &Expression, evaluate: bool) -> Expression {
        let literal = |value: Value, span| {
            Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: Some(value.width.max(1)),
                    signed: value.is_signed,
                    base: NumberBase::Binary,
                    value: (0..value.width.max(1))
                        .rev()
                        .map(|i| match value.get_bit(i as usize) {
                            LogicBit::Zero => '0',
                            LogicBit::One => '1',
                            LogicBit::X => 'x',
                            LogicBit::Z => 'z',
                        })
                        .collect(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                span,
            )
        };
        let kind = match &e.kind {
            ExprKind::Paren(inner) => return self.freeze_conditional_path(inner, evaluate),
            ExprKind::Ident(h) => {
                let mut h = h.clone();
                h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                h.cached_resolved_name = crate::ast::cache::NameCache::new();
                for k in 0..h.path.len() {
                    for j in 0..h.path[k].selects.len() {
                        let sel = &h.path[k].selects[j];
                        // §7.10.1: `$` in the first select of a queue
                        // (`q[$]`) names its last element.
                        let queue = (evaluate
                            && j == 0
                            && h.path[..k].iter().all(|s| s.selects.is_empty())
                            && Self::expr_contains_dollar(sel))
                        .then(|| {
                            let mut prefix = h.clone();
                            prefix.path.truncate(k + 1);
                            prefix.path[k].selects.clear();
                            self.flat_member_name(&Expression::new(ExprKind::Ident(Box::new(*prefix)), e.span))
                        })
                        .flatten();
                        let sel = h.path[k].selects[j].clone();
                        let value = match (&queue, evaluate) {
                            (Some(base), _) => self.eval_index_of_queue(base, &sel),
                            (None, true) => self.eval_expr(&sel),
                            (None, false) => Value::zero(32),
                        };
                        h.path[k].selects[j] = literal(value, sel.span);
                    }
                }
                ExprKind::Ident(Box::new(*h))
            }
            ExprKind::Index { expr, index } => {
                let expr = self.freeze_conditional_path(expr, evaluate);
                // §7.10.1: `$` names the last element of the queue indexed.
                let queue = (evaluate && Self::expr_contains_dollar(index))
                    .then(|| {
                        self.queue_actual_storage(&expr)
                            .or_else(|| self.flat_member_name(&expr))
                    })
                    .flatten();
                let value = match (&queue, evaluate) {
                    (Some(base), _) => self.eval_index_of_queue(base, index),
                    (None, true) => self.eval_expr(index),
                    (None, false) => Value::zero(32),
                };
                ExprKind::Index {
                    expr: Box::new(expr),
                    index: Box::new(literal(value, index.span)),
                }
            }
            ExprKind::RangeSelect(bx_range_select1) => { let (expr, kind, left, right) = (&bx_range_select1.expr, &bx_range_select1.kind, &bx_range_select1.left, &bx_range_select1.right); ExprKind::RangeSelect(Box::new(RangeSelectData {
                expr: Box::new(self.freeze_conditional_path(expr, evaluate)),
                kind: *kind,
                // A collection slice evaluates its bounds with `$` bound
                // to the selected object's live final index.
                left: left.clone(),
                right: right.clone(),
            })) },
            ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                let struct_call = match &expr.kind {
                    ExprKind::Call(bx_call2) if evaluate => { let func = &bx_call2.func; self
                        .call_return_type(func)
                        .and_then(|dt| self.unpacked_struct_of(&dt).map(|su| (dt, su))) },
                    _ => None,
                };
                let memo = (struct_call.is_none() && matches!(expr.kind, ExprKind::Call(_)))
                    .then(|| self.recv_call_memo_hit(expr))
                    .flatten();
                let base = if let Some((dt, su)) = struct_call {
                    // §11.4.11: a member of a call returning an unpacked
                    // struct (`mk().inner`) reads the call's value, held
                    // once; the call is no class-handle receiver.
                    let value = self.eval_expr(expr);
                    let name = format!(
                        "__xz_cond_struct_recv_{}_{}__",
                        expr.span.start, expr.span.end
                    );
                    class_metadata!(self.module.var_decl_types, insert(name.clone(), dt));
                    self.spread_into_unpacked_struct(&name, &su, &value);
                    Self::hier_ident_expr(
                        vec![crate::ast::expr::HierPathSegment {
                            name: crate::ast::Identifier {
                                name,
                                span: expr.span,
                            },
                            selects: Vec::new(),
                            scoped: false,
                        }],
                        expr.span,
                    )
                } else if let Some(value) = memo {
                    self.conditional_receiver_expr(value, expr.span)
                } else if matches!(expr.kind, ExprKind::Call(_)) && evaluate {
                    let value = self.eval_expr(expr);
                    self.conditional_receiver_expr(value, expr.span)
                } else {
                    self.freeze_conditional_path(expr, evaluate)
                };
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(base),
                    member: member.clone(),
                    scoped: false,
                }))
            }
            _ => return e.clone(),
        };
        Expression::new(kind, e.span)
    }

    fn conditional_receiver_expr(&mut self, value: Value, span: crate::ast::Span) -> Expression {
        // Receiver resolvers use handle variables. Keep the held result in
        // private storage so repeated type/leaf probes share one invocation.
        let handle = value.to_u64().unwrap_or(0) as usize;
        let name = format!("__xz_cond_receiver_{handle}__");
        if let Some(instance) = self.heap.get(handle).and_then(|o| o.as_ref()) {
            class_metadata!(
                self.var_class_types,
                insert(name.clone(), instance.class_name.to_string())
            );
        }
        self.sig_insert(name.clone(), value);
        Self::hier_ident_expr(
            vec![crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier { name, span },
                selects: Vec::new(),
                scoped: false,
            }],
            span,
        )
    }

    fn snapshot_aggregate_operand(
        &mut self,
        e: &Expression,
        context: Option<AggregateContext<'_>>,
    ) -> Option<AggregateValue> {
        if let ExprKind::Paren(inner) = &e.kind {
            return self.snapshot_aggregate_operand(inner, context);
        }
        if let Some(selected) = self.select_aggregate_rhs(context, e) {
            return self.snapshot_aggregate_operand(&selected, context);
        }
        let frozen = self.freeze_conditional_path(e, true);
        self.snapshot_aggregate_operand_body(&frozen, context)
    }

    fn snapshot_aggregate_operand_body(
        &mut self,
        e: &Expression,
        context: Option<AggregateContext<'_>>,
    ) -> Option<AggregateValue> {
        if let ExprKind::Call(bx_call3) = &e.kind {let func = &bx_call3.func;
            let dt = self.call_return_type(func)?;
            self.pending_ret_collection = None;
            self.vm_ret_vals = None;
            let value = self.eval_expr(e);
            if let Some(name) = self.take_pending_ret_collection() {
                let ident = Self::hier_ident_expr(
                    vec![crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier {
                            name: name.clone(),
                            span: e.span,
                        },
                        selects: Vec::new(),
                        scoped: false,
                    }],
                    e.span,
                );
                let dims = vec![(0..self.get_queue_size(&name) as i64).collect()];
                return Some(self.snapshot_aggregate_shape(&ident, &dt, &dims, true, None));
            }
            // Unpacked struct functions use the existing packed transport.
            if let Some(su) = self.unpacked_struct_of(&dt) {
                let name = "__xz_cond_struct_call__";
                class_metadata!(self.module.var_decl_types, insert(name.into(), dt.clone()));
                self.spread_into_unpacked_struct(name, &su, &value);
                let ident = Self::hier_ident_expr(
                    vec![crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier {
                            name: name.into(),
                            span: e.span,
                        },
                        selects: Vec::new(),
                        scoped: false,
                    }],
                    e.span,
                );
                return Some(self.snapshot_aggregate_shape(&ident, &dt, &[], false, None));
            }
            return None;
        }
        // §10.9, §11.4.11: an unpacked typed pattern `T'{...}` places its
        // items as the untyped pattern does in the operand's context.
        let e = self.unpacked_pattern(e);
        if let ExprKind::AssignmentPattern(items) = &e.kind {
            let declared = match context {
                Some(AggregateContext::Declared(dt, dims)) => Some((dt.clone(), dims.to_vec())),
                Some(AggregateContext::Storage(_)) => None,
                None => None,
            };
            if let Some((dt, dims)) = declared {
                use crate::ast::types::UnpackedDimension as UD;
                let dynamic = matches!(dims.first(), Some(UD::Unsized(_) | UD::Queue { .. }));
                let indices = if dynamic {
                    vec![(0..self.pattern_ordered(items).len() as i64).collect()]
                } else {
                    self.member_dim_indices(&dims).unwrap_or_default()
                };
                return Some(self.snapshot_aggregate_shape(e, &dt, &indices, dynamic, None));
            }
        }
        // A pattern takes its type from the assignment context. Inspect a
        // harmless path of that type; the real lvalue is evaluated on write.
        let context_probe = context.and_then(|c| match c {
            AggregateContext::Storage(e) => Some(self.freeze_conditional_path(e, false)),
            AggregateContext::Declared(_, _) => None,
        });
        let probe = if matches!(e.kind, ExprKind::AssignmentPattern(_)) {
            context_probe.as_ref()?
        } else {
            e
        };
        let fixed = self.fixed_array_operand(probe);
        let name = self
            .queue_actual_storage(probe)
            .or_else(|| fixed.as_ref().map(|(n, _, _)| n.clone()))
            .or_else(|| self.flat_member_name(probe))
            .or_else(|| match &probe.kind {
                // §23.6, §27.5: a path through a generate or instance array
                // (`$root.top.gen[1].rec`) carries its (frozen) interior
                // selects; the hierarchical resolver spells its storage.
                ExprKind::Ident(h) if h.path.iter().any(|s| !s.selects.is_empty()) => {
                    Some(self.resolve_hier_name(h).into_owned())
                }
                _ => None,
            });
        let dt = name
            .as_deref()
            .and_then(|n| {
                self.p_elem_type(n)
                    .or_else(|| self.class_member_coll_type(n).cloned())
            })
            .or_else(|| self.class_prop_struct_of(probe).map(DataType::Struct))
            .or_else(|| self.struct_elem_type(probe).map(DataType::Struct))
            .or_else(|| self.context_struct_type(context))?;
        // §11.4.11: a whole associative-array variable (`map_t mr;`) is an
        // aggregate operand. Build its Assoc snapshot (top-level keys + elem
        // default) rather than a flat scalar, so an ambiguous conditional
        // yields an empty default and a whole-collection copy clears stale
        // entries. A member-array/`<%d>.m` assoc already routed through
        // `snapshot_declared_member`; reach only whole bare assoc variables.
        if let Some(n) = name.as_deref()
            && self.module.associative_arrays.contains_key(n)
            && self.flat_member_name(probe).is_some()
        {
            use crate::ast::types::UnpackedDimension as UD;
            let ud = [UD::Associative {
                data_type: None,
                span: e.span,
            }];
            return Some(self.snapshot_declared_member(e, &dt, &ud, None));
        }
        let dynamic = name
            .as_ref()
            .is_some_and(|n| self.has_dynamic_array(n));
        let mut dims: Vec<Vec<i64>> = if dynamic {
            let n = if let ExprKind::AssignmentPattern(items) = &e.kind {
                self.pattern_ordered(items).len() as u64
            } else {
                self.get_queue_size(name.as_deref()?)
            };
            vec![(0..n as i64).collect()]
        } else if let Some(dims) = name.as_ref().and_then(|n| {
            self.module
                .unpacked_decl_dims
                .get(n)
                .map(|d| d.to_vec())
                .or_else(|| self.foreach_dims(n))
        }) {
            dims.into_iter()
                .map(|(l, r)| {
                    if l <= r {
                        (l..=r).collect()
                    } else {
                        (r..=l).rev().collect()
                    }
                })
                .collect()
        } else if let Some((_, lo, hi)) = fixed {
            vec![(lo..=hi).collect()]
        } else {
            Vec::new()
        };
        if dims.is_empty()
            && let Some(n) = &name
            && let Some(d) = self.partial_index_dims(n)
        {
            dims = d.into_iter().map(|(l, r)| (l..=r).collect()).collect();
        }
        Some(self.snapshot_aggregate_shape(e, &dt, &dims, dynamic, None))
    }

    /// The unpacked struct type `context` gives an operand whose own
    /// storage does not name a type (`top.gen[1].rec`): an unpacked struct
    /// operand has the type of the struct it is assigned to (§6.22.3), and
    /// a struct formal's actual the formal's type (§13.5). None when the
    /// context is not a single unpacked struct.
    fn context_struct_type(&mut self, context: Option<AggregateContext<'_>>) -> Option<DataType> {
        let dt = match context? {
            AggregateContext::Declared(dt, []) => dt.clone(),
            AggregateContext::Declared(..) => return None,
            AggregateContext::Storage(target) => {
                let probe = self.freeze_conditional_path(target, false);
                let name = self.flat_member_name(&probe)?;
                if self.foreach_dims(&name).is_some()
                    || self.has_dynamic_array(&name)
                    || self.flat_path_has_unpacked_dims(&name)
                {
                    return None;
                }
                self.p_elem_type(&name)
                    .or_else(|| self.class_prop_struct_of(&probe).map(DataType::Struct))?
            }
        };
        self.unpacked_struct_of(&dt).is_some().then_some(dt)
    }

    fn snapshot_aggregate_shape(
        &mut self,
        e: &Expression,
        dt: &DataType,
        dims: &[Vec<i64>],
        dynamic: bool,
        init: Option<&Expression>,
    ) -> AggregateValue {
        let kind = if let Some(indices) = dims.first() {
            let pattern = if let ExprKind::AssignmentPattern(items) = &e.kind {
                Some(self.pattern_elems(items, indices))
            } else {
                None
            };
            let mut values = Vec::with_capacity(indices.len());
            for (pos, idx) in indices.iter().enumerate() {
                let elem = match &pattern {
                    Some(items) => items[pos].cloned(),
                    None => Some(Self::index_expr(e, *idx)),
                };
                if let Some(elem) = elem {
                    values.push(self.snapshot_aggregate_shape(&elem, dt, &dims[1..], false, init));
                }
            }
            AggregateKind::Array {
                indices: indices.clone(),
                values,
                dynamic,
            }
        } else if let Some(su) = self.unpacked_struct_of(dt) {
            let mut fields = Vec::new();
            let bound = if let ExprKind::AssignmentPattern(items) = &e.kind {
                Some(self.bind_struct_pattern_items(&su, items))
            } else {
                None
            };
            let mut pos = 0;
            for member in &su.members {
                for decl in &member.declarators {
                    let child = match &bound {
                        Some(items) => items[pos].3.cloned(),
                        None => Some(Self::struct_member_lvalue(e, &decl.name.name)),
                    };
                    if let Some(child) = child {
                        fields.push((
                            decl.name.name.clone(),
                            self.snapshot_declared_member(
                                &child,
                                &member.data_type,
                                &decl.dimensions,
                                decl.init.as_ref(),
                            ),
                        ));
                    }
                    pos += 1;
                }
            }
            AggregateKind::Struct(fields)
        } else {
            let resolved = self.resolve_dt(dt);
            let value = match Self::ret_conv_of(&resolved, &self.module.typedef_types) {
                RetConv::Keep => self.eval_expr(e),
                conv @ (RetConv::Real | RetConv::ShortReal) => {
                    let raw = self.eval_expr(e);
                    Self::ret_convert(raw, conv, 64, None)
                }
                RetConv::Int { two_state } => {
                    let width = super::elaborate::resolve_type_width(
                        &resolved,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                    .max(1);
                    let raw = self.eval_expr_typed(e, width, false);
                    let value = self.fit_pattern_item_value(raw, width);
                    let mut value = if two_state {
                        value.to_two_state()
                    } else {
                        value
                    };
                    value.is_signed = super::elaborate::is_type_signed_resolved(
                        &resolved,
                        &self.module.typedef_types,
                    );
                    value
                }
            };
            // §7.4.5 Table 7-1: a struct member with a declared in-place
            // initializer (e.g. `int a = 9`) carries that value as its default,
            // so an ambiguous conditional on the enclosing struct resolves to
            // that member default rather than the plain type default.
            let mut initialized = |init: &Expression| {
                let w = value.width.max(1);
                let raw = self.eval_expr_typed(init, w, false);
                let two_state = super::elaborate::is_type_two_state_resolved(
                    &resolved,
                    &self.module.typedef_types,
                );
                let is_real = value.is_real;
                let signed = self.type_is_signed_concrete(&resolved);
                self.fit_local_decl_init(raw, w, &resolved, two_state, is_real, signed)
            };
            let default = if let Some(init) = init { initialized(init) }
            else if matches!(
                &resolved,
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::String,
                    ..
                }
            ) {
                Value::from_string("")
            } else if value.is_real {
                Value::from_f64(0.0)
            } else if super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
                || matches!(&resolved, DataType::TypeReference { name, .. } if self.module.classes.contains_key(&name.name.name))
                || matches!(
                    &resolved,
                    DataType::Simple {
                        kind: crate::ast::types::SimpleType::Chandle,
                        ..
                    }
                )
            {
                Value::zero(value.width)
            } else {
                Value::new(value.width)
            };
            AggregateKind::Scalar { value, default }
        };
        AggregateValue {
            data_type: dt.clone(),
            kind,
        }
    }

    fn snapshot_declared_member(
        &mut self,
        expr: &Expression,
        dt: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
        init: Option<&Expression>,
    ) -> AggregateValue {
        use crate::ast::types::UnpackedDimension as UD;
        if matches!(
            dims.first(),
            Some(UD::Queue { .. } | UD::Unsized(_) | UD::Associative { .. })
        ) && let Some(name) = self.flat_member_name(expr)
        {
            self.ensure_struct_member_coll(&name);
            if matches!(dims.first(), Some(UD::Associative { .. })) {
                let string_keyed = self.string_keyed_dim(&dims[0]);
                let default = self.assoc_default_val(&name);
                let keys = self.assoc_top_level_keys(&name);
                let resolved_elem = self.resolve_dt(dt);
                let leaf_scalar = !matches!(
                    resolved_elem,
                    DataType::Struct(ref su) if Self::spreads_member_wise(su)
                ) && dims.len() == 1;
                let scalar_default = leaf_scalar
                    .then(|| {
                        default.clone().or_else(|| self.coll_missing_elem_value(&name)).unwrap_or_else(|| {
                            let ew = self.assoc_elem_width(&name).unwrap_or(32).max(1);
                            if self.is_assoc_elem_two_state(&name) {
                                Value::zero(ew)
                            } else {
                                Value::new(ew)
                            }
                        })
                    });
                let entries = keys
                    .into_iter()
                    .map(|key| {
                        if let Some(def) = &scalar_default {
                            let val = self
                                .assoc_get_by_canon(&name, &key)
                                .unwrap_or_else(|| def.clone());
                            return (
                                key,
                                AggregateValue {
                                    data_type: dt.clone(),
                                    kind: AggregateKind::Scalar {
                                        value: val,
                                        default: def.clone(),
                                    },
                                },
                            );
                        }
                        let leaf = Self::hier_ident_expr(
                            vec![crate::ast::expr::HierPathSegment {
                                name: crate::ast::Identifier {
                                    name: format!("{name}[{key}]"),
                                    span: expr.span,
                                },
                                selects: Vec::new(),
                                scoped: false,
                            }],
                            expr.span,
                        );
                        (key, self.snapshot_declared_member(&leaf, dt, &dims[1..], init))
                    })
                    .collect();
                return AggregateValue {
                    data_type: dt.clone(),
                    kind: AggregateKind::Assoc {
                        entries,
                        string_keyed,
                        default,
                    },
                };
            }
            let mut indices = vec![(0..self.get_queue_size(&name) as i64).collect()];
            indices.extend(self.member_dim_indices(&dims[1..]).unwrap_or_default());
            return self.snapshot_aggregate_shape(expr, dt, &indices, true, init);
        }
        // §10.9.1: a pattern for a queue or dynamic array member has one
        // element per item.
        if matches!(dims.first(), Some(UD::Queue { .. } | UD::Unsized(_)))
            && let ExprKind::AssignmentPattern(items) = &Self::unparen(expr).kind
        {
            let mut indices = vec![(0..self.pattern_ordered(items).len() as i64).collect()];
            indices.extend(self.member_dim_indices(&dims[1..]).unwrap_or_default());
            return self.snapshot_aggregate_shape(Self::unparen(expr), dt, &indices, true, init);
        }
        let indices = self.member_dim_indices(dims).unwrap_or_default();
        self.snapshot_aggregate_shape(expr, dt, &indices, false, init)
    }

    /// The pattern of the typed pattern `e`, `T'{...}`, when `T` is not
    /// packed. An unpacked target has an equivalent type (§6.22.2), so the
    /// items place as an untyped pattern's; a packed `T'{...}` is a value.
    pub(super) fn unpacked_typed_pattern<'e>(
        &mut self,
        e: &'e Expression,
    ) -> Option<&'e Expression> {
        match &e.kind {
            ExprKind::TypedPattern { ty, pattern } => {
                let packed = match self.resolve_type_op_datatype(ty) {
                    Some(dt) => is_packed(&dt, self),
                    None => is_packed(ty, self),
                };
                if !packed { Some(pattern) } else { None }
            }
            // §10.9.2 / §6.24.1: an unpacked-struct cast with a pattern
            // operand (`T'('{a: 9, b: 10})`) is an equivalent-typed pattern,
            // not a packed value — peel to the pattern so the struct-assign
            // paths below place it memberwise.
            ExprKind::SystemCall(bx_system_call)
                if bx_system_call.args.len() == 2
                    && (bx_system_call.name == "$__xz_type_cast"
                        || bx_system_call.name == "$__xz_named_cast")
                    && crate::compiler::packed_assignment_pattern_plan::has_pattern(&bx_system_call.args[1]) =>
            {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                let dt = self.cast_target_data_type(&args[0]);
                if dt.as_ref().is_some_and(|d| {
                    !crate::compiler::packed_assignment_pattern_plan::is_packed(d, self)
                }) {
                    Some(&args[1])
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// `e`, or its pattern when it is an unpacked typed pattern.
    pub(super) fn unpacked_pattern<'e>(&mut self, e: &'e Expression) -> &'e Expression {
        self.unpacked_typed_pattern(e).unwrap_or(e)
    }

    /// `T'(x)`'s target DataType for `args[0]` of a `$__xz_named_cast` /
    /// `$__xz_type_cast` call: `TypeLiteral(dt)` directly, or the typedef
    /// resolved from a name.
    fn cast_target_data_type(&self, type_expr: &Expression) -> Option<DataType> {
        match &type_expr.kind {
            ExprKind::TypeLiteral(dt) => Some((**dt).clone()),
            _ => self
                .named_cast_key(type_expr)
                .and_then(|k| self.module.typedef_types.get(&k).cloned()),
        }
    }

    /// The element type and unpacked dimensions of the unpacked type `ty`
    /// (an unpacked array typedef, or an unpacked struct).
    pub(super) fn unpacked_type_shape(
        &mut self,
        ty: &DataType,
    ) -> Option<(DataType, Vec<crate::ast::types::UnpackedDimension>)> {
        let mut dims = Vec::new();
        let mut cur = ty.clone();
        for _ in 0..16 {
            let DataType::TypeReference { name, .. } = &cur else {
                break;
            };
            let key = if name.has_scope() {
                name.qualified()
            } else {
                name.name.name.clone()
            };
            let Some(d) = self
                .typedef_unpacked_dims_of(&key)
                .filter(|d| !d.is_empty())
            else {
                break;
            };
            dims.extend(d.iter().cloned());
            let base = if name.has_scope() {
                super::elaborate::lookup_scoped_type(name, &self.module.typedef_types).cloned()
            } else {
                self.lookup_typedef_target(&key)
            };
            cur = base?;
        }
        if dims.is_empty() && self.unpacked_struct_of(&cur).is_none() {
            return None;
        }
        Some((cur, dims))
    }

    /// §10.9: run `f` on storage holding the value of the typed pattern `e`
    /// of an unpacked type `T`, a variable of type `T` initialized with the
    /// pattern, then release it. None for any other expression.
    pub(super) fn with_typed_pattern_storage<R>(
        &mut self,
        e: &Expression,
        f: impl FnOnce(&mut Self, &Expression) -> R,
    ) -> Option<R> {
        let ExprKind::TypedPattern { ty, pattern } = &e.kind else {
            return None;
        };
        self.with_pattern_storage(pattern, ty, e.span, f)
    }

    /// §10.9: run `f` on storage holding the value of `pattern` taken in
    /// the unpacked type `ty` — a variable of type `ty` initialized with
    /// the pattern — then release it. None when `ty` is not an unpacked
    /// aggregate type or the pattern cannot be snapshotted against it.
    /// The snapshot goes through `snapshot_aggregate_operand`, so a
    /// conditional pattern is selected arm by arm, as an assignment's
    /// conditional aggregate is.
    fn with_pattern_storage<R>(
        &mut self,
        pattern: &Expression,
        ty: &DataType,
        span: crate::ast::Span,
        f: impl FnOnce(&mut Self, &Expression) -> R,
    ) -> Option<R> {
        let (dt, dims) = self.unpacked_type_shape(ty)?;
        self.with_formal_value_storage(pattern, &dt, &dims, |sim, name| {
            let held = Self::hier_ident_expr(
                vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: name.to_string(),
                        span,
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span,
            );
            f(sim, &held)
        })
    }

    /// §13.5, §35.6.1: run `f` on private storage holding the value of the
    /// actual `e` copied into a formal declared `dt dims`: a pattern takes
    /// the formal's type, a call or conditional is evaluated once. The
    /// storage is laid out as a variable of that type (leaves `<name>.m`,
    /// `<name>[i].m`), then released. None when `e` cannot be snapshotted
    /// against the formal's type.
    pub(super) fn with_formal_value_storage<R>(
        &mut self,
        e: &Expression,
        dt: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
        f: impl FnOnce(&mut Self, &str) -> R,
    ) -> Option<R> {
        let value =
            self.snapshot_aggregate_operand(e, Some(AggregateContext::Declared(dt, dims)))?;
        self.typed_pattern_seq += 1;
        let name = format!("__xz_typed_pattern_{}__", self.typed_pattern_seq);
        self.store_conditional_aggregate(&name, &value);
        let out = f(self, &name);
        self.release_conditional_aggregate(&name, &value);
        self.typed_pattern_seq -= 1;
        Some(out)
    }

    /// The packed transport value of the typed pattern `e` with an unpacked
    /// struct type, as an unpacked struct return carries it.
    pub(super) fn typed_struct_pattern_value(&mut self, e: &Expression) -> Option<Value> {
        let ExprKind::TypedPattern { ty, .. } = &e.kind else {
            return None;
        };
        let su = self.unpacked_struct_of(ty)?;
        self.with_typed_pattern_storage(e, |sim, held| {
            let ExprKind::Ident(h) = &held.kind else {
                return None;
            };
            sim.pack_unpacked_struct(&h.path[0].name.name, &su)
        })?
    }

    /// The packed transport value of the pattern `pattern` taken in the
    /// unpacked struct type `dt` (§10.9, §13.4.1): a pattern returned from
    /// a function or method of that type, carried as an unpacked struct
    /// return carries a struct variable. None when `dt` is not an unpacked
    /// struct, or carries unpacked dimensions of its own (an array of
    /// structs is a collection return, not a struct return).
    pub(super) fn unpacked_struct_pattern_value(
        &mut self,
        pattern: &Expression,
        dt: &DataType,
    ) -> Option<Value> {
        let su = self.unpacked_struct_of(dt)?;
        let (_, dims) = self.unpacked_type_shape(dt)?;
        if !dims.is_empty() {
            return None;
        }
        self.with_pattern_storage(pattern, dt, pattern.span, |sim, held| {
            let ExprKind::Ident(h) = &held.kind else {
                return None;
            };
            let v = sim.pack_unpacked_struct(&h.path[0].name.name, &su);
            // §7.10, §7.5: queue, dynamic and associative members do not
            // fit the packed transport; they are staged beside it.
            if v.is_some() && sim.struct_colls_possible() {
                sim.stage_ret_struct_colls(held);
            }
            v
        })?
    }

    /// §10.9, §13.4.1: execute `return e` for a pattern `e` returned as an
    /// unpacked array or queue of unpacked structs. The pattern is built in
    /// storage of the return type and that storage is returned, as a
    /// variable of the type is. False for any other return.
    pub(super) fn return_pattern_in_storage(
        &mut self,
        e: &Expression,
        span: crate::ast::Span,
    ) -> bool {
        let e = self.unpacked_pattern(Self::unparen(e));
        if !matches!(
            e.kind,
            ExprKind::AssignmentPattern(_) | ExprKind::Conditional { .. }
        ) || !crate::compiler::packed_assignment_pattern_plan::has_pattern(e)
        {
            return false;
        }
        let Some(dt) = self.return_frame_type() else {
            return false;
        };
        let Some((elem, dims)) = self.unpacked_type_shape(&dt) else {
            return false;
        };
        if dims.is_empty() || self.unpacked_struct_of(&elem).is_none() {
            return false;
        }
        self.with_pattern_storage(e, &dt, e.span, |sim, held| {
            sim.exec_statement(&Statement::new(
                StatementKind::Return(Some(held.clone())),
                span,
            ));
        })
        .is_some()
    }

    /// §13.4.1, §10.10: `return {x, y}` where the return type is an
    /// unpacked array or queue of unpacked structs. Struct elements have no
    /// packed transport, so the concatenation assembles each element
    /// member-by-member into the reserved return store (which survives the
    /// callee frame pop) and records it for the caller's
    /// assignment-consumption. False when the return type is not a struct
    /// collection.
    pub(super) fn return_struct_concat(&mut self, items: Vec<&Expression>) -> bool {
        let Some(dt) = self.return_frame_type() else {
            return false;
        };
        let Some((elem, dims)) = self.unpacked_type_shape(&dt) else {
            return false;
        };
        if dims.is_empty() {
            return false;
        }
        let Some(su) = self.unpacked_struct_of(&elem) else {
            return false;
        };
        let snap = Self::RET_STRUCT_SNAP;
        // Reserve a module-level struct-queue store that outlives the frame,
        // exactly as `snapshot_ret_structs` does for a variable return: a
        // `.size` signal plus real member leaves, so the caller's
        // `copy_whole_queue` → `queue_copy_elem` → `copy_unpacked_struct`
        // copies elements member-by-member (#1875 Part 1 §5c).
        let w = self.array_bounds_opt(snap).map_or(32, |t| t.2);
        self.module.arrays.insert(snap.to_string(), (0, -1, w));
        self.module.dynamic_arrays.insert(snap.to_string());
        self.module.var_decl_types.insert(snap.to_string(), DataType::Struct(su.clone()));
        self.pending_ret_collection = None;
        self.vm_ret_vals = None;
        for (pos, item) in items.iter().enumerate() {
            let src = Self::unparen(item);
            let sname = self
                .queue_actual_storage(src)
                .or_else(|| self.flat_member_name(src));
            let dst = Self::name_with_index(snap, pos as i64);
            if let Some(sname) = sname {
                self.copy_unpacked_struct(&dst, &sname, &su);
            } else {
                // A non-lvalue struct operand (`t',{3,4}`, a call, …):
                // evaluate it as a struct value and spread its members.
                let v = self.eval_expr(src);
                self.spread_into_unpacked_struct(&dst, &su, &v);
            }
        }
        self.set_queue_size(snap, items.len() as u64);
        self.pending_ret_collection = Some(snap.to_string());
        true
    }

    /// Remove what `store_conditional_aggregate` stored for `value`.
    fn release_conditional_aggregate(&mut self, name: &str, value: &AggregateValue) {
        class_metadata!(self.module.var_decl_types, remove(name));
        class_metadata!(self.module.arrays, remove(name));
        class_metadata!(self.module.arrays_2d, remove(name));
        class_metadata!(self.module.arrays_nd, remove(name));
        class_metadata!(self.module.dynamic_arrays, remove(name));
        class_metadata!(self.module.unpacked_decl_dims, remove(name));
        class_metadata!(self.module.descending_arrays, remove(name));
        class_metadata!(self.module.associative_arrays, remove(name));
        class_metadata!(self.module.assoc_defaults, remove(name));
        match &value.kind {
            AggregateKind::Scalar { .. } => {
                self.sig_remove(name);
            }
            AggregateKind::Struct(fields) => {
                for (field, value) in fields {
                    self.release_conditional_aggregate(&format!("{name}.{field}"), value);
                }
            }
            AggregateKind::Assoc { entries, .. } => {
                // §7.8/§10.9: drop the assoc-table entries (keyed scalars,
                // evaluated_default and any compound-member prefixes). Without
                // this the `AssocTable` behind every temporary associative
                // aggregate is never cleared and leaks (#1874 Part 2).
                self.assoc_clear(name, true);
                for (key, child) in entries {
                    self.release_conditional_aggregate(&format!("{name}[{key}]"), child);
                }
            }
            AggregateKind::Array {
                indices,
                values,
                dynamic,
            } => {
                if *dynamic {
                    self.sig_remove(&Self::name_with_suffix(name, ".size"));
                }
                for (i, child) in indices.iter().zip(values) {
                    self.release_conditional_aggregate(&format!("{name}[{i}]"), child);
                }
            }
        }
    }

    fn store_conditional_aggregate(&mut self, name: &str, value: &AggregateValue) {
        class_metadata!(
            self.module.var_decl_types,
            insert(name.into(), value.data_type.clone())
        );
        class_metadata!(self.module.arrays, remove(name));
        class_metadata!(self.module.arrays_2d, remove(name));
        class_metadata!(self.module.arrays_nd, remove(name));
        class_metadata!(self.module.dynamic_arrays, remove(name));
        class_metadata!(self.module.unpacked_decl_dims, remove(name));
        class_metadata!(self.module.descending_arrays, remove(name));
        match &value.kind {
            AggregateKind::Scalar { value, .. } => {
                // §10.10: storing an element must update its live member cells,
                // including change notification. Temporaries and queue leaves
                // without registered cells retain their map-backed storage.
                if self.signal_name_to_id.contains_key(name)
                    || resolve_array_elem_id(name, &self.array_first_id).is_some()
                    || resolve_nd_array_elem_id(name, &self.array_nd_first_id).is_some()
                {
                    self.set_signal_value_by_name(name, value.clone());
                } else {
                    self.sig_insert(name.into(), value.clone());
                }
            }
            AggregateKind::Struct(fields) => {
                for (field, value) in fields {
                    self.store_conditional_aggregate(&format!("{name}.{field}"), value);
                }
            }
            AggregateKind::Assoc {
                entries,
                string_keyed,
                default,
            } => {
                class_metadata!(
                    self.module.associative_arrays,
                    insert(name.into(), *string_keyed)
                );
                self.assoc_clear(name, true);
                if let Some(default) = default {
                    let fitted = self.fit_assoc_elem_val(name, default.clone());
                    self.assoc_table_or_default(name).evaluated_default = Some(fitted);
                } else {
                    class_metadata!(self.module.assoc_defaults, remove(name));
                }
                for (key, child) in entries {
                    let elem = format!("{name}[{key}]");
                    if let AggregateKind::Scalar { value, .. } = &child.kind {
                        self.assoc_set_by_canon(name, key, value.clone());
                        continue;
                    }
                    self.store_conditional_aggregate(&elem, child);
                    if let Some(ak) = self.assoc_key_from_canon(name, key) {
                        self.assoc_mark_compound(name, ak, elem.clone());
                    }
                }
            }
            AggregateKind::Array {
                indices,
                values,
                dynamic,
            } => {
                let width = super::elaborate::resolve_type_width(
                    &value.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1);
                let mut shape = vec![(
                    *indices.first().unwrap_or(&0),
                    *indices.last().unwrap_or(&-1),
                )];
                let mut child = values.first();
                while let Some(AggregateValue {
                    kind:
                        AggregateKind::Array {
                            indices,
                            values,
                            dynamic: false,
                        },
                    ..
                }) = child
                {
                    shape.push((
                        *indices.first().unwrap_or(&0),
                        *indices.last().unwrap_or(&-1),
                    ));
                    child = values.first();
                }
                class_metadata!(
                    self.module.unpacked_decl_dims,
                    insert(name.to_string(), shape.clone())
                );
                if shape[0].0 > shape[0].1 {
                    class_metadata!(self.module.descending_arrays, insert(name.into()));
                }
                let bounds = |(l, r): (i64, i64)| (l.min(r), l.max(r));
                if *dynamic || shape.len() == 1 {
                    let (lo, hi) = bounds(shape[0]);
                    class_metadata!(self.module.arrays, insert(name.into(), (lo, hi, width)));
                } else if shape.len() == 2 {
                    class_metadata!(
                        self.module.arrays_2d,
                        insert(name.into(), (bounds(shape[0]), bounds(shape[1]), width))
                    );
                } else {
                    class_metadata!(
                        self.module.arrays_nd,
                        insert(
                            name.into(),
                            (shape.iter().copied().map(bounds).collect(), width),
                        )
                    );
                }
                if *dynamic {
                    class_metadata!(self.module.dynamic_arrays, insert(name.into()));
                    self.set_queue_size(name, values.len() as u64);
                }
                for (i, child) in indices.iter().zip(values) {
                    self.store_conditional_aggregate(&format!("{name}[{i}]"), child);
                }
            }
        }
    }
}
