//! Unpacked concatenation operands and sized `new` of dynamic arrays and their rows.

use super::*;

impl Simulator {
    /// §10.10/§11.4.12: the elements an unpacked-array concatenation's
    /// operands contribute, in order — a queue / array operand (bare, an
    /// object member, a struct member reached through any selects, an
    /// associative element that is itself a collection) or a slice contributes
    /// its elements. Expand a fixed row only for a non-array element type.
    /// Under §10.10.3 nested braces form one self-determined vector or string.
    #[inline(never)]
    pub(in crate::compiler::simulator) fn unpacked_concat_operand_values<'e>(
        &mut self,
        items: Vec<&'e Expression>,
        expand_rows: bool,
        mut first_row: Option<(&'e Expression, super::unpacked_slices::UnpackedLayout<'e>)>,
    ) -> Vec<Value> {
        let mut all_vals: Vec<Value> = Vec::new();
        for (position, expr) in items.into_iter().enumerate() {
            // §10.10, §13.4.1: a call returning an unpacked array contributes
            // the elements it returns, in order (the call runs once).
            if matches!(expr.kind, ExprKind::Call { .. })
                && let Some(src) = self.ret_collection_operand(expr)
            {
                if let Some(src) = src.filter(|s| !self.is_associative_array(s)) {
                    for j in 0..self.get_queue_size(&src) {
                        if let Some(v) = self.get_signal_value_by_name(&format!("{src}[{j}]")) {
                            all_vals.push(v);
                        }
                    }
                }
                continue;
            }
            if expand_rows
                && let Some(row) = if first_row
                    .as_ref()
                    .is_some_and(|(e, _)| std::ptr::eq(*e, expr))
                {
                    // A preceding operand can change an object's receiver.
                    first_row
                        .take()
                        .filter(|(_, row)| position == 0 || !row.object_member())
                        .map(|(_, row)| row)
                        .or_else(|| self.fixed_row_concat_shape(expr))
                } else {
                    self.fixed_row_concat_shape(expr)
                }
            {
                self.append_fixed_row_concat_values(row, &mut all_vals);
                continue;
            }
            // A queue/array operand — bare (`q`), an instance-
            // scoped member (`obj.q`, `arr[i].q`), or a nested
            // assoc-of-queue element (`assoc[key]`) —
            // contributes each of its elements in order.
            let qn = self.array_operand_name(expr).or_else(|| {
                self.nested_index_name(expr)
                    .filter(|cn| self.has_dynamic_array(cn))
            });
            if let Some(ename) = qn {
                let lo = self.array_bounds_opt(&ename).map_or(0, |a| a.0);
                let mut idx: Vec<i64> = (lo..lo + self.get_queue_size(&ename) as i64).collect();
                if self.is_descending_array(&ename) {
                    idx.reverse();
                }
                for j in idx {
                    if let Some(v) = self.get_signal_value_by_name(&format!("{}[{}]", ename, j)) {
                        all_vals.push(v);
                    }
                }
                continue;
            }
            // §10.10.1: a typed unpacked-array assignment pattern
            // (`AI3'{5, 6, 7}`) contributes its element values in order, as
            // an array operand's elements do. Holding it in pattern storage
            // types the items in the declared type and lays the leaves out
            // like an array variable, so each is read back by name. Without
            // this arm a typed pattern fell through to its packed value and
            // collapsed to a single scalar (#1875).
            if let ExprKind::TypedPattern { ty, .. } = &expr.kind
                && let Some((dt, dims)) = self.unpacked_type_shape(ty)
                && let Some(idx_lists) = self.member_dim_indices(&dims)
                && self
                    .with_formal_value_storage(expr, &dt, &dims, |sim, name| {
                        let total: u64 = idx_lists.iter().map(|l| l.len() as u64).product();
                        for j in 0..total {
                            if let Some(v) =
                                sim.get_signal_value_by_name(&format!("{name}[{j}]"))
                            {
                                all_vals.push(v);
                            }
                        }
                    })
                    .is_some()
            {
                continue;
            }
            if let ExprKind::RangeSelect { expr: base, .. } = &expr.kind {
                // A computed object receiver must be resolved only once.
                let computed = Self::recv_chain_call(base).is_some();
                if !computed && self.append_fixed_slice_concat_values(expr, &mut all_vals) {
                    continue;
                }
                if let Some((values, _)) = self.collection_slice_values(expr) {
                    all_vals.extend(values);
                    continue;
                }
            }
            // §10.10, §11.4.11, §6.24.1: a conditional choosing between two
            // array operands contributes the chosen operand's elements, and a
            // cast of an array operand to an unpacked array type
            // (`row_t'(src[1])`) contributes its operand's. An ambiguous
            // condition keeps the value path below.
            if let Some(inner) = self.unpacked_concat_inner_operand(expr) {
                let vals = self.unpacked_concat_operand_values(vec![inner], expand_rows, None);
                all_vals.extend(vals);
                continue;
            }
            if self.append_member_array_concat_values(expr, &mut all_vals) {
                continue;
            }
            all_vals.push(self.eval_expr(expr));
        }
        all_vals
    }

    /// §10.10.3: the items of an unpacked array concatenation, with each
    /// braced item that holds a queue or unpacked array operand replaced by
    /// its own items. Any other braced item is a vector or string
    /// concatenation (§11.4.12), one element.
    pub(in crate::compiler::simulator) fn splice_array_braces<'e>(
        &mut self,
        exprs: &'e [Expression],
        out: &mut Vec<&'e Expression>,
    ) {
        for e in exprs {
            match &e.kind {
                ExprKind::Concatenation(inner) if self.braces_hold_array(inner) => {
                    self.splice_array_braces(inner, out)
                }
                _ => out.push(e),
            }
        }
    }

    /// Whether braced items hold, at any depth, a queue or unpacked array
    /// operand, a slice of one or a call returning one: an operand no vector
    /// concatenation takes. Decided without evaluating anything: an operand
    /// with a side effect (`m[i++]`, a call returning no collection) counts
    /// as a vector operand.
    fn braces_hold_array(&mut self, exprs: &[Expression]) -> bool {
        exprs.iter().any(|e| match &e.kind {
            ExprKind::Concatenation(inner) => self.braces_hold_array(inner),
            ExprKind::Call { func, .. } => self.call_returns_collection(func),
            ExprKind::RangeSelect { expr: base, .. } => match &base.kind {
                ExprKind::Ident(h) => {
                    let n = self.resolve_hier_name(h).into_owned();
                    let n = self.instance_assoc_member(&n).unwrap_or(n);
                    self.has_array_entry(&n)
                }
                _ => false,
            },
            _ if !Self::cond_expr_is_effect_free(e, false) => false,
            _ => {
                self.array_operand_name(e).is_some()
                    || self
                        .nested_index_name(e)
                        .is_some_and(|n| self.has_dynamic_array(&n))
            }
        })
    }

    /// `e` with each index expression that has a side effect evaluated now,
    /// once, left to right, and replaced by a literal of its value, and with
    /// a call that returns the object a member is read from (`get().ql`) made
    /// now and replaced by a literal of the handle. The operand then names
    /// the same element however often it is looked up and read (§11.3.2).
    /// `None` when a side effect sits anywhere else, or when an index with
    /// one names `$` or has a real value.
    pub(in crate::compiler::simulator) fn freeze_side_effect_indices(
        &mut self,
        e: &Expression,
    ) -> Option<Expression> {
        if Self::cond_expr_is_effect_free(e, false) {
            return Some(e.clone());
        }
        let mut out = e.clone();
        match &mut out.kind {
            ExprKind::Index { expr, index } => {
                **expr = self.freeze_side_effect_indices(expr)?;
                if !Self::cond_expr_is_effect_free(index, false) {
                    **index = self.freeze_index(index)?;
                }
            }
            ExprKind::MemberAccess { expr, .. } => {
                **expr = match self.freeze_side_effect_indices(expr) {
                    Some(f) => f,
                    None => self.freeze_handle_receiver(expr)?,
                };
            }
            ExprKind::Paren(expr) => {
                **expr = self.freeze_side_effect_indices(expr)?;
            }
            ExprKind::Ident(h) => {
                for sel in h.path.iter_mut().flat_map(|seg| seg.selects.iter_mut()) {
                    if !Self::cond_expr_is_effect_free(sel, false) {
                        *sel = self.freeze_index(sel)?;
                    }
                }
                h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                h.cached_resolved_name = crate::ast::cache::NameCache::new();
            }
            _ => return None,
        }
        Some(out)
    }

    /// A literal of the index `index`, evaluated now. `None` when it names
    /// `$`, which only the reader of its collection binds, or is real.
    fn freeze_index(&mut self, index: &Expression) -> Option<Expression> {
        if Self::expr_contains_dollar(index) {
            return None;
        }
        let v = self.eval_expr(index);
        Self::value_literal(&v, index.span)
    }

    /// The receiver `e` of a member access when it is a call whose declared
    /// return type is a class (`get()` of `get().ql`): the call is made now
    /// and replaced by a literal of the handle it returns, which the member
    /// lookup and read take as that object. `None` for any other receiver.
    fn freeze_handle_receiver(&mut self, e: &Expression) -> Option<Expression> {
        let call = Self::unparen(e);
        let ExprKind::Call { func, .. } = &call.kind else {
            return None;
        };
        let DataType::TypeReference { name, .. } = self.call_return_type(func)? else {
            return None;
        };
        let tn = self
            .resolve_type_param_binding(&name.name.name)
            .unwrap_or_else(|| name.name.name.clone());
        self.resolved_class_key(&tn)?;
        let h = self.eval_expr(call);
        Self::value_literal(&h, e.span)
    }

    /// A sized literal of `v`'s bits, width and signedness, x and z bits
    /// included. `None` for a real value.
    fn value_literal(v: &Value, span: crate::ast::Span) -> Option<Expression> {
        if v.is_real || v.width == 0 {
            return None;
        }
        let (base, value) = if v.has_xz() {
            (NumberBase::Binary, v.to_bin_string())
        } else {
            (NumberBase::Hex, v.to_hex_string())
        };
        Some(Expression::new(
            ExprKind::Number(NumberLiteral::Integer {
                size: Some(v.width),
                signed: v.is_signed,
                base,
                value,
                cached_val: crate::ast::cache::LiteralCache::new(None),
            }),
            span,
        ))
    }

    /// The array operand that a conditional or an unpacked-array cast item
    /// of an unpacked concatenation stands for; `None` for any other item.
    /// Only the condition is evaluated.
    fn unpacked_concat_inner_operand<'e>(&mut self, e: &'e Expression) -> Option<&'e Expression> {
        match &e.kind {
            ExprKind::Paren(inner) => self.unpacked_concat_inner_operand(inner),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } if self.concat_array_operand_like(then_expr)
                && self.concat_array_operand_like(else_expr) =>
            {
                match self.eval_expr(condition).is_nonzero()? {
                    true => Some(Self::unparen(then_expr)),
                    false => Some(Self::unparen(else_expr)),
                }
            }
            ExprKind::SystemCall { name, args }
                if name == "$__xz_named_cast"
                    && args.len() == 2
                    && matches!(&args[0].kind, ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty()
                        && {
                            let class = self
                                .class_context_stack
                                .last()
                                .and_then(|c| c.as_deref())
                                .unwrap_or("");
                            Self::typedef_dims_via_tables(&self.module, class, &h.path[0].name.name)
                                .is_some()
                        })
                    && self.concat_array_operand_like(&args[1]) =>
            {
                Some(Self::unparen(&args[1]))
            }
            _ => None,
        }
    }

    /// Whether `e` names an array operand of an unpacked concatenation (a
    /// collection, a fixed array or one of its rows), without evaluating it.
    fn concat_array_operand_like(&mut self, e: &Expression) -> bool {
        let e = Self::unparen(e);
        self.fixed_row_concat_shape(e).is_some()
            || self.array_operand_name(e).is_some()
            || self.unpacked_concat_inner_operand_shape(e)
    }

    /// A nested conditional or cast of array operands, checked without
    /// evaluating its condition.
    fn unpacked_concat_inner_operand_shape(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                self.concat_array_operand_like(then_expr)
                    && self.concat_array_operand_like(else_expr)
            }
            _ => false,
        }
    }

    /// The size and optional source of a §7.5.1 dynamic-array constructor:
    /// `new[n]` parses as `Call{Ident(new), [n]}` and `new[n](src)` as
    /// `Call{Call{Ident(new), [n]}, [src]}`. `None` for any other expression.
    pub(in crate::compiler::simulator) fn sized_new_parts(
        rvalue: &Expression,
    ) -> Option<(&Expression, Option<&Expression>)> {
        let is_new = |e: &Expression| {
            matches!(&e.kind,
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new")
        };
        match &rvalue.kind {
            ExprKind::Call { func, args } if is_new(func) && !args.is_empty() => {
                Some((&args[0], None))
            }
            ExprKind::Call { func, args } => match &func.kind {
                ExprKind::Call {
                    func: inner,
                    args: iargs,
                } if is_new(inner) && !iargs.is_empty() => Some((&iargs[0], args.first())),
                _ => None,
            },
            _ => None,
        }
    }

    /// Leaf width of the class member `<h>#d` declared with dynamic or
    /// queue rows (`T d[][]`, `T d[][$]`), when `name` is that member.
    pub(in crate::compiler::simulator) fn class_dyn_row_width(&self, name: &str) -> Option<u32> {
        let (h, prop) = name.split_once('#')?;
        if prop.contains('[') || prop.contains('.') {
            return None;
        }
        let handle = h.parse::<usize>().ok()?;
        let cd = self.class_prop_declarer(handle, prop)?;
        let tail = cd.dynamic_tail_properties.get(prop)?;
        matches!(
            tail.first(),
            Some(
                crate::ast::types::UnpackedDimension::Unsized(_)
                    | crate::ast::types::UnpackedDimension::Queue { .. }
            )
        )
        .then(|| {
            self.spec_member_elem_width(&cd, handle, prop)
                .or_else(|| cd.queue_properties.get(prop).map(|&(w, _)| w))
                .unwrap_or(32)
                .max(1)
        })
    }

    /// Drop every element of the row collection `row` (`<h>#d[i]`).
    pub(in crate::compiler::simulator) fn clear_dyn_row(&mut self, row: &str) {
        if self.has_extra_class_colls
            && let Some((h, rel)) = self.parse_class_extra_coll(row)
            && let Some(inst) = self.heap[h].as_deref_mut()
            && let Some(ec) = inst.extra_coll_mut(rel)
        {
            let ext = ec.rows_external;
            if let super::class_state::ObjectCollection::Seq(q) = &mut ec.data {
                q.clear();
            }
            if ext {
                self.clear_extra_coll_subtree(row, 0);
            }
            return;
        }
        for key in self.sig_keys_with_elem_prefix(&format!("{}[", row)) {
            self.sig_remove(&key);
        }
    }

    /// Prune per-object `extra` child rows at index `>= keep` under `root`
    /// (`{h}#<rel>`). When `keep == 0`, drops every descendant under `{rel}[`.
    pub(in crate::compiler::simulator) fn clear_extra_coll_subtree(
        &mut self,
        root: &str,
        keep: u64,
    ) {
        let Some((h, rel)) = self.parse_owned_class_rel(root) else {
            return;
        };
        let Some(inst) = self.heap.get_mut(h).and_then(Option::as_deref_mut) else {
            return;
        };
        let prefix = format!("{rel}[");
        if keep == 0 {
            inst.extra_retain(|k| k.starts_with(&prefix));
        } else {
            let drop_keys: Vec<String> = inst
                .extra_colls()
                .keys()
                .filter(|k| {
                    k.strip_prefix(&prefix)
                        .and_then(|rest| rest.split(']').next())
                        .and_then(|i| i.parse::<u64>().ok())
                        .is_some_and(|i| i >= keep)
                })
                .cloned()
                .collect();
            if !drop_keys.is_empty() {
                inst.extra_retain(|k| drop_keys.iter().any(|d| d == k));
            }
        }
    }

    /// Row key for `d[i] = new[n]` when the row's element type is not a class
    /// handle (§7.5.1). Class properties use [`class_array_of_coll_key`]; module
    /// or automatic locals use the same storage keys as reads.
    pub(in crate::compiler::simulator) fn sized_new_row_lvalue(
        &mut self,
        lvalue: &Expression,
    ) -> Option<String> {
        let ExprKind::Index { expr: base, index } = &lvalue.kind else {
            return None;
        };
        if self.lvalue_container_kind(lvalue).is_some() {
            return None;
        }
        let key = match &base.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                self.resolve_locator_storage(&self.resolve_hier_name(h))
            }
            _ => self.expr_assoc_name(base)?,
        };
        if !self.has_dynamic_array(&key)
            && self.class_dyn_row_width(&key).is_none()
            && self
                .coll_shape_at(&key)
                .is_none_or(|(shape, _)| shape.dims.len() < 2)
        {
            return None;
        }
        let dt = self
            .class_member_coll_type(&key)
            .or_else(|| self.module.var_decl_types.get(&key))?;
        let resolved_dt =
            super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        if matches!(resolved_dt, DataType::TypeReference { .. })
            && !(self.is_class_type(resolved_dt)
                && self.coll_shape_at(&key).is_some_and(|(shape, depth)| {
                    matches!(
                        shape.dims.get(depth + 1),
                        Some(super::elaborate::Dim::Dyn | super::elaborate::Dim::Queue)
                    )
                }))
        {
            return None;
        }
        // Associative outers (`int aa[string][]`) are sized by the caller's
        // collection `new[n]` store; the early row path only runs `fill_sized_new`
        // after `ensure_row`, which does not allocate a missing assoc entry.
        if self.is_associative_array(&key) {
            return None;
        }
        let i = self.eval_expr(index).to_i64()?;
        Some(format!("{}[{}]", key, i))
    }

    /// Declared element type stored per-object on a struct-member collection
    /// (`{h}#st.d`, its rows), mirroring `module.var_decl_types`.
    fn extra_elem_dt(&self, name: &str) -> Option<crate::ast::types::DataType> {
        let (h, rel) = self.parse_owned_class_rel(name)?;
        self.heap
            .get(h)
            .and_then(Option::as_deref)
            .and_then(|i| i.extra_coll(rel))
            .and_then(|ec| ec.elem_dt.clone())
    }

    /// The declared associative tail below a dynamic outer array, scoped to
    /// a local, object property, or unpacked-struct member (§7.4.5).
    #[cold]
    pub(in crate::compiler::simulator) fn dynamic_assoc_decl(
        &self,
        name: &str,
    ) -> Option<(DataType, Vec<crate::ast::types::UnpackedDimension>)> {
        if let Some(tail) = self.dynamic_assoc_dims.get(name) {
            let dt = self
                .module
                .var_decl_types
                .get(name)
                .cloned()
                .or_else(|| self.extra_elem_dt(name))
                .or_else(|| self.class_member_coll_type(name).cloned())?;
            return Some((dt, tail.clone()));
        }
        if let Some((h, prop)) = name.split_once('#')
            && let Ok(handle) = h.parse::<usize>()
            && let Some(cd) = self.class_prop_declarer(handle, prop)
            && let Some(tail) = cd.dynamic_assoc_properties.get(prop)
        {
            return Some((cd.property_types.get(prop)?.clone(), tail.clone()));
        }
        if !name.contains('.') {
            return None;
        }
        let (dt, dims, selected) = self.struct_member_path_decl(name)?;
        (selected == 0
            && matches!(
                dims.first(),
                Some(crate::ast::types::UnpackedDimension::Unsized(_))
            )
            && dims.len() > 1
            && dims[1..]
                .iter()
                .all(|d| matches!(d, crate::ast::types::UnpackedDimension::Associative { .. })))
        .then(|| (dt, dims[1..].to_vec()))
    }

    /// Register a row's declared key type; metadata alone creates no AA entry.
    #[cold]
    pub(in crate::compiler::simulator) fn register_dynamic_assoc_tail(
        &mut self,
        name: &str,
        dt: &DataType,
        tail: &[crate::ast::types::UnpackedDimension],
    ) {
        let Some(crate::ast::types::UnpackedDimension::Associative { data_type, .. }) =
            tail.first()
        else {
            return;
        };
        let w = resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        )
        .max(1);
        self.register_coll_name(
            name,
            StructCollKind::Assoc,
            w,
            self.string_keyed_dim(&tail[0]),
        );
        let (index, key_type) = super::elaborate::assoc_key_type_info(
            data_type.as_deref(),
            &self.module.parameters,
            &self.module.typedefs,
            &self.module.typedef_types,
        );
        // A struct-member owned dynamic-of-assoc row (`{h}#st.d[i]`) stores its
        // element type per-object (so `dynamic_assoc_decl` re-derivation on
        // resize works) and its key width on the row's `assoc_index_width`
        // instead of landing owned keys in `var_decl_types`,
        // `assoc_index_widths`, or `assoc_key_type_names`.
        let owned = self
            .parse_owned_class_rel(name)
            .map_or(false, |(_, rel)| !rel.ends_with(']') || self.parse_class_extra_assoc_row(name));
        if owned
            && let Some((h, rel)) = self.parse_owned_class_rel(name)
            && let Some(inst) = self.heap[h].as_deref_mut()
            && let Some(ec) = inst.extra_coll_mut(rel)
        {
            ec.elem_dt = Some(dt.clone());
            if ec.assoc_index_width.is_none() && index.is_some() {
                ec.assoc_index_width = index;
            }
            return;
        }
        if let Some(index) = index {
            class_metadata!(
                self.module.assoc_index_widths,
                insert(name.to_string(), index)
            );
        }
        if let Some(key_type) = key_type {
            class_metadata!(
                self.module.assoc_key_type_names,
                insert(name.to_string(), key_type)
            );
        }
        class_metadata!(
            self.module.var_decl_types,
            insert(name.to_string(), dt.clone())
        );
        class_metadata!(
            self.dynamic_assoc_dims,
            insert(name.to_string(), tail.to_vec())
        );
    }

    /// Discard rows outside the retained prefix, including every nested key
    /// and its runtime metadata. Reallocation must not resurrect old entries.
    #[cold]
    pub(in crate::compiler::simulator) fn clear_dynamic_assoc_rows(
        &mut self,
        root: &str,
        keep: u64,
    ) {
        let prefix = format!("{}[", root);
        let discard = |key: &str| {
            key.strip_prefix(&prefix)
                .and_then(|rest| rest.split(']').next())
                .and_then(|i| i.parse::<u64>().ok())
                .is_some_and(|i| i >= keep)
        };
        use crate::compiler::simulator::heap_gc::{ClassMetadataField, StorageOwner};
        // A per-object `rows_external && rows_assoc` Dynamic parent (`{h}#st.d`)
        // keeps its element rows as per-object Assoc collections in the same
        // instance `extra` map (`st.d[i]`), so a shrink must reset those rows
        // directly; they never landed in the global signals/metadata tables.
        if let Some((h, rel)) = self.parse_owned_class_rel(root)
            && !rel.ends_with(']')
            && let Some(inst) = self.heap[h].as_deref()
            && let Some(p) = inst.extra_coll(rel)
            && p.rows_external
            && p.rows_assoc
        {
            self.clear_extra_coll_subtree(root, keep);
            return;
        }
        if let Some(owner) = StorageOwner::of(root) {
            self.release_owned_collection_rows(owner, discard);
            return;
        }
        for key in self.sig_keys_with_elem_prefix(&prefix) {
            if discard(&key) {
                // AA leaves are created in the runtime map, never allocated
                // compact-table signal IDs; deleting the map entry is final.
                debug_assert!(!self.signal_name_to_id.contains_key(key.as_str()));
                self.sig_remove(&key);
                self.widths.remove(&key);
            }
        }
        let metadata = &mut self.class_metadata_keys;
        macro_rules! discard_rows {
            ($($kind:ident => $first:ident$(.$field:ident)*),* $(,)?) => {
                $(self.$first$(.$field)*.retain(|key, _| {
                    if discard(key) {
                        metadata.forget(ClassMetadataField::$kind, key);
                        false
                    } else {
                        true
                    }
                });)*
            };
        }
        discard_rows!(
            ModuleAssociativeArrays => module.associative_arrays,
            ModuleAssocIndexWidths => module.assoc_index_widths,
            ModuleAssocKeyTypeNames => module.assoc_key_type_names,
            ModuleAssocElemWidths => module.assoc_elem_widths,
            ModuleVarDeclTypes => module.var_decl_types,
            DynamicAssocDims => dynamic_assoc_dims,
            AssocTables => assoc_tables,
        );
    }

    /// §7.5.1: size the dynamic array stored at `name` to `new[n_expr]`,
    /// copying min(n, src.size()) elements from `src_expr` (`new[n](src)`)
    /// and giving the rest the element type's default.
    #[inline(never)]
    pub(in crate::compiler::simulator) fn fill_sized_new(
        &mut self,
        name: &str,
        n_expr: &Expression,
        src_expr: Option<&Expression>,
    ) {
        const MAX_DYN_ARRAY_SIZE: u64 = 1 << 28;
        let nv = self.eval_expr(n_expr);
        if nv.has_xz() {
            self.emit_severity_text(
                "Error",
                &format!("Invalid X/Z size in new[] for '{}'", name),
            );
            return;
        }
        if nv.is_signed && nv.to_i64().is_some_and(|i| i < 0) {
            self.emit_severity_text(
                "Error",
                &format!("Negative size in new[] for '{}'", name),
            );
            return;
        }
        let Some(n) = nv.to_u64() else {
            self.emit_severity_text(
                "Error",
                &format!("Invalid negative or out-of-range size in new[] for '{}'", name),
            );
            return;
        };
        if n > MAX_DYN_ARRAY_SIZE {
            self.emit_severity_text(
                "Error",
                &format!("Dynamic array size {} in new[] for '{}' exceeds limit", n, name),
            );
            return;
        }
        // Snapshot fixed/row/slice/call/concat/pattern sources BEFORE modifying `name`
        // (and evaluate any impure index in `mat[f_idx()]` ONCE).
        let mut pre_vals: Option<Vec<Value>> = None;
        let mut pre_default_broadcast: Option<Value> = None;
        let mut resolved_dyn_src: Option<String> = None;
        let mut evaluated_src = false;
        if let Some(se) = src_expr {
            let pat_se = self.unpacked_pattern(se);
            match &pat_se.kind {
                ExprKind::Concatenation(parts)
                    if !self.has_array_2d_or_nd(name) =>
                {
                    // §10.10.3: preserve nested braces as self-determined expressions.
                    let items: Vec<&Expression> = parts.iter().collect();
                    pre_vals = Some(self.unpacked_concat_operand_values(items, true, None));
                    evaluated_src = true;
                }
                ExprKind::AssignmentPattern(items) => {
                    evaluated_src = true;
                    if items.len() == 1
                        && let crate::ast::expr::AssignmentPatternItem::Default(de) = &items[0]
                    {
                        pre_default_broadcast = Some(self.eval_expr(de));
                    } else if let Some(dt) = self.module.var_decl_types.get(name).cloned()
                        && n <= (1 << 20)
                    {
                        let indices: Vec<i64> = (0..n as i64).collect();
                        let elems: Vec<Option<Expression>> = self
                            .pattern_elems_for_type(items, &indices, &dt)
                            .into_iter()
                            .map(|o| o.cloned())
                            .collect();
                        let mut vals = Vec::with_capacity(elems.len());
                        for eopt in elems {
                            if let Some(e) = eopt {
                                vals.push(self.eval_expr(&e));
                            } else {
                                vals.push(Value::zero(32));
                            }
                        }
                        pre_vals = Some(vals);
                    } else {
                        let mut vals = Vec::with_capacity(items.len().min(n as usize));
                        for item in items.iter().take(n as usize) {
                            vals.push(self.eval_expr(item.expr()));
                        }
                        pre_vals = Some(vals);
                    }
                }
                ExprKind::RangeSelect { .. } => {
                    evaluated_src = true;
                    let mut vals = Vec::new();
                    if self.append_fixed_slice_concat_values(pat_se, &mut vals) {
                        pre_vals = Some(vals);
                    } else if let Some((svals, _)) = self.collection_slice_values(pat_se) {
                        pre_vals = Some(svals);
                    }
                }
                ExprKind::Call { .. } => {
                    evaluated_src = true;
                    if let Some(Some(ret_src)) = self.ret_collection_operand(pat_se) {
                        if !self.is_associative_array(&ret_src) {
                            let sz = self.get_queue_size(&ret_src);
                            let mut vals = Vec::with_capacity(sz.min(n) as usize);
                            for i in 0..sz.min(n) {
                                let v = self
                                    .get_signal_value_by_name(&format!("{ret_src}[{i}]"))
                                    .unwrap_or_else(|| Value::zero(32));
                                vals.push(v);
                            }
                            pre_vals = Some(vals);
                        }
                    } else {
                        pre_default_broadcast = Some(self.eval_expr(pat_se));
                    }
                }
                ExprKind::Index { expr: base, index } => {
                    // Check fixed/dyn row (`mat2[1]`, `mat[f_idx()]`, `d[1]`) evaluating `index` ONCE.
                    let base_ident = match &Self::unparen(base).kind {
                        ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                            if h.path.len() > 1 {
                                self.expr_assoc_name(base)
                                    .unwrap_or_else(|| self.resolve_hier_name(h).into_owned())
                            } else {
                                self.resolve_locator_storage(&self.resolve_hier_name(h))
                            }
                        }
                        _ => String::new(),
                    };
                    if !base_ident.is_empty()
                        && let Some(((lo1, hi1), (lo2, hi2), w)) = self.array_2d_opt(&base_ident)
                    {
                        evaluated_src = true;
                        let iv = self.eval_expr(index).to_index();
                        let dyn_rows = self.has_dynamic_array(&base_ident);
                        let valid_row = iv.filter(|&r| {
                            if dyn_rows {
                                r >= 0 && (r as u64) < self.get_queue_size(&base_ident)
                            } else {
                                (lo1.min(hi1)..=lo1.max(hi1)).contains(&r)
                            }
                        });
                        if let Some(ridx) = valid_row {
                            let col_desc = self
                                .unpacked_decl_dims_opt(&base_ident)
                                .and_then(|dd| dd.get(1))
                                .is_some_and(|&(l, r)| l > r);
                            let cmin = lo2.min(hi2);
                            let cmax = lo2.max(hi2);
                            let ccount = (cmax - cmin + 1).max(0) as u64;
                            let take = ccount.min(n);
                            let mut vals = Vec::with_capacity(take as usize);
                            for k in 0..take {
                                let cidx = if col_desc { cmax - k as i64 } else { cmin + k as i64 };
                                let v = self
                                    .get_signal_value_by_name(&format!("{}[{}][{}]", base_ident, ridx, cidx))
                                    .unwrap_or_else(|| Value::zero(w.max(1)));
                                vals.push(v);
                            }
                            pre_vals = Some(vals);
                        } else {
                            pre_vals = Some(Vec::new());
                        }
                    } else if let Some(cand) = self
                        .class_array_of_coll_key(pat_se)
                        .or_else(|| {
                            Self::cond_expr_is_effect_free(pat_se, false)
                                .then(|| self.flat_member_name(pat_se))
                                .flatten()
                        })
                        .filter(|sn| self.has_dynamic_array(sn.as_str()))
                    {
                        resolved_dyn_src = Some(cand);
                    } else if !base_ident.is_empty()
                        && let Some(ridx) = self.eval_expr(index).to_index()
                    {
                        let cand = format!("{base_ident}[{ridx}]");
                        if self.has_dynamic_array(&cand) {
                            resolved_dyn_src = Some(cand);
                        } else {
                            // Snapshot scalar element? Let normal fallback handle unless it's a scalar broadcast.
                            evaluated_src = true;
                            pre_default_broadcast = self
                                .get_signal_value_by_name(&cand)
                                .or_else(|| Some(Value::new(32)));
                        }
                    }
                }
                ExprKind::Ident(h) => {
                    let raw = if h.path.len() > 1 {
                        self.expr_assoc_name(pat_se)
                            .unwrap_or_else(|| self.resolve_hier_name(h).into_owned())
                    } else {
                        self.resolve_locator_storage(&self.resolve_hier_name(h))
                    };
                    if self.has_dynamic_array(&raw) {
                        resolved_dyn_src = Some(raw);
                    } else if let Some((lo, hi, w)) = self.array_bounds_opt(&raw) {
                        evaluated_src = true;
                        let desc = self.is_descending_array(&raw);
                        let count = (hi - lo + 1).max(0) as u64;
                        let take = count.min(n);
                        let mut vals = Vec::with_capacity(take as usize);
                        for k in 0..take {
                            let idx = if desc { hi - k as i64 } else { lo + k as i64 };
                            let v = self
                                .get_signal_value_by_name(&format!("{}[{}]", raw, idx))
                                .unwrap_or_else(|| Value::zero(w.max(1)));
                            vals.push(v);
                        }
                        pre_vals = Some(vals);
                    } else if self.expr_assoc_name(pat_se).is_some() {
                        resolved_dyn_src = self.expr_assoc_name(pat_se);
                    }
                }
                ExprKind::MemberAccess { .. } => {
                    resolved_dyn_src = self.expr_assoc_name(pat_se);
                }
                _ => {}
            }
        }
        let src = resolved_dyn_src;
        if let Some((dt, tail)) = self.dynamic_assoc_decl(name) {
            // Owned struct-member dynamic-of-assoc parent (`{h}#st.d`): keep
            // the element type per-object (mirrors `register_dynamic_assoc_tail`)
            // so no owned key reaches `var_decl_types`/`dynamic_assoc_dims`;
            // `dynamic_assoc_decl` re-derives the tail via `struct_member_path_decl`
            // on later resize.
            let owned = self.parse_owned_class_rel(name).is_some()
                && !name.as_bytes().contains(&b']');
            if owned
                && let Some((h, rel)) = self.parse_owned_class_rel(name)
                && let Some(inst) = self.heap[h].as_deref_mut()
                && let Some(ec) = inst.extra_coll_mut(rel)
            {
                ec.elem_dt = Some(dt.clone());
            } else {
                class_metadata!(
                    self.module.var_decl_types,
                    insert(name.to_string(), dt.clone())
                );
                class_metadata!(
                    self.dynamic_assoc_dims,
                    insert(name.to_string(), tail.clone())
                );
            }
            let keep = src
                .as_deref()
                .map_or(0, |sn| self.get_queue_size(sn).min(n));
            // A self-resize keeps its surviving rows. Every other constructor
            // replaces the destination, including nested associative entries.
            self.clear_dynamic_assoc_rows(
                name,
                if src.as_deref() == Some(name) {
                    keep
                } else {
                    0
                },
            );
            for i in 0..n {
                let row = format!("{}[{}]", name, i);
                self.register_dynamic_assoc_tail(&row, &dt, &tail);
                if i < keep && src.as_deref() != Some(name) {
                    self.queue_copy_elem(src.as_deref().unwrap(), i, name, i);
                }
            }
            self.set_queue_size(name, n);
            return;
        }
        if self.has_extra_class_colls
            && let Some((h, rel)) = self.parse_class_extra_coll(name)
            && self.extra_seq_rows_external(h, rel)
            && !self.heap[h]
                .as_deref()
                .and_then(|inst| inst.extra_coll(rel))
                .is_some_and(|ec| ec.rows_assoc)
        {
            let self_copy = src.as_deref() == Some(name);
            let keep = src
                .as_deref()
                .map_or(0, |sn| self.get_queue_size(sn).min(n));
            self.clear_extra_coll_subtree(name, if self_copy { keep } else { 0 });
            self.set_queue_size(name, n);
            if let Some(sn) = src.as_deref().filter(|_| !self_copy) {
                for i in 0..keep {
                    self.queue_copy_elem(sn, i, name, i);
                }
            }
            return;
        }
        // §7.4.5: a class member `T d[][]` (dynamic rows): each element is
        // a collection of its own, empty until `d[i] = new[m]` sizes it.
        if let Some(w) = self.class_dyn_row_width(name) {
            let self_copy = src.as_deref() == Some(name);
            let keep = src
                .as_deref()
                .map_or(0, |sn| self.get_queue_size(sn).min(n));
            for i in if self_copy { keep } else { 0 }..n {
                let row = format!("{}[{}]", name, i);
                self.clear_dyn_row(&row);
                class_metadata!(self.module.dynamic_arrays, insert(row.clone()));
                class_metadata!(self.module.arrays, insert(row.clone(), (0, 63, w)));
                self.set_queue_size(&row, 0);
            }
            // §7.5.1: each kept row of another array is copied with its size
            // and elements; every row was cleared (#595).
            if let Some(sn) = src.as_deref().filter(|_| !self_copy) {
                for i in 0..keep {
                    let (drow, srow) = (format!("{name}[{i}]"), format!("{sn}[{i}]"));
                    self.copy_dyn_tree(&drow, &srow);
                }
            }
            self.set_queue_size(name, n);
            return;
        }
        let concat_vals = pre_vals;
        let keep = match (&src, &concat_vals) {
            (Some(sn), _) => self.get_queue_size(sn).min(n),
            (None, Some(vals)) => (vals.len() as u64).min(n),
            (None, None) => {
                if pre_default_broadcast.is_some() {
                    n
                } else {
                    0
                }
            }
        };
        if let Some(sn) = &src {
            for i in 0..keep {
                // §7.5.1: a row that is itself a dynamic array or queue
                // (`int d[][]`) is copied with its size and elements; read as
                // one value it was x (#595).
                let srow = format!("{sn}[{i}]");
                if sn.as_str() != name && self.has_dynamic_array(&srow) {
                    let drow = format!("{name}[{i}]");
                    self.register_dyn_row_like(&drow, &srow);
                    self.copy_dyn_tree(&drow, &srow);
                } else {
                    self.queue_copy_elem(sn, i, name, i);
                }
            }
        }
        // `T a[][16]`: each slot is itself a fixed array
        // whose elements live at `a[i][j]` — default-init
        // those, not a phantom scalar `a[i]`.
        let inner: Option<(Vec<(i64, i64)>, u32)> = self
            .array_2d_opt(&*name)
            .map(|(_, d2, w)| (vec![d2], w))
            .or_else(|| {
                self.array_nd_opt(&*name)
                    .map(|(sh, w)| (sh[1..].to_vec(), w))
            });
        if let Some((shape, w)) = inner {
            let mut suffixes: Vec<String> = vec![String::new()];
            for &(lo, hi) in &shape {
                let mut next = Vec::new();
                for s in &suffixes {
                    for k in lo..=hi {
                        next.push(format!("{}[{}]", s, k));
                    }
                }
                suffixes = next;
            }
            // §7.5.1: the element type's default (x when 4-state, real 0.0
            // for real, §6.8).
            let four_state = self.coll_elem_starts_x(name);
            let real = self.coll_elem_is_real(name);
            for i in keep..n {
                for s in &suffixes {
                    let v = if real {
                        Value::from_f64(0.0)
                    } else if four_state {
                        Value::new(w)
                    } else {
                        Value::zero(w)
                    };
                    self.set_signal_value_by_name(&format!("{}[{}]{}", name, i, s), v);
                }
            }
        } else {
            // §7.5.1: new elements take the element
            // type's DEFAULT — x for a 4-state type
            // (logic/reg/integer/time), 0 otherwise.
            // Everything x-init'd as 0 before.
            let w = self.array_bounds_opt(&*name)
                .map(|(_, _, w)| w)
                .unwrap_or(32);
            // A class member (`<handle>#da`) has its type on the class.
            // §6.8, Table 6-7: a real/shortreal element starts at real 0.0.
            let four_state = self.coll_elem_starts_x(name);
            let fill = if self.coll_elem_is_real(name) {
                Value::from_f64(0.0)
            } else if four_state {
                Value::new(w)
            } else {
                Value::zero(w)
            };
            // A STRUCT-element array keeps each member in
            // its own leaf (`arr[i].path`) — seeding a
            // packed container instead made later member
            // reads slice that zero container while
            // member writes went to the leaves, so
            // `slices[t].path` read back blank (UVM's
            // uvm_hdl_path_concat::add_path).
            let elem_su = self.queue_elem_struct(&name);
            for i in keep..n {
                let elem = format!("{}[{}]", name, i);
                match &elem_su {
                    Some(su) => {
                        for (k, lw, is_real) in self.unpacked_struct_leaf_keys(&elem, su) {
                            let sv = if is_real {
                                Value::from_f64(0.0)
                            } else {
                                Value::zero(lw)
                            };
                            self.sig_insert(k, sv);
                        }
                        // §6.8: a 4-state member leaf starts at x.
                        self.seed_struct_elem_cells(&elem, su);
                    }
                    None => {
                        self.set_signal_value_by_name(&elem, fill.clone());
                    }
                }
            }
        }
        // §7.5.1: `new[n]('{...})` — the argument may be an
        // assignment pattern (array literal), not just a
        // named source array. Populate elements from it,
        // mirroring a plain `arr = '{...}` pattern assign.
        if let Some(vals) = concat_vals {
            for (i, v) in vals.into_iter().take(n as usize).enumerate() {
                let v = self.fit_queue_push_elem(name, v);
                self.set_signal_value_by_name(&format!("{}[{}]", name, i), v);
            }
        } else if let Some(v) = pre_default_broadcast {
            let v = self.fit_queue_push_elem(name, v);
            for i in 0..n {
                self.set_signal_value_by_name(&format!("{}[{}]", name, i), v.clone());
            }
        } else if !evaluated_src
            && let Some(se) = src_expr
            && src.is_none()
        {
            match &self.unpacked_pattern(se).kind {
                ExprKind::AssignmentPattern(items) => {
                    for (i, item) in items.iter().enumerate() {
                        if (i as u64) >= n {
                            break;
                        }
                        let v = self.eval_expr(item.expr());
                        self.set_signal_value_by_name(&format!("{}[{}]", name, i), v);
                    }
                }
                ExprKind::Ident(_) => {}
                _ => {
                    let v = self.eval_expr(se);
                    let v = self.fit_queue_push_elem(name, v);
                    for i in 0..n {
                        self.set_signal_value_by_name(&format!("{}[{}]", name, i), v.clone());
                    }
                }
            }
        }
        self.set_queue_size(name, n);
    }
}
