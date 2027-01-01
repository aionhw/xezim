//! Expression evaluation in a context and with a type.

use super::*;

impl Simulator {
    /// Evaluate expression with a context width hint (for proper shift sizing).
    /// When ctx_width > 0, shift operators widen their left operand to ctx_width.
    pub fn eval_expr_ctx(&mut self, expr: &Expression, ctx_width: u32) -> Value {
        self.eval_expr_ctx_inner(expr, ctx_width, false)
    }

    pub(in crate::compiler::simulator) fn eval_expr_typed(
        &mut self,
        expr: &Expression,
        ctx_width: u32,
        unsigned: bool,
    ) -> Value {
        let mut value = self.eval_expr_ctx_inner(expr, ctx_width, unsigned);
        if unsigned && !value.is_real {
            value.is_signed = false;
        }
        value
    }

    /// §11.4.14: a streaming concatenation's `slice_size` is a
    /// `simple_type` or a `constant_expression`. The type form
    /// (`{<<bit{a}}`, `{<<bit[3:0]{a}}`, `{<<nib_t{a}}`) slices at the
    /// number of bits in that type; evaluating it as a value reads 0 (a
    /// type literal carries only its width, §20.6), which the legality
    /// check below then misreported as a zero slice size and clamped to
    /// 1 — spurious errors on UVM's `{<<bit{__array}}` pack/unpack
    /// macros, and silently bit-reversed results for wider types. Size
    /// the type exactly as `$bits` does, so parameterized types, class
    /// type parameters and scoped typedefs agree with `$bits(<type>)`.
    /// `None` when `e` is not a type form: a value name (parameter,
    /// signal, local, class property) shadowing a typedef name keeps
    /// its value meaning, as does any other expression. Name lookup
    /// follows §23.8 scope order: an inner value name shadows an outer
    /// typedef, and an inner type name (class type parameter, class
    /// typedef) shadows an outer value name.
    fn stream_slice_type_bits(&mut self, e: &Expression) -> Option<usize> {
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        // The UVM pack/unpack shape `{<<bit{__array}}` runs per field;
        // a dimension-less vector type is one bit by construction, so
        // it needs no `$bits` resolution at all.
        if let ExprKind::TypeLiteral(dt) = &e.kind
            && matches!(&**dt, DataType::IntegerVector { dimensions, .. } if dimensions.is_empty())
        {
            return Some(1);
        }
        let is_type = match &e.kind {
            ExprKind::TypeLiteral(_) => true,
            ExprKind::MemberAccess(_) => {
                // `obj.N` where `obj` is a value (a variable shadowing
                // a class name) is a value expression, not the scoped
                // typedef `obj::N` the chain key would spell.
                let mut root = e;
                while let ExprKind::MemberAccess(bx) = &root.kind {
                    root = &bx.expr;
                }
                let root_is_value = matches!(&root.kind, ExprKind::Ident(h)
                    if h.path.len() == 1 && h.path[0].selects.is_empty()
                        && (self.frame_declares(&h.path[0].name.name)
                            || self.module.parameters.contains_key(&h.path[0].name.name)
                            || self.signal_name_to_id.contains_key(&h.path[0].name.name)
                            // A block local is a scoped signal
                            // (`top.obj`), not a bare-name entry.
                            || self
                                .signal_name_to_id
                                .contains_key(self.resolve_hier_name(h).as_ref())
                            || self
                                .module
                                .parameters
                                .contains_key(self.resolve_hier_name(h).as_ref())
                            // A class handle lives in the flat signal
                            // store, not the signal-id table.
                            || self.sig_contains_key(&h.path[0].name.name)
                            || self.sig_contains_key(self.resolve_hier_name(h).as_ref())
                            || self
                                .hint_scoped(&h.path[0].name.name)
                                .is_some_and(|k| self.sig_contains_key(&k))
                            // The root holds a live object handle, or
                            // is a declared class-handle variable
                            // (module-scope and block locals register
                            // here, not in the signal tables).
                            || self
                                .eval_ident_handle(&h.path[0].name.name)
                                .is_some_and(|handle| handle != 0)
                            || self.var_class_types.contains_key(&h.path[0].name.name)
                            || self
                                .this_stack
                                .last()
                                .copied()
                                .flatten()
                                .and_then(|handle| self.heap.get(handle))
                                .and_then(|o| o.as_ref())
                                .is_some_and(|i| i.contains_prop(&h.path[0].name.name))));
                !root_is_value
                    && (self.spec_scoped_type_width(e).is_some()
                        || Self::expr_scoped_chain_key(e)
                            .is_some_and(|k| self.module.typedefs.contains_key(&k)))
            }
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let leaf = h.path.last()?.name.name.as_str();
                let resolved = self.resolve_hier_name(h).into_owned();
                if h.path.len() > 1 {
                    // A dotted path (`obj.N`, `top.u.sig`) is a
                    // hierarchical value reference (§23.6), never a
                    // type: a scoped type name arrives as one
                    // `p::nib_t` segment or a scoped member access.
                    // Without this, `obj.N` — a handle variable
                    // shadowing a class with a typedef `N` — was
                    // sized as that typedef.
                    if !h.path[1..].iter().any(|seg| seg.scoped) {
                        return None;
                    }
                    // A qualified name (`p::nib_t`, `C::td`): only the
                    // full `::`-joined key names the type — a suffix
                    // match would capture a qualified VALUE that merely
                    // shares its leaf with an unrelated typedef
                    // (`p::N` the localparam vs a global typedef `N`).
                    let key = h
                        .path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::");
                    if self.module.parameters.contains_key(&key)
                        || self.module.parameters.contains_key(&resolved)
                        || self.signal_name_to_id.contains_key(&key)
                        || self.signal_name_to_id.contains_key(&resolved)
                    {
                        return None;
                    }
                    self.module.typedefs.contains_key(&key)
                        || self.module.typedef_types.contains_key(&key)
                        || self.module.typedefs.contains_key(&resolved)
                        || self.module.typedef_types.contains_key(&resolved)
                        || self.spec_scoped_type_width(e).is_some()
                } else {
                    // Inner value names first: a local (in any active
                    // frame), a class property, or a class value
                    // parameter/localparam shadows an outer typedef.
                    // The enclosing class and its bases: inherited
                    // properties, constants and typedefs are inner
                    // names too (§8.10).
                    let mut class_chain: Vec<String> = Vec::new();
                    let mut cur = self
                        .class_context_stack
                        .last()
                        .and_then(|c| c.clone());
                    while let Some(ctx) = cur {
                        if class_chain.len() >= 64 || class_chain.contains(&ctx) {
                            break;
                        }
                        cur = self
                            .module
                            .classes
                            .get(&ctx)
                            .and_then(|cd| cd.extends.clone());
                        class_chain.push(ctx);
                    }
                    // Not `static_local_names`: that set is global,
                    // so an out-of-scope static local would shadow a
                    // typedef; an in-scope one is in an active frame.
                    let is_inner_value = self.frame_declares(leaf)
                        || self
                            .this_stack
                            .last()
                            .copied()
                            .flatten()
                            .and_then(|handle| self.heap.get(handle))
                            .and_then(|o| o.as_ref())
                            .is_some_and(|i| i.contains_prop(leaf))
                        // A class property or static constant, own or
                        // inherited — `this` is unbound in a static
                        // method, so the instance check above misses it.
                        || class_chain.iter().any(|ctx| {
                            self.module
                                .classes
                                .get(ctx)
                                .is_some_and(|cd| cd.properties.contains_key(leaf))
                                || [format!("{ctx}::{leaf}"), format!("{ctx}.{leaf}")]
                                    .iter()
                                    .any(|k| self.module.parameters.contains_key(k))
                        })
                        || self
                            .class_spec_value_params()
                            .is_some_and(|m| m.contains_key(leaf));
                    if is_inner_value {
                        return None;
                    }
                    // Then inner type names: a class type parameter or
                    // a typedef of the enclosing class (or of an
                    // inlined child module, §6.18, §23.10) shadows an
                    // outer value name.
                    let is_inner_type = self.resolve_type_param_binding(leaf).is_some()
                        || self
                            .class_type_param_default(&DataType::TypeReference {
                                name: Box::new(crate::ast::types::TypeName {
                                    scopes: Vec::new(),
                                    name: crate::ast::Identifier {
                                        name: leaf.to_string(),
                                        span: e.span,
                                    },
                                    span: e.span,
                                    bound: Default::default(),
                                }),
                                dimensions: Vec::new(),
                                type_args: Vec::new(),
                                span: e.span,
                            })
                            .is_some()
                        || class_chain
                            .iter()
                            .map(String::as_str)
                            .chain(self.name_resolve_hint.borrow().as_deref())
                            .any(|scope| {
                                [format!("{scope}::{leaf}"), format!("{scope}.{leaf}")]
                                    .iter()
                                    .any(|key| {
                                        self.module.typedefs.contains_key(key)
                                            || self.module.typedef_types.contains_key(key)
                                    })
                            });
                    if is_inner_type {
                        true
                    } else if self.module.parameters.contains_key(leaf)
                        || self.signal_name_to_id.contains_key(leaf)
                        || self.module.parameters.contains_key(&resolved)
                        || self.signal_name_to_id.contains_key(&resolved)
                        || self.has_array_entry(leaf)
                        || self.has_dynamic_array(leaf)
                    {
                        // An outer value name shadows an outer typedef.
                        return None;
                    } else {
                        self.module.typedefs.contains_key(leaf)
                            || self.module.typedef_types.contains_key(leaf)
                            || self.module.typedefs.contains_key(&resolved)
                            || self.module.typedef_types.contains_key(&resolved)
                            || atom_type_keyword_width(leaf).is_some()
                            || self.spec_scoped_type_width(e).is_some()
                    }
                }
            }
            _ => false,
        };
        if !is_type {
            return None;
        }
        let call = Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: "$bits".to_string(),
                args: vec![e.clone()],
            })),
            e.span,
        );
        // A recognized type form never takes the zero/negative
        // diagnostic, which §11.4.14 reserves for constant
        // expressions; a zero-bit type (an empty class typedef)
        // clamps to the default 1-bit slice.
        Some(
            self.eval_expr(&call)
                .to_u64()
                .map_or(1, |w| (w as usize).max(1)),
        )
    }

    /// §11.4.14.4: a streaming concatenation's `slice_size` must be a
    /// strictly positive bit count. A zero or negative slice size
    /// (`{<< 0 {a}}`, or `localparam int NEG = -1; {<< NEG {a}}`) is a
    /// fatal error, reported like the reference ("Zero or negative slice
    /// size is not allowed."). Returns the effective slice size in bits
    /// (the caller applies it to `reverse_slices`), clamped to 1 for the
    /// illegal case — the run is already marked fatal, so the value only
    /// prevents a pathological huge slice from being applied.
    pub(in crate::compiler::simulator) fn stream_slice_size_bits(
        &mut self,
        e: Option<&Expression>,
    ) -> usize {
        let Some(e) = e else { return 1 };
        if let Some(w) = self.stream_slice_type_bits(e) {
            return w;
        }
        let v = self.eval_expr(e);
        let negative = v.is_signed
            && v.width > 0
            && v.get_bit((v.width - 1) as usize) == LogicBit::One;
        if v.is_real || v.has_xz() || v.is_nonzero() != Some(true) || negative {
            self.emit_severity_text(
                "Error",
                "Zero or negative slice size is not allowed.",
            );
            self.saw_fatal = true;
            1
        } else if (usize::BITS as usize..v.width as usize)
            .any(|i| v.get_bit(i) == LogicBit::One)
        {
            // A slice this large covers the whole stream.
            usize::MAX
        } else {
            v.to_u64().unwrap_or(1) as usize
        }
    }

    /// Read `flat`, a chain `spec_static_nd_chain` respelled, with its
    /// specialization (if any) active.
    fn eval_spec_static_chain(
        &mut self,
        spec: Option<(String, String)>,
        flat: &Expression,
        ctx_width: u32,
        unsigned_context: bool,
    ) -> Value {
        let saved = match spec {
            Some(spec) => std::mem::replace(&mut self.current_spec, Some(spec)),
            None => self.current_spec.clone(),
        };
        let v = self.eval_expr_ctx_inner(flat, ctx_width, unsigned_context);
        self.current_spec = saved;
        v
    }

    fn select_package_value(&mut self, key: &str, value: &Value, expr: &Expression) -> Value {
        // §11.5.1: derive the result directly from the selected
        // dimension. Asking infer_width about this same expression
        // re-enters evaluation when a bound is outside the range.
        let (dl, dr) = self
            .module
            .packed_full_dims
            .get(key)
            .and_then(|d| d.first().copied())
            .or_else(|| {
                self.module
                    .param_decl_types
                    .get(key)
                    .and_then(|dt| self.packed_select_dims(dt, value.width))
                    .and_then(|d| d.first().copied())
            })
            .filter(|(l, r)| {
                l != r
                    || value.width == 1
                    || self.module.packed_signal_elem_widths.contains_key(key)
            })
            .unwrap_or((i64::from(value.width) - 1, 0));
        let count = dl.abs_diff(dr).saturating_add(1);
        let stride = (u64::from(value.width) / count).max(1) as i64;
        let label = |v: Value| (!v.has_xz()).then(|| v.to_i64()).flatten();
        let (start, end, n) = match &expr.kind {
            ExprKind::Index { index, .. } => {
                let i = label(self.eval_expr(index));
                (i, i, 1)
            }
            ExprKind::RangeSelect(r) => {
                let l = label(self.eval_expr(&r.left));
                let rgt = label(self.eval_expr(&r.right));
                match r.kind {
                    RangeKind::Constant => {
                        let n = l
                            .zip(rgt)
                            .map_or(1, |(a, b)| a.abs_diff(b).saturating_add(1));
                        (l, rgt, n)
                    }
                    kind => {
                        let n = rgt.unwrap_or(1).max(1);
                        let end = l.and_then(|i| {
                            if matches!(kind, RangeKind::IndexedUp) {
                                i.checked_add(n - 1)
                            } else {
                                i.checked_sub(n - 1)
                            }
                        });
                        (l, end, n as u64)
                    }
                }
            }
            _ => unreachable!(),
        };
        let width = u32::try_from(n.saturating_mul(stride as u64)).unwrap_or(value.width);
        let Some((a, b)) = start.zip(end) else {
            return Value::new(width);
        };
        let offset = if dl >= dr {
            a.min(b).checked_sub(dr)
        } else {
            dr.checked_sub(a.max(b))
        };
        let Some(lo) = offset.and_then(|i| i.checked_mul(stride)) else {
            return Value::new(width);
        };
        let Some(hi) = lo.checked_add(i64::from(width) - 1) else {
            return Value::new(width);
        };
        value.range_select_signed(hi, lo)
    }

    pub(in crate::compiler::simulator) fn eval_expr_ctx_inner(
        &mut self,
        expr: &Expression,
        ctx_width: u32,
        unsigned_context: bool,
    ) -> Value {
        // §26.3: preserve the owner and packed shape before the
        // package-variable rewrite strips a scope from a select.
        if !self.module.packages.is_empty() {
            let base = match &expr.kind {
                ExprKind::Index { expr, .. } => Some(expr.as_ref()),
                ExprKind::RangeSelect(range) => Some(range.expr.as_ref()),
                _ => None,
            };
            if let Some(base) = base {
                let key = match &base.kind {
                    ExprKind::MemberAccess(m) if m.scoped => Self::expr_scoped_chain_key(base),
                    ExprKind::Ident(h) if h.path.len() == 2 && h.path[1].scoped =>
                        Some(format!("{}::{}", h.path[0].name.name, h.path[1].name.name)),
                    _ => None,
                };
                if let Some(key) = key
                    && let Some((pkg, leaf)) = key.split_once("::")
                    && self.module.packages.contains(pkg)
                    && let Some(value) = self.module.parameters.get(&key).cloned()
                    && !self.has_array_entry(&key)
                    && !self.has_array_2d_or_nd(&key)
                    && !self.has_dynamic_array(&key)
                    && !self.has_assoc_entry(&key)
                    // §6.20.2: an untyped parameter can have an empty
                    // dimension entry. Its initializer supplies the width.
                    && (self.pkg_qual_collection_key(pkg, leaf).is_none()
                        || matches!(self.module.param_decl_types.get(&key),
                            None | Some(DataType::Implicit { .. })))
                {
                    return self.select_package_value(&key, &value, expr);
                }
            }
        }
        // §14.3: an element of an unpacked-array clockvar (`cb.sig[i]`), or a
        // member of one, reads the element's sample (`tick_clocking_blocks`).
        if !self.clocking_array_leaves.is_empty() {
            let sampled = match &expr.kind {
                ExprKind::Index { expr: base, index } => self.clocking_array_elem_read(base, index),
                ExprKind::MemberAccess(_) => self.clocking_array_member_read(expr),
                _ => None,
            };
            if let Some(v) = sampled {
                return v;
            }
        }
        // §8.25.1: an element (or element field) of a package-qualified
        // class's static collection (`p::lib::seqs[i]`,
        // `p::lib::grid[i][j]`, `p::lib::seqs[i].field`). Rebuild the
        // chain the parameterized spelling carries and re-enter, so
        // bounds, an x/z index (§7.4.6: the element default, never
        // element 0) and associative keys resolve as they do there.
        // A bare member access above the base is a method name, not a
        // field, and keeps its dispatch shape.
        if matches!(
            expr.kind,
            ExprKind::Ident(_) | ExprKind::Index { .. } | ExprKind::RangeSelect { .. }
        ) || matches!(&expr.kind, ExprKind::MemberAccess(link) if matches!(link.expr.kind, ExprKind::Index { .. } | ExprKind::RangeSelect { .. }))
        {
            if let Some(canon) = self.pkg_class_static_canon(expr, false) {
                return self.eval_expr_ctx_inner(&canon, ctx_width, unsigned_context);
            }
        }
        // §18.7 receiver-prefixed reads inside `obj.randomize() with {…}`
        // (see `strip_rand_receiver_expr`), and §7.4.1 packed-array-of-named-
        // signed-type element reads. Hoisted behind `match &expr.kind` so
        // scalar/leaf kinds (`Number`, `Ident`, `Binary`, `Unary`, etc.) skip
        // both checks.
        match &expr.kind {
            ExprKind::Index { .. } => {
                if self.rand_receiver.is_some()
                    && let Some(stripped) = self.strip_rand_receiver_expr(expr)
                {
                    return self.eval_expr_ctx(&stripped, ctx_width);
                }
                if (self.packed_named_signed_types
                    || !self.packed_named_signed.is_empty()
                    || !self.packed_named_signed_props.is_empty())
                    && self.packed_named_sign_guard != expr as *const Expression as usize
                    && self.packed_named_select_signed(expr)
                {
                    let saved = std::mem::replace(
                        &mut self.packed_named_sign_guard,
                        expr as *const Expression as usize,
                    );
                    let mut v = self.eval_expr_ctx_inner(expr, ctx_width, unsigned_context);
                    self.packed_named_sign_guard = saved;
                    if !v.is_real {
                        v.is_signed = true;
                    }
                    return v;
                }
            }
            ExprKind::RangeSelect(_bx_range_select) => {
                if self.rand_receiver.is_some()
                    && let Some(stripped) = self.strip_rand_receiver_expr(expr)
                {
                    return self.eval_expr_ctx(&stripped, ctx_width);
                }
             },
            ExprKind::MemberAccess(_bx_member_access) => {
                if self.rand_receiver.is_some()
                    && let Some(stripped) = self.strip_rand_receiver_expr(expr)
                {
                    return self.eval_expr_ctx(&stripped, ctx_width);
                }
             },
            ExprKind::Call(_bx_call) => {
                if self.rand_receiver.is_some()
                    && let Some(stripped) = self.strip_rand_receiver_expr(expr)
                {
                    return self.eval_expr_ctx(&stripped, ctx_width);
                }
             }
            _ => {}
        }
        // §14.13: a member or an element below a clockvar (`cb.s.n[1].v`).
        if !self.clocking_meta.is_empty()
            && match &expr.kind {
                ExprKind::MemberAccess(_) | ExprKind::Index { .. } | ExprKind::RangeSelect(_) => true,
                ExprKind::Ident(h) => {
                    h.path.len() >= 2 && h.path.iter().any(|s| !s.selects.is_empty())
                }
                _ => false,
            }
            && let Some(v) = self.clocking_member_chain_read(expr)
        {
            return v;
        }
        match &expr.kind {
            ExprKind::Ident(h) => {
                // §7.12: a bare iterator method can omit parentheses.
                if (self.item_alias.is_some() || !self.with_iter_indices.is_empty())
                    && let Some(value) = self.reduction_iterator_method(expr)
                {
                    return value;
                }
                if (!self.local_stack.is_empty() || self.this_stack.last().copied().flatten().is_some())
                    && let Some(v) = self.plain_ident_read(h)
                {
                    return v;
                }
                // §23.6: `$root.top.u.s.m` reads exactly like the absolute
                // `top.u.s.m`. Only the name resolver knew the `$root`
                // segment; the member and select arms, keyed on the
                // segments, missed it, and a packed-struct member read x.
                // A generate or instance-array index (`$root.top.g[1].x`) is
                // part of the resolver's flat key and stays with it.
                if h.path.len() >= 3
                    && h.path[0].name.name == "$root"
                    && h.path.iter().all(|s| s.selects.is_empty())
                {
                    let mut abs = h.clone();
                    abs.path.remove(0);
                    abs.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    abs.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let rewritten = Expression::new(ExprKind::Ident(Box::new(*abs)), expr.span);
                    return self.eval_expr_ctx_inner(&rewritten, ctx_width, unsigned_context);
                }
                // §23.6: a member after an element select
                // (`$root.top.objs[1].v`, `$root.top.qs[i].a`) reads as the
                // relative name's select chain.
                if h.path.len() >= 3
                    && h.path[0].name.name == "$root"
                    && let Some(chain) = self.root_member_select_chain(h, expr.span, true, 0)
                {
                    return self.eval_expr_ctx_inner(&chain, ctx_width, unsigned_context);
                }
                // A queue element's member that the rewrite above does not cover
                // reads through the queue's storage.
                if h.path.len() >= 4 && h.path[0].name.name == "$root" {
                    for i in 2..h.path.len() - 1 {
                        if h.path[i].selects.is_empty() {
                            continue;
                        }
                        let mut prefix = h.clone();
                        prefix.path.truncate(i + 1);
                        prefix.path[i].selects.clear();
                        prefix.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                        prefix.cached_resolved_name = crate::ast::cache::NameCache::new();
                        prefix.bound = crate::ast::binding::Bound::UNSET;
                        let name = self.resolve_hier_name(&prefix);
                        if self.has_dynamic_array(name.as_ref()) {
                            let selected = Self::hier_select_chain_from(h, expr.span, i);
                            return self.eval_expr_ctx_inner(&selected, ctx_width, unsigned_context);
                        }
                    }
                }
                if h.path.len() >= 2
                    && !self.local_stack.is_empty()
                    && let Some(v) = self.frame_handle_path_read(expr)
                {
                    return v;
                }
            }
            ExprKind::SystemCall(bx_system_call) if bx_system_call.name == SVA_SIG_MARKER => {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                return self.sva_sig_read(args);
            }
            // §16.9.11 / §16.13.5: a `triggered` / `matched` application
            // in a boolean context reads its end-point site.
            ExprKind::SystemCall(bx_system_call)
                if bx_system_call.name == SEQ_ENDPOINT_MARKER =>
            {
                return self.seq_endpoint_marker_value(&bx_system_call.args);
            }
            ExprKind::SystemCall(bx_system_call1) if bx_system_call1.name == VM_INDEX_MARKER => {let _name = &bx_system_call1.name;
                return self.vm_store_index.clone();
            }
            ExprKind::MemberAccess(bx_member_access1) => {let (base, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                // §8.25: `p#(3)::SP[1][0].b`, a member of an element of that
                // specialization's multi-dimensional static array.
                if matches!(
                    base.kind,
                    ExprKind::Index { .. } | ExprKind::RangeSelect(_)
                ) && let Some((spec, flat)) = self.spec_static_nd_chain(expr)
                {
                    return self.eval_spec_static_chain(spec, &flat, ctx_width, unsigned_context);
                }
                if (self.item_alias.is_some() || !self.with_iter_indices.is_empty())
                    && let Some(value) = self.reduction_iterator_method(expr)
                {
                    return value;
                }
                // §19.7 `cc.option.<name>` / `this.cc.option.<name>` in the
                // class that holds covergroup `cc`.
                if let Some((idx, field)) = self.cg_option_member_target(base, member)
                    && let Some(v) = self.cg_option_read(idx, &field)
                {
                    return v;
                }
                if let Some(v) = self.plain_member_read(base, member) {
                    return v;
                }
                if let Some(frozen) = self.freeze_member_read_selects(expr) {
                    return self.eval_expr_ctx_inner(&frozen, ctx_width, unsigned_context);
                }
                if self.has_any_assoc_arrays()
                    && let Some(value) = self.read_assoc_field(base, member)
                {
                    return value;
                }
                if !self.local_stack.is_empty()
                    && let Some(v) = self.frame_handle_path_read(expr)
                {
                    return v;
                }
                if (self.needs_declared_packed_access(expr)
                    || self.needs_static_packed_access(expr))
                    && let Some(v) = self.read_declared_packed_access(expr)
                {
                    return v;
                }
                if matches!(
                    base.kind,
                    ExprKind::Call(_) | ExprKind::MemberAccess(_)
                ) && let Some(v) = self.recv_call_once_eval(expr, ctx_width)
                {
                    return v;
                }
            }
            ExprKind::Call(bx_call1) => {let (func, args) = (&bx_call1.func, &bx_call1.args);
                if !self.recv_call_memo.is_empty()
                    && let Some(v) = self.recv_call_memo_hit(expr)
                {
                    return v;
                }
                if let Some(v) = self.plain_member_call(func, args) {
                    return v;
                }
                if matches!(&func.kind, ExprKind::MemberAccess(__z)
                    if matches!(&__z.expr.kind, ExprKind::Call(_) | ExprKind::MemberAccess(_)))
                    && let Some(v) = self.recv_call_once_eval(expr, ctx_width)
                {
                    return v;
                }
                if !self.module.lets.is_empty()
                    && let Some(v) = self.let_call_ctx(func, args, ctx_width)
                {
                    return v;
                }
            }
            ExprKind::Index { expr: base, .. } => {
                // §7.10.1, §11.4.2: preserve each qualified queue index and
                // capture side effects before the collection probes inspect it.
                if let Some(chain) = self.name_select_chain(expr) {
                    let chain = self
                        .rewrite_lvalue_index_side_effects(&chain)
                        .unwrap_or(chain);
                    return self.eval_expr_ctx_inner(&chain, ctx_width, unsigned_context);
                }
                // §8.25: `p#(3)::SQ[2][1]` selects from that specialization's
                // store of a multi-dimensional static array.
                if let Some((spec, flat)) = self.spec_static_nd_chain(expr) {
                    return self.eval_spec_static_chain(spec, &flat, ctx_width, unsigned_context);
                }
                if matches!(
                    base.kind,
                    ExprKind::Call(_) | ExprKind::MemberAccess(_)
                ) && let Some(v) = self.recv_call_once_eval(expr, ctx_width)
                {
                    return v;
                }
                if let Some(frozen) = self.freeze_member_read_selects(expr) {
                    return self.eval_expr_ctx_inner(&frozen, ctx_width, unsigned_context);
                }
                if (self.needs_declared_packed_access(expr)
                    || self.needs_static_packed_access(expr))
                    && let Some(v) = self.read_declared_packed_access(expr)
                {
                    return v;
                }
                if !self.no_class_objects()
                    && let Some(v) = self.class_collection_member_select_read(expr)
                {
                    return v;
                }
             },
            ExprKind::RangeSelect(bx_range_select1) => {let base = &bx_range_select1.expr;
                // §7.10.1, §11.4.2: preserve qualified range/index selects.
                if let Some(chain) = self.name_select_chain(expr) {
                    let chain = self
                        .rewrite_lvalue_index_side_effects(&chain)
                        .unwrap_or(chain);
                    return self.eval_expr_ctx_inner(&chain, ctx_width, unsigned_context);
                }
                // §8.25: `p#(3)::SQ[2][1]` selects from that specialization's
                // store of a multi-dimensional static array.
                if let Some((spec, flat)) = self.spec_static_nd_chain(expr) {
                    return self.eval_spec_static_chain(spec, &flat, ctx_width, unsigned_context);
                }
                if matches!(
                    base.kind,
                    ExprKind::Call(_) | ExprKind::MemberAccess(_)
                ) && let Some(v) = self.recv_call_once_eval(expr, ctx_width)
                {
                    return v;
                }
                if let Some(frozen) = self.freeze_member_read_selects(expr) {
                    return self.eval_expr_ctx_inner(&frozen, ctx_width, unsigned_context);
                }
                if (self.needs_declared_packed_access(expr)
                    || self.needs_static_packed_access(expr))
                    && let Some(v) = self.read_declared_packed_access(expr)
                {
                    return v;
                }
                if !self.no_class_objects()
                    && let Some(v) = self.class_collection_member_select_read(expr)
                {
                    return v;
                }
             }
            _ => {}
        }
        // Reference rewrites apply to names, calls and selection chains. A
        // scalar operator evaluates its operands recursively, where each
        // operand still receives its own reference resolution.
        if !matches!(
            expr.kind,
            ExprKind::Number(_) | ExprKind::Binary { .. } | ExprKind::Unary { .. }
        ) {
            if let Some(v) = self.assoc_size_member(expr) {
                return v;
            }
            // `pkg::arr[i]` / `pkg::v[h:l]` as an rvalue: the indexed arms resolve
            // their base by name and only for a plain identifier, so under a
            // task/function frame a package-qualified base read 0. Strip the
            // prefix and re-enter, as the identifier spelling does below. Scalar
            // `pkg::x` reads keep their own arm (parameters of two packages must
            // not collide through the bare name).
            //
            // §6.20.2/§26.3 (issue #425): an UNPACKED-ARRAY package localparam
            // keeps its QUALIFIED registration only (`pkg::LIM` plus per-element
            // `pkg::LIM[i]`); stripping the head here resolved the element select
            // to a bare `LIM` that exists nowhere and read 0. Keep the qualified
            // spelling when it names a collection — the indexed arms below
            // resolve the base through `resolve_hier_name`, which returns the
            // qualified key (package variables still hoist bare as before).
            let pkg_qual_collection = match &expr.kind {
                ExprKind::Index { expr: base, .. } => {
                    // §26.3 / §7.4: every select belongs to the qualified
                    // collection, including the outer select of a nested index.
                    let mut base = base.as_ref();
                    loop {
                        match &base.kind {
                            ExprKind::Index { expr, .. } => base = expr,
                            ExprKind::RangeSelect(__z) => base = &__z.expr,
                            ExprKind::Paren(expr) => base = expr,
                            _ => break,
                        }
                    }
                    match &base.kind {
                        ExprKind::Ident(h)
                            if h.path.len() == 2
                                && h.path[0].selects.is_empty()
                                && self.module.packages.contains(&h.path[0].name.name) =>
                        {
                            self.pkg_qual_collection_key(&h.path[0].name.name, &h.path[1].name.name)
                                .is_some()
                        }
                        _ => false,
                    }
                 },
            ExprKind::RangeSelect(bx_range_select2) => {let base = &bx_range_select2.expr;
                    // §26.3 / §7.4: every select belongs to the qualified
                    // collection, including the outer select of a nested index.
                    let mut base = base.as_ref();
                    loop {
                        match &base.kind {
                            ExprKind::Index { expr, .. } => base = expr,
                            ExprKind::RangeSelect(__z) => base = &__z.expr,
                            ExprKind::Paren(expr) => base = expr,
                            _ => break,
                        }
                    }
                    match &base.kind {
                        ExprKind::Ident(h)
                            if h.path.len() == 2
                                && h.path[0].selects.is_empty()
                                && self.module.packages.contains(&h.path[0].name.name) =>
                        {
                            self.pkg_qual_collection_key(&h.path[0].name.name, &h.path[1].name.name)
                                .is_some()
                        }
                        _ => false,
                    }
                 }
                _ => false,
            };
            if !self.module.packages.is_empty()
                && matches!(
                    expr.kind,
                    ExprKind::Index { .. } | ExprKind::RangeSelect(_)
                )
                && !pkg_qual_collection
            {
                if let Some(stripped) = self.strip_package_lvalue(expr) {
                    return self.eval_expr_ctx(&stripped, ctx_width);
                }
            }
            // §6.20.2/§26.3 (issue #425): `(pkg::LIM)[3]` — the Paren wrapper is
            // semantically transparent, but it defeats every base-shape probe
            // above and below (including the package strip), so the select fell
            // through to a bit-select of the whole-array read and returned 0.
            // Unwrap the wrapper for the package-collection shape and re-enter.
            //
            // Generalised (issue #2029): a `Paren` around a select base is
            // SEMANTICALLY TRANSPARENT — `(arr)[i]` ≡ `arr[i]`, and a packed
            // select `(scalar)[i]` ≡ `scalar[i]` — but it defeats EVERY
            // base-shape probe above and below (the unpacked-array element
            // reads, nested-collection reads, the package strip). That is the
            // shape `let_subst` emits when a let actual is an unpacked
            // array/collection actual (wrapped in a Paren so it binds as one
            // operand, §11.13), so an array-formal let `let lget(a,i)=a[i]`
            // called as `lget(arr,2)` fell through to a bit-select of the
            // whole-array read and returned x. Unwrap and re-enter for ALL
            // bases; the select then resolves through its normal collection
            // arms.
            let unwrap_paren = match &expr.kind {
                ExprKind::Index { expr: base, .. } => {
                    matches!(base.kind, ExprKind::Paren(_))
                }
                ExprKind::RangeSelect(bx_range_select3) => {let base = &bx_range_select3.expr;
                    matches!(base.kind, ExprKind::Paren(_))
                }
                _ => false,
            };
            if unwrap_paren {
                match &expr.kind {
                    ExprKind::Index { expr: base, index } => {
                        let ExprKind::Paren(inner) = &base.kind else {
                            unreachable!()
                        };
                        let rewritten = Expression::new(
                            ExprKind::Index {
                                expr: inner.clone(),
                                index: index.clone(),
                            },
                            expr.span,
                        );
                        return self.eval_expr_ctx(&rewritten, ctx_width);
                    }
                    ExprKind::RangeSelect(bx_range_select4) => {let (base, kind, left, right) = (&bx_range_select4.expr, &bx_range_select4.kind, &bx_range_select4.left, &bx_range_select4.right);
                        let ExprKind::Paren(inner) = &base.kind else {
                            unreachable!()
                        };
                        let rewritten = Expression::new(
                            ExprKind::RangeSelect(Box::new(RangeSelectData {
                                expr: inner.clone(),
                                kind: *kind,
                                left: left.clone(),
                                right: right.clone(),
                            })),
                            expr.span,
                        );
                        return self.eval_expr_ctx(&rewritten, ctx_width);
                    }
                    _ => unreachable!(),
                }
            }

            // §13.5.2: an indexed / part-selected read through a `ref` formal
            // reads the caller's actual (see `ref_formal_redirect_hier`).
            if self.ref_redirect_possible() {
                if matches!(
                    expr.kind,
                    ExprKind::Index { .. } | ExprKind::RangeSelect(_)
                ) {
                    if let Some(rewritten) = self.ref_formal_redirect_inner(expr, false) {
                        return self.eval_expr_ctx(&rewritten, ctx_width);
                    }
                }
                if let Some((fname, storage)) = self.ref_frame_selected_formal(expr)
                    && let Some(live) = self.ref_alias_read(&storage)
                    && let Some(slot) = self
                        .local_stack
                        .last_mut()
                        .and_then(|f| f.make_mut().get_mut(&fname))
                {
                    *slot = live;
                }
                if let Some((name, _)) = self.ref_frame_select_target(expr) {
                    self.ref_alias_refresh_slot(&name);
                }
            }
            // §7.2/§13.4.2: a leaf of an unpacked struct the innermost call frame
            // OWNS — `s.a`, `s.inner.x`, `s.arr[2]`. Read it from the frame, as the
            // write path does; otherwise the lookups below reach module scope and
            // return an unrelated same-named variable's member.
            if let Some(rewritten) = self.super_rewrite(expr) {
                return self.eval_expr_ctx(&rewritten, ctx_width);
            }
            // §25.8/§25.9: any chain rooted at a bound virtual interface reads as
            // a direct access to the bound instance.
            if let Some(rewritten) = self.vif_rebase_expr(expr) {
                return self.eval_expr_ctx(&rewritten, ctx_width);
            }
            if !self.local_stack.is_empty() {
                if let Some(key) = self.frame_leaf_key_of(expr) {
                    if let Some(v) = self.frame_get(&key) {
                        return v.clone();
                    }
                }
                // §7.4.1/§11.5.1: a nested select of a packed variable the frame
                // owns, placed as its write is (`frame_packed_select_write`).
                if Self::select_of_select(expr)
                    && let Some(v) = self.formal_collection_packed_read(expr)
                {
                    return v;
                }
                if Self::select_of_select(expr)
                    && let Some(v) = self.frame_packed_select_read(expr)
                {
                    return v;
                }
            }
            // §6.21: a `static` subroutine local is a LIVE cell shared across ALL
            // simultaneous activations — including re-entrant/recursive ones. Read
            // the committed value from `static_local_vars` rather than this
            // recursion window's snapshot frame, so mutations inside an inner
            // activation are instantly visible to the caller's frames (otherwise a
            // recursive phase re-entry / method would reset the static to its
            // per-window initialiser and livelock). Skipped during elaboration-time
            // constant-function evaluation, where §13.4.3 makes each such call
            // independent.
            if !self.in_const_param_eval && !self.static_local_names.is_empty() {
                if let ExprKind::Ident(h) = &expr.kind {
                    if h.path.len() == 1 && h.path[0].selects.is_empty() {
                        let n = &h.path[0].name.name;
                        if n.as_bytes()
                            .first()
                            .is_some_and(|&b| self.static_local_first[b as usize])
                            && self.static_local_names.contains(n.as_str())
                            && let Some(k) = self.static_local_key_for(n)
                        {
                            if self.static_local_keys.contains(&k)
                                && let Some(v) = self.static_local_vars.get(&k).cloned()
                            {
                                return v;
                            }
                        }
                    }
                }
            }
            // §8.9/§7.2.1: a member of a class STATIC property whose type is a
            // packed struct (`Cls::sp.m`, `h.sp.m`, `sp.m` in the class) slices
            // the shared static cell by the struct layout. It is not a class
            // aggregate (no object holds it): the aggregate arm below read the
            // object's own cell, and the later arms a 32-bit 0.
            // No object need exist: a static is reachable through its class.
            // §23.8. After reference, interface and static-local rewrites,
            // a registered single-segment RTL signal does not need another
            // walk through class, aggregate and zero-argument call lookup.
            if let ExprKind::Ident(h) = &expr.kind
                && let [seg] = h.path.as_slice()
                && h.root.is_none()
                && seg.selects.is_empty()
                && self.module.classes.is_empty()
                && !self.ref_redirect_possible()
                && self.clocking_array_leaves.is_empty()
                && !self.any_events_possible()
                && !self.name_stats_on
                && (h.module_scoped || self.local_stack.last().is_none_or(|f| !f.contains_key(&seg.name.name)))
                && let Some(v) = self.registered_leaf_read(h, &seg.name.name)
            {
                return v;
            }
            if let Some(v) = self.static_packed_member_value(expr) {
                return v;
            }
            // §7.2/§18.4: a leaf of an unpacked-struct CLASS PROPERTY at any
            // depth — `o.n.inner.a`, `o.s.arr[1]`, `o.arr[0].a`. The member-access
            // read arm resolves only ONE level below the property, and the ident
            // arm sees just the base of an index, so anything deeper fell through
            // to a bit-select or a stale module-scope leaf. A part-select
            // (`o.pkt.mem[1][255:248]`) rides along: the same select-aware walk
            // resolves the element first.
            if matches!(
                expr.kind,
                ExprKind::Index { .. } | ExprKind::MemberAccess(_) | ExprKind::RangeSelect(_)
            ) && !self.no_class_objects()
                && Self::chain_maybe_class_agg(
                    expr,
                    self.this_stack.last().copied().flatten().is_some(),
                )
            {
                if let Some(r) = self.class_agg_member(expr) {
                    return self.read_class_agg(&r);
                }
            }
            // §7.2/§18.4: a WHOLE unpacked-struct class property read as a value —
            // `return s;` from a method, `v = obj.s;`. Its members are per-instance
            // cells with no container, so the lookups further down returned the
            // property's unused scalar cell (zero) instead of the members.
            if !self.no_class_objects() {
                if let ExprKind::Ident(h) = &expr.kind {
                    if (h.path.len() >= 2 || self.this_stack.last().copied().flatten().is_some())
                        && h.path.iter().all(|p| p.selects.is_empty())
                        && h.path
                            .last()
                            .is_some_and(|p| self.struct_prop_name_possible(&p.name.name))
                    {
                        if let Some((handle, prop)) = self.class_prop_receiver(expr) {
                            if let Some(su) = self.class_prop_struct(handle, &prop) {
                                if Self::spreads_member_wise(&su) {
                                    if let Some(v) = self.pack_class_unpacked(handle, &prop, &su) {
                                        return v;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // §13.4.1: a member of a call result whose return type is an unpacked
            // struct. Gated on the chain actually ending in a call, so nothing else
            // pays for the walk.
            if matches!(
                expr.kind,
                ExprKind::MemberAccess(_) | ExprKind::Index { .. }
            ) && Self::chain_has_call_base(expr)
            {
                if let Some(held) = self.held_call_select(expr) {
                    return self.eval_expr_ctx(&held, ctx_width);
                }
                if let Some(v) = self.eval_unpacked_call_member(expr) {
                    return v;
                }
            }
            // §13.4.1: a nested class's bare static function uses exactly the
            // same dispatch as its parenthesized call, retaining the full scope
            // and specialization before the value-read path strips wrappers.
            if let ExprKind::MemberAccess(bx_member_access2) = &expr.kind
                && !matches!(&bx_member_access2.expr.kind, ExprKind::Ident(h) if h.path.len() == 1)
                && self
                    .class_member_names()
                    .static_methods
                    .contains(&bx_member_access2.member.name)
                && let Some(root) = Self::class_scope_root(&bx_member_access2.expr)
                && (self.module.classes.contains_key(root) || self.module.packages.contains(root))
                && !self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(root))
                && !self.signal_name_to_id.contains_key(root)
                && let Some(scope) = Self::class_scope_chain(&bx_member_access2.expr)
                && let Some((base, _)) = self.resolve_class_scope_prefix(&scope)
                && self.is_static_method(&base, &bx_member_access2.member.name)
                && self.class_parameterless_function(&base, &bx_member_access2.member.name)
            {let (_recv, _member) = (&bx_member_access2.expr, &bx_member_access2.member);
                return self.eval_call(expr, &[]);
            }
            // A parameterized-class specialization (`C#(...)`) in value context
            // evaluates as its base reference — strip the `Specialization`
            // wrapper(s) from the member/ident chain so resolution sees the same
            // shape as the pre-`Specialization` AST. The `#(...)` text only matters
            // for per-spec static keying (handled at the static-dispatch sites).
            // Keeps behavior identical to before.
            if Self::expr_has_specialization(expr) {
                // Set the active specialization (for per-spec static keying) while
                // resolving the stripped shape, e.g. `C#(params)::prop` reads the
                // per-spec static cell. Restore afterward.
                //
                // Keep `current_spec` set to the enclosing spec while resolving
                // the call's specialization: `resolve_call_spec_params` resolves
                // class-local typedef args (e.g. `special_comp_type`) through
                // `resolve_typedef_spec`, which reads `self.current_spec`.
                let saved = self.current_spec.clone();
                let lexical = self.lexical_spec();
                let extracted = self.resolve_call_spec_params(Self::extract_call_spec(expr), &lexical);
                if let Some((ref base, ref sig)) = extracted {
                    self.ensure_spec_statics(base, sig);
                }
                self.current_spec = extracted.or(saved.clone());
                let v = self.eval_expr_ctx(&Self::strip_spec_shape(expr), ctx_width);
                self.current_spec = saved;
                return v;
            }
        }
        let whole = expr;
        match &expr.kind {
            ExprKind::Number(num) => {
                let v = self.eval_number(num);
                // §5.7.1: an UNSIZED based literal whose leftmost digit is x
                // or z extends with x/z (not 0) to the assignment context —
                // `reg [63:0] a = 'hx3x2x1x0` is xxxxxxxxx3x2x1x0 (ivtest
                // sv_packed_port2: the zero-extension made undriven struct
                // elements read 00 and drove ~00=ff where the reference
                // keeps x). Sized literals already extend inside
                // eval_number; only the context-driven widening is handled
                // here.
                if ctx_width > v.width {
                    if let crate::ast::expr::NumberLiteral::Integer {
                        size: None,
                        base:
                            crate::ast::expr::NumberBase::Hex
                            | crate::ast::expr::NumberBase::Octal
                            | crate::ast::expr::NumberBase::Binary,
                        value,
                        ..
                    } = &**num
                    {
                        let lead = value.chars().find(|c| *c != '_');
                        if let Some(c @ ('x' | 'X' | 'z' | 'Z' | '?')) = lead {
                            let fill = if matches!(c, 'x' | 'X') {
                                Value::all_x(ctx_width - v.width)
                            } else {
                                Value::all_z(ctx_width - v.width)
                            };
                            return Value::concat(&[fill, v]);
                        }
                    }
                }
                v
            }
            ExprKind::StringLiteral(s) => {
                // IEEE 1800-2023 §5.9 / §6.16: A string literal is a packed array
                // of 8-bit characters; an empty string literal `""` in an integral
                // context is 8'h00 (`Value::zero(8)`). When converted to `string`,
                // NUL bytes are removed. `Value::from_sv_string_literal` maps chars
                // > 0x7F to Latin-1 bytes (1 byte per char) and an empty literal to
                // `zero(8)`.
                Value::from_sv_string_literal(s)
            }
            ExprKind::Ident(hier) => {
                if hier.root == Some(crate::ast::expr::HierRoot::Root)
                    && hier.path.len() > 1
                    && !self.packed_struct_layouts.is_empty()
                    && let Some(v) = self.parent_packed_member(hier)
                {
                    return v;
                }
                // §14.3: the flat spelling of `cb.sig[i]` (the select on the
                // last segment) on an unpacked-array clockvar.
                if !self.clocking_array_leaves.is_empty()
                    && hier.path.len() >= 2
                    && let Some((last, owner)) = hier.path.split_last()
                    && let [sel] = last.selects.as_slice()
                    && self.clocking_array_leaves.contains(last.name.name.as_str())
                    && owner.iter().all(|s| s.selects.is_empty())
                {
                    let mut base = hier.clone();
                    base.path.last_mut().unwrap().selects.clear();
                    base.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    base.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let base = Expression::new(ExprKind::Ident(Box::new(*base)), expr.span);
                    if let Some(v) = self.clocking_array_elem_read(&base, sel) {
                        return v;
                    }
                }
                if !self.clocking_array_leaves.is_empty()
                    && let Some(v) = self.clocking_array_member_read(expr)
                {
                    return v;
                }
                // §13.5.2: a selected read through a `ref` formal reads the
                // caller's actual (see `ref_formal_redirect_hier`).
                if self.ref_redirect_possible() {
                    if let Some(nh) = self.ref_formal_redirect_hier(hier, false) {
                        let rewritten = Expression::new(ExprKind::Ident(Box::new(nh)), expr.span);
                        return self.eval_expr_ctx(&rewritten, ctx_width);
                    }
                    if let Some((name, _)) = self.ref_frame_select_target(expr) {
                        self.ref_alias_refresh_slot(&name);
                    }
                }
                if hier.path.len() == 3 && hier.path[1].name.name == "type_option" {
                    if let Some((cg, field)) = self.cg_type_option_path(hier) {
                        if let Some(v) = self.cg_type_option_get(&cg, &field) {
                            return v;
                        }
                    }
                }
                if let Some(field) = Self::cg_option_ident_field(hier) {
                    if let Some(idx) = self.cg_option_target(hier) {
                        let field = field.to_string();
                        if let Some(v) = self.cg_option_read(idx, &field) {
                            return v;
                        }
                    }
                }
                // §19.7: `g.cp.option.weight` — an option of a coverpoint or cross.
                if hier.path.len() >= 4 && Self::cg_option_ident_field(hier).is_some() {
                    if let Some(v) = self.cg_item_option_read(hier) {
                        return v;
                    }
                }
                // §26.3: a PACKAGE-scoped reference (`P::s.x` = [P, s, x])
                // reads exactly like the bare `s.x` — the prefix carries no
                // hierarchy at runtime, but every shape-keyed branch below
                // (2-segment struct slices, enum members, …) would miss the
                // 3-segment form. Strip the prefix once and re-enter.
                if hier.path.len() >= 2
                    && hier.path[0].selects.is_empty()
                    && self.module.packages.contains(&hier.path[0].name.name)
                    // §8.25.1: `pkg::Class::static_coll` (see
                    // strip_package_lvalue) keeps its qualifier.
                    && !(hier.path.len() >= 3
                        && hier.path[1].selects.is_empty()
                        && self.pkg_class_static_member(
                            &hier.path[0].name.name,
                            &hier.path[1].name.name,
                            &hier.path[2].name.name,
                        ))
                    && !self
                        .signal_name_to_id
                        .contains_key(hier.path[0].name.name.as_str())
                    && !self.sig_contains_key(&hier.path[0].name.name)
                    && !self.module.classes.contains_key(&hier.path[0].name.name)
                {
                    // §26.3: `P::x` (len 2) resolved through the BARE-name
                    // fallback, so two packages declaring the same parameter
                    // name collided and the reference read whichever package
                    // elaborated last (`p1::step` gave p2's value — ivtest
                    // sv_package2). Prefer the package's own qualified
                    // registration; the bare fallback still covers everything
                    // that has no qualified entry.
                    if hier.path.len() == 2 && hier.path[1].selects.is_empty() {
                        let qual =
                            format!("{}::{}", hier.path[0].name.name, hier.path[1].name.name);
                        if let Some(v) = self.module.parameters.get(&qual) {
                            return v.clone();
                        }
                    }
                    // Keep `P::x` (len 2) on the existing paths — those work
                    // via the bare-name fallbacks; only deeper paths need the
                    // reshape.
                    if hier.path.len() >= 3 {
                        // §26.3: a qualified struct parameter's layout and
                        // fields belong to the declaring package.
                        let key = format!("{}::{}", hier.path[0].name.name, hier.path[1].name.name);
                        if self.module.packed_struct_fields.contains_key(&key)
                            && hier.path[1..].iter().all(|seg| seg.selects.is_empty())
                        {
                            let members = hier.path[2..].iter().map(|seg| seg.name.name.as_str())
                                .collect::<Vec<_>>().join(".");
                            if let Some(field) = self.module.parameters.get(&format!("{key}.{members}")) {
                                return field.clone();
                            }
                        }
                        let mut stripped = hier.clone();
                        stripped.path.remove(0);
                        // §26.3: a contested package variable's own storage.
                        if let Some(q) =
                            self.pkg_var_storage(&hier.path[0].name.name, &hier.path[1].name.name)
                        {
                            stripped.path[0].name.name = q;
                        }
                        stripped.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                        stripped.cached_resolved_name = crate::ast::cache::NameCache::new();
                        let e2 = Expression::new(ExprKind::Ident(Box::new(*stripped)), expr.span);
                        return self.eval_expr_ctx(&e2, ctx_width);
                    }
                }
                // §13.4.1: `obj.method` with NO parens invokes a parameterless
                // function. The MemberAccess shape (`obj.method`) already
                // dispatches it; the FLATTENED 2-segment `Ident([obj, method])`
                // (how `t1.randomize & t2.randomize` parses) fell through to a
                // property read and returned 0 WITHOUT running the function —
                // so UVM's `assert(t1.randomize & t2.randomize)` never
                // randomized `t1`/`t2` (fields stayed 0). Mirror the
                // MemberAccess dispatch: if the base is a live class handle
                // whose type declares a parameterless function `method`, call
                // it and use its return. Guarded to the 2-segment flat form so
                // struct-member / enum / signal-path reads keep their own arms.
                if hier.path.len() == 2
                    && hier.path[1].selects.is_empty()
                    && hier.path[0].selects.is_empty()
                    && self.bare_name_is_class_channel(&hier.path[0].name.name)
                {
                    let base_name = hier.path[0].name.name.as_str();
                    let member = hier.path[1].name.name.clone();
                    if let Some(handle) = self.eval_ident_handle(base_name) {
                        if handle != 0 {
                            let cls = self
                                .heap
                                .get(handle)
                                .and_then(|o| o.as_ref())
                                .map(|i| i.class_name.to_string());
                            if let Some(cn) = cls {
                                if self.class_bare_method(&cn, &member) {
                                    let r = self.exec_method_call(handle, &member, &[]);
                                    self.return_flag = false;
                                    return r;
                                }
                            }
                        }
                    }
                }
                // §18.4: `<obj>.<agg_prop>.<member>` / `<agg_prop>.<member>`
                // that parsed as a FLAT hier ident — same aggregate-class-
                // property storage as the `MemberAccess` shape (see there).
                if hier.path.len() >= 2 && !self.no_class_objects() {
                    if let Some(r) = self.class_agg_member(expr) {
                        return self.read_class_agg(&r);
                    }
                    // §7.2, §8.4: a property of the object a class-handle
                    // member of an unpacked-struct property refers to
                    // (`o.r.h.k`).
                    if hier.path.len() >= 3
                        && let Some(v) = self.struct_handle_leaf_member(expr)
                    {
                        return v;
                    }
                    // Whole unpacked-struct class-property read (`c.first`
                    // where `first` is a struct): assemble the member cells.
                    if let Some(v) = self.try_read_whole_struct_class_prop(expr) {
                        return v;
                    }
                }
                // §7.3.2 tagged-union member read (`t.Valid`, `ip.Jmp.JmpC.addr`).
                if hier.path.len() >= 2 {
                    if let Some(v) = self.read_tagged_union_member_chain(expr) {
                        return v;
                    }
                    if hier.path.len() == 2 {
                        let base = hier.path[0].name.name.as_str();
                        if self.active_union_tag.contains_key(base) {
                            let (base, member) =
                                (base.to_string(), hier.path[1].name.name.clone());
                            if let Some(v) = self.tagged_union_member(&base, &member) {
                                return v;
                            }
                        }
                    }
                }
                // `item.field` / `i.field` inside a `with` filter over a struct
                // queue. `item_alias` aliases the current element's flat name;
                // the head is the active iterator name (`locator_iter`).
                if hier.path.len() >= 2 {
                    if let Some(alias) = self.item_alias.clone() {
                        if hier.path[0].name.name == self.locator_iter {
                            let rest = hier.path[1..]
                                .iter()
                                .map(|s| s.name.name.as_str())
                                .collect::<Vec<_>>()
                                .join(".");
                            if let Some(v) =
                                self.get_signal_value_by_name(&format!("{}.{}", alias, rest))
                            {
                                return v;
                            }
                        }
                    }
                }
                // Unpacked-struct member path (e.g. `t_unpacked_struct.val_r`)
                // is pre-registered as a separate signal by elaboration.
                // Prefer the separate-signal read so VPI-forced values stay
                // in sync with the SV-visible value. Skip short idents and
                // the dotted name `Class::static_prop` (handled below).
                // §13.4.2: a member of a SUBROUTINE-LOCAL struct lives in the
                // call frame under its dotted name — that is exactly where the
                // write path puts it. The global lookup just below has no frame
                // check, so a callee whose local shares a bare name with any
                // process-block local elsewhere read back THAT variable's
                // member and its own write appeared to vanish: a function
                // writing `s.a = 8'h32` returned the caller's `s.a`. The frame
                // check further down never ran, because this returned first.
                if hier.path.len() > 1 && hier.path.iter().all(|s| s.selects.is_empty()) {
                    if let Some(locals) = self.local_stack.last() {
                        let dotted = hier
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        if let Some(v) = locals.get(&dotted) {
                            return v.clone();
                        }
                    }
                }
                // LRM §15.5.3: `e.triggered` on a named/class event.
                // Match BEFORE class-property / hierarchical signal lookup
                // when the prefix is a known event so object event properties
                // don't short-circuit to raw X, while ordinary properties named
                // `triggered` still fall through.
                if hier.path.len() >= 2
                    && hier.path.last().map(|s| s.name.name.as_str()) == Some("triggered")
                {
                    let head = hier_prefix(hier);
                    let head_expr = Expression::new(ExprKind::Ident(Box::new(head)), expr.span);
                    if let Some(fired) = self.event_triggered_now(&head_expr) {
                        return if fired {
                            Value::ones(1)
                        } else {
                            Value::zero(1)
                        };
                    }
                }
                // §16.13.6: `s.triggered` / `s.matched` on a named sequence
                // reads the time step of its last match's end. Any other head
                // name is turned away by `seq_endpoint_leaves` first.
                if hier.path.len() >= 2
                    && !self.seq_endpoint_leaves.is_empty()
                    && let Some(last) = hier.path.last()
                    && last.selects.is_empty()
                    && matches!(last.name.name.as_str(), "triggered" | "matched")
                    && self
                        .seq_endpoint_leaf_listed(&hier.path[hier.path.len() - 2].name.name)
                {
                    let head = Expression::new(ExprKind::Ident(Box::new(hier_prefix(hier))), expr.span);
                    if let Some(v) = self.seq_method_value(&head, &last.name.name) {
                        return v;
                    }
                }
                // §15.5.5.3: non-scalar / class-member event handle in boolean
                // context (`e.ev`, `u.sub_e`, `arr[i]`) must precede generic
                // property / hierarchical signal reads.
                if self.any_events_possible()
                    && (hier.path.len() > 1 || !hier.path[0].selects.is_empty())
                {
                    let leaf = hier.path.last().unwrap().name.name.as_str();
                    if self.class_event_names().contains(leaf)
                        || self.module.events.contains(leaf)
                        || self
                            .module
                            .events
                            .contains(self.resolve_hier_name(hier).as_ref())
                    {
                        if let Some(v) = self.event_bool_value(expr) {
                            return v;
                        }
                    }
                }
                // §8.9: a static property through a handle, null or not,
                // names the shared cell of the handle's declared class.
                if hier.path.len() == 2
                    && hier.path[1].selects.is_empty()
                    && !self.module.classes.is_empty()
                    && !self.starts_with_class(hier)
                    && self
                        .class_member_names()
                        .statics
                        .contains(hier.path[1].name.name.as_str())
                {
                    let mut head = hier.path[0].clone();
                    head.selects.clear();
                    let head_id = HierarchicalIdentifier {
                        root: hier.root.clone(),
                        module_scoped: hier.module_scoped,
                        path: vec![head],
                        span: hier.span,
                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                        bound: crate::ast::binding::Bound::UNSET,
                    };
                    let resolved = self.resolve_hier_name(&head_id).into_owned();
                    let obj = &hier.path[0].name.name;
                    let h = if hier.path[0].selects.is_empty() {
                        self.eval_ident_handle(obj)
                            .filter(|&h| h != 0 && h < self.heap.len())
                            .unwrap_or(0)
                    } else {
                        0
                    };
                    if let Some(v) = self.static_read_via_handle(
                        h,
                        Some(obj),
                        Some(&resolved),
                        &hier.path[1].name.name,
                    ) {
                        return v;
                    }
                }
                if hier.path.len() == 2 {
                    // A variable holding a live object shadows any signal or
                    // instance of the same name: `core.n` with a local `core`
                    // read x when a sibling instance was also called `core`,
                    // because the dotted signal lookup ran first and answered
                    // for the instance.
                    if hier.path[0].selects.is_empty()
                        && hier.path[1].selects.is_empty()
                        && !self.no_class_objects()
                        && self.bare_name_is_class_channel(&hier.path[0].name.name)
                    {
                        if let Some(hval) = self.eval_ident_handle(&hier.path[0].name.name) {
                            if hval != 0 {
                                if let Some(v) = self
                                    .heap
                                    .get(hval)
                                    .and_then(|o| o.as_ref())
                                    .and_then(|inst| inst.read_prop(&hier.path[1].name.name))
                                {
                                    return v.clone();
                                }
                            }
                        }
                    }
                    let dotted = format!("{}.{}", hier.path[0].name.name, hier.path[1].name.name);
                    if let Some(v) = self.get_signal_value_by_name(&dotted) {
                        return v;
                    }
                    // §4c: `h.prop` where `h` is a MODULE-SCOPE class-handle
                    // variable. No composed signal exists (the hit above wins
                    // for real instance paths), so resolve the head to its
                    // heap object and read the property — previously this
                    // fell through and returned x.
                    if hier.path[0].selects.is_empty()
                        && hier.path[1].selects.is_empty()
                        && self.bare_name_is_class_channel(hier.path[0].name.name.as_str())
                    {
                        let head = hier.path[0].name.name.as_str();
                        let field = hier.path[1].name.name.as_str();
                        if let Some(hval) = self.eval_ident_handle(head) {
                            if hval != 0 {
                                if let Some(v) = self
                                    .heap
                                    .get(hval)
                                    .and_then(|o| o.as_ref())
                                    .and_then(|inst| inst.read_prop(field))
                                {
                                    return v.clone();
                                }
                            } else if let Some(v) = self.null_channel_member_value(head, field) {
                                // The handle is null: a declared header value
                                // parameter or class localparam still resolves
                                // from the receiver's declared specialization
                                // (see the helper).
                                return v;
                            }
                        }
                    }
                }
                // LRM §14.3 clocking-block input read — `cb.<sig>` returns
                // the snapshot taken at the block's most recent clock edge.
                // §8.9, §8.23: a chain from a static property of a class that
                // is named by a typedef of its specialization (`nl::st.d`).
                if hier.path.len() >= 3
                    && hier.path.iter().all(|s| s.selects.is_empty())
                    && !self.no_class_objects()
                    && !self.module.classes.contains_key(&hier.path[0].name.name)
                    && self
                        .scoped_static_handle(&hier.path[0].name.name, &hier.path[1].name.name)
                        .is_some()
                {
                    let last = hier.path.len() - 1;
                    let mut prefix = (**hier).clone();
                    prefix.path.truncate(last);
                    prefix.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    prefix.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let owner = Expression::new(ExprKind::Ident(Box::new(prefix)), hier.span);
                    if let Some(h) = self.eval_handle_expr(&owner).filter(|&h| h != 0)
                        && let Some(v) = self.read_member_value(h, &hier.path[last].name.name)
                    {
                        return v;
                    }
                }
                // `w.r.c` with three or more segments: a handle chain. The
                // two-segment case above reads the property off the head
                // handle; longer chains had no such path and fell through to
                // hierarchical-name resolution, which inside a sub-instance
                // applied the instance scope hint and read x (the same chain
                // parenthesised, `(w.r).c`, or split in two steps was fine).
                // Walk the handles property by property; any miss falls
                // through to the existing resolution unchanged.
                if hier.path.len() >= 3
                    && hier.path.iter().all(|s| s.selects.is_empty())
                    && !self.no_class_objects()
                    && self.bare_name_is_class_channel(hier.path[0].name.name.as_str())
                {
                    let head = hier.path[0].name.name.as_str();
                    // §8.23: `C::p.x` starts at the static property of the
                    // class, not at the variable `C`.
                    let first = if self.starts_with_class(hier) { 2 } else { 1 };
                    let head_handle = if head == "this" {
                        self.this_stack.last().copied().flatten()
                    } else if first == 2 {
                        self.static_prop_key(head, &hier.path[1].name.name)
                            .and_then(|key| self.class_statics.get(&key)?.to_u64())
                            .and_then(|h| usize::try_from(h).ok())
                    } else {
                        self.eval_ident_handle(head)
                    };
                    if let Some(mut h) = head_handle {
                        let mut ok = h != 0;
                        let last = hier.path.len() - 1;
                        // (owner, property) when the final hop holds null.
                        let mut null_in: Option<(usize, &str)> = None;
                        for (k, seg) in hier.path[..last].iter().enumerate().skip(first) {
                            if !ok {
                                break;
                            }
                            if k == last - 1 {
                                null_in = Some((h, seg.name.name.as_str()));
                            }
                            // §8.9: a static property is a hop too.
                            match self.member_handle(h, &seg.name.name) {
                                Some(next)
                                    if next != 0
                                        && self
                                            .heap
                                            .get(next)
                                            .is_some_and(|o| o.is_some()) =>
                                {
                                    h = next;
                                }
                                _ => ok = false,
                            }
                        }
                        if !ok {
                            // §8.9: a static through a null property is the
                            // property's declared class's shared cell.
                            if let Some((owner, prop)) = null_in {
                                let m = &hier.path[last].name.name;
                                if let Some((cn, spec)) =
                                    self.null_property_static_target(owner, prop, m)
                                {
                                    if let Some(v) = self.static_read_in(&cn, spec, m) {
                                        return v;
                                    }
                                }
                            }
                        }
                        if ok {
                            // §8.9: a static at the end of the chain is the
                            // class's shared cell.
                            if let Some(v) = self.static_read_via_handle(
                                h,
                                None,
                                None,
                                &hier.path[last].name.name,
                            ) {
                                return v;
                            }
                            if let Some(v) =
                                self.heap.get(h).and_then(|o| o.as_ref()).and_then(|inst| {
                                    inst.read_prop(&hier.path[last].name.name)
                                })
                            {
                                return v.clone();
                            }
                        }
                    }
                }
                if hier.path.len() >= 2
                    && hier.path.last().is_some_and(|s| s.selects.is_empty())
                {
                    // §27.6: `gen[1].cb.a` names the block of copy 1.
                    let scoped = self.clocking_scoped_read_segs(hier);
                    let segs = Self::clocking_segs(hier, &scoped);
                    if let Some(v) = self.try_clocking_signal_read(&segs) {
                        return v;
                    }
                }
                // §6.19.6: enum methods written WITHOUT parentheses parse as a
                // hierarchical Ident, e.g. `color1.num` -> path=[color1, num].
                // Route to the enum-method evaluator when the prefix is an
                // enum-typed variable (guarded so a real hier signal whose leaf
                // happens to be one of these names is unaffected).
                if hier.path.len() >= 2
                    && hier
                        .path
                        .last()
                        .map(|s| s.selects.is_empty())
                        .unwrap_or(false)
                {
                    let mname = hier.path.last().unwrap().name.name.clone();
                    if matches!(
                        mname.as_str(),
                        "num" | "first" | "last" | "next" | "prev" | "name"
                    ) {
                        // §5.13, §6.19.5: paren-less enum methods read their
                        // declared enum type directly (matching paren'd calls),
                        // before falling back to collection/hierarchical lookup.
                        let recv = self.method_receiver_expr(hier, hier.path.len() - 1);
                        if let Some(v) = self.enum_method_on_receiver(&recv, &mname, &[]) {
                            return v;
                        }
                        let head = hier_prefix(hier);
                        if head
                            .path
                            .last()
                            .map(|s| s.selects.is_empty())
                            .unwrap_or(false)
                        {
                            let bare = head.path.last().unwrap().name.name.clone();
                            let is_enum_var = self
                                .type_name_of_var(&bare)
                                .map(|tn| self.module.enum_members.contains_key(&tn))
                                .unwrap_or(false)
                                || self.module.enum_members.contains_key(&bare)
                                || self
                                    .local_typedef_type_of(&bare)
                                    .or_else(|| self.var_typedef_types.get(&bare).cloned())
                                    .is_some_and(|tn| {
                                        self.module.enum_members.contains_key(&tn)
                                    });
                            if is_enum_var {
                                if let Some(v) = self.eval_builtin_method(&bare, &mname, &[]) {
                                    return v;
                                }
                                return self.eval_call_inner(expr, &[]);
                            }
                        }
                    }
                }
                if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
                    let name = &hier.path[0].name.name;
                    // §13.5.2: an ALIASED `ref` formal reads the caller's
                    // storage NOW — external writes made while this call was
                    // suspended must be visible (see `ref_alias_stack`). The
                    // storage is read BY NAME, not by re-evaluating the ident:
                    // a formal named like its actual (`task t(ref int foo);
                    // t(foo)`) would otherwise hit the callee frame's own
                    // copy (or recurse into this redirect).
                    if let Some(storage) = self
                        .ref_alias_stack
                        .last()
                        .and_then(|m| m.get(name.as_str()))
                        .cloned()
                    {
                        if let Some(v) = self.ref_alias_read(&storage) {
                            return v;
                        }
                    }
                    // §15.5.5.3: an event handle in a Boolean/value context
                    // evaluates to 1'b1 if non-null and 1'b0 if null.
                    if self.any_events_possible()
                        && (self.local_event_handle(name).is_some()
                            || self.module.events.contains(name.as_str())
                            || self.event_aliases.contains_key(name.as_str())
                            || (!self.ref_binding_stack.is_empty()
                                && self
                                    .ref_binding_stack
                                    .iter()
                                    .rev()
                                    .any(|m| m.contains_key(name.as_str())))
                            || (self.this_stack.last().copied().flatten().is_some()
                                && self.class_event_names().contains(name.as_str())))
                    {
                        if let Some(v) = self.event_bool_value(expr) {
                            return v;
                        }
                    }
                    // §11.13: a free identifier of a design-element `let` body
                    // binds in the let's declaring scope — a same-named CALLER
                    // block local does not shadow it.
                    if !hier.module_scoped
                        && let Some(locals) = self.local_stack.last()
                    {
                        if let Some(val) = locals.get(name) {
                            return val.clone();
                        }
                    }
                    // LRM §25.8: virtual-interface property read as a
                    // scalar value. Without an explicit member, the
                    // property's "value" is the binding existence —
                    // bound → non-zero (the bound instance's hashed
                    // sentinel handle), unbound → 0 (null). Drives the
                    // `vif == null` / `vif != null` idiom.
                    if let Some(Some(handle)) = self
                        .this_stack
                        .last()
                        .filter(|_| self.class_member_names().vif_props.contains(name.as_str()))
                    {
                        // Own or inherited (§8.13), instance or static.
                        let slot = self
                            .heap
                            .get(*handle)
                            .and_then(|o| o.as_ref())
                            .and_then(|i| self.vif_slot(&i.class_name, *handle, name));
                        if let Some((slot, _)) = slot {
                            return if self.virtual_iface_bindings.contains_key(&slot) {
                                Value::from_u64(1, 32)
                            } else {
                                Value::zero(32)
                            };
                        }
                    }
                    // A `static` class property must NOT be read from the
                    // instance's `properties` map: each specialization's
                    // singleton carries a stale construction-time copy that
                    // diverges from the shared static cell. Defer
                    // to the `class_static_get` fallback below. LRM §8.9:
                    // a static property has ONE cell shared across all
                    // instances.
                    // Borrowed walk + borrowed key: this is the bare-name
                    // property read, the most frequent operation in class
                    // code, and it used to allocate three times per read (the
                    // class-context name, one `extends` clone per ancestor
                    // level, and the property key).
                    let is_static_prop = match self.class_context_stack.last() {
                        Some(Some(_))
                            if !self.class_member_names().statics.contains(name.as_str()) =>
                        {
                            false
                        }
                        Some(Some(ctx)) => {
                            let mut cur: Option<&str> = Some(ctx.as_str());
                            let mut found = false;
                            while let Some(cn) = cur {
                                let Some(cd) = self.module.classes.get(cn) else {
                                    break;
                                };
                                if cd.static_properties.contains(name) {
                                    found = true;
                                    break;
                                }
                                // §8.14: the nearest declaration wins; an
                                // instance property hides an ancestor's static.
                                if cd.properties.contains_key(name) {
                                    break;
                                }
                                cur = cd.extends.as_deref();
                            }
                            found
                        }
                        _ => false,
                    };
                    if !is_static_prop {
                        if let Some(Some(handle)) = self.this_stack.last().copied() {
                            if handle == 0 && self.dyn_name_lookup_innermost(name).is_none()
                                && self.null_this_property_fault(handle, name)
                            {
                                return Value::new(32);
                            }
                            // §8.10: a shadowed property resolves to the copy
                            // the EXECUTING method's class declares, not the
                            // leaf's.
                            let shadowed = self.shadowed_prop_key(name, false);
                            let key: &str = shadowed.as_deref().unwrap_or(name.as_str());
                            // An unpacked-struct property is stored member-wise
                            // (`<prop>.<member>` cells); any container cell is
                            // stale, so assemble the members on a whole read.
                            if let Some(v) = self.read_whole_struct_class_prop(handle, key) {
                                return v;
                            }
                            if self.name_stats_on {
                                self.name_stats[3].set(self.name_stats[3].get() + 1);
                            }
                            let prop_end = key.find('.').unwrap_or(key.len());
                            if key[..prop_end].contains("][")
                                && let Some(v) =
                                    self.get_signal_value_by_name(&format!("{handle}#{key}"))
                            {
                                return v;
                            }
                            if let Some(Some(instance)) = self.heap.get(handle) {
                                if let Some(val) = instance.read_prop(key) {
                                    return val.clone();
                                }
                            }
                        }
                    }
                    // Class VALUE parameter of a specialized class, referenced
                    // bare inside a STATIC method (no instance → not in
                    // `properties`). Resolve from the active specialization
                    // BEFORE the static-property fallback, which would return
                    // the declared default instead (e.g.
                    // `object_registry#(T,"base_class")::get_type_name()`
                    // must return the string param `Tname`, not `<unknown>`).
                    if self.plain_constant_scope(name).is_none()
                        && let Some(v) = self.resolve_value_param_from_spec(name)
                    {
                        return v;
                    }
                    // §6.19: an enum member declared in THIS class (or an
                    // ancestor) is an inner-scope constant and must beat the
                    // design-wide fallback below. Enum members are also
                    // registered under their bare name in one flat namespace,
                    // so without this a same-named member of an unrelated
                    // class — whichever elaborated last — silently won.
                    if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
                        if let Some(v) = self.class_enum_member(&ctx, name) {
                            return v;
                        }
                    }
                    // Static class property referenced bare inside a method.
                    if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
                        if let Some(v) = self.class_static_get(&ctx, name) {
                            return v;
                        }
                    }
                    // §13.4.1: a bare PARAMETERLESS INSTANCE method name with
                    // NO parens inside a class method — `count`, `get_action`,
                    // `tag;`. `this` is bound, the name matched no property
                    // (read above) but the executing class's inheritance chain
                    // declares it as a no-argument, non-static function; invoke
                    // it on `this` and use its return. Property / vif / static
                    // reads above all win, so a name that IS a property never
                    // dispatches here.
                    if let Some(Some(this_h)) = self.this_stack.last().copied() {
                        if let Some(inst) = self.heap.get(this_h).and_then(|o| o.as_ref()) {
                            let cname = inst.class_name.to_string();
                            if self.class_parameterless_function(&cname, name)
                                && !self.is_static_method(&cname, name)
                            {
                                let r = self.exec_method_call(this_h, name, &[]);
                                self.return_flag = false;
                                return r;
                            }
                        }
                    }
                    // §13.5.1/§8.10: a bare NO-ARGUMENT STATIC function of the
                    // executing class chain (`type_name` inherited from
                    // `holder #(int, "ext")`) is a call as well; it runs
                    // under the specialization the chain binds.
                    // Borrowed test first: this point is reached by every
                    // unresolved bare name in a method.
                    let static_fn = match self.class_context_stack.last() {
                        Some(Some(ctx))
                            if self.class_member_names().static_methods.contains(name) =>
                        {
                            self.is_static_method(ctx, name)
                                && self.class_parameterless_function(ctx, name)
                        }
                        _ => false,
                    };
                    if static_fn && let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
                        let this_h = self.this_stack.last().copied().flatten().unwrap_or(0);
                        let r = if this_h != 0 {
                            self.exec_static_method_via_object(&ctx, name, &[], this_h)
                        } else {
                            self.exec_static_method(&ctx, name, &[])
                        };
                        if let Some(v) = r {
                            self.return_flag = false;
                            return v;
                        }
                    }
                } else if hier.path.len() > 1 {
                    // LRM §25.8: `<obj>.<vif>` external read — if `<obj>`
                    // is a class handle whose class declares `<vif>` as a
                    // virtual interface, return non-zero iff a binding
                    // exists. Drives the `if (d.vif == null)` idiom from
                    // outside the class.
                    if hier.path.len() == 2 {
                        let obj = &hier.path[0].name.name;
                        let prop = &hier.path[1].name.name;
                        let obj_handle = self
                            .local_stack
                            .last()
                            .and_then(|locals| locals.get(obj).cloned())
                            .or_else(|| self.get_signal_value_by_name(obj));
                        if let Some(v) = obj_handle {
                            let handle = v.to_u64().unwrap_or(0) as usize;
                            if handle != 0 && handle < self.heap.len() {
                                // Own or inherited (§8.13), instance or static.
                                let slot = self
                                    .heap
                                    .get(handle)
                                    .and_then(|o| o.as_ref())
                                    .and_then(|i| self.vif_slot(&i.class_name, handle, prop));
                                if let Some((slot, _)) = slot {
                                    return if self.virtual_iface_bindings.contains_key(&slot) {
                                        Value::from_u64(1, 32)
                                    } else {
                                        Value::zero(32)
                                    };
                                }
                            }
                        }
                    }
                    // `ClassName::static_prop` — explicit static property read.
                    // §9.7: the built-in `process` class's state enum
                    // (`process::RUNNING` …). Never user-declared, so the
                    // class lookup below finds nothing and the reference
                    // silently read 0 — `p.status() == process::WAITING`
                    // compared 2 == 0 and was ALWAYS false, even with the
                    // status itself correct.
                    let proc_state_name = if hier.path.len() == 2
                        && hier.path[0].name.name == "process"
                    {
                        Some(hier.path[1].name.name.as_str())
                    } else if hier.path.len() == 3
                        && hier.path[0].name.name == "std"
                        && hier.path[1].name.name == "process"
                    {
                        Some(hier.path[2].name.name.as_str())
                    } else {
                        None
                    };
                    if let Some(state_name) = proc_state_name {
                        if let Some(v) = match state_name {
                            "FINISHED" => Some(0u64),
                            "RUNNING" => Some(1),
                            "WAITING" => Some(2),
                            "SUSPENDED" => Some(3),
                            "KILLED" => Some(4),
                            _ => None,
                        } {
                            return Value::from_u64(v, 32);
                        }
                    }
                    // §8.23: a constant of a NESTED class (`outer_c::inner_c::I`):
                    // the class is registered under its scoped name.
                    if hier.path.len() >= 3
                        && hier.path.iter().all(|s| s.selects.is_empty())
                        && self.module.classes.contains_key(&hier.path[0].name.name)
                    {
                        let n = hier.path.len();
                        let cls = hier.path[..n - 1]
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("::");
                        if self.module.classes.contains_key(&cls)
                            && let Some(v) =
                                self.class_scoped_const(&cls, &hier.path[n - 1].name.name)
                        {
                            return v;
                        }
                    }
                    // §8.25 / §10.9: a member of a struct-typed class VALUE
                    // PARAMETER or class `localparam` that the elaborator
                    // flattened into a single Ident — `LpClass::LP.Member`,
                    // `alias1_t::Cfg.Member`, `Derived::Cfg.Member`,
                    // `pkgF::LpCls::LP.Member`, `OuterLp::InnerLp::LP.Member`.
                    // The whole-value read of the same shape (`LpClass::LP`)
                    // already works; without this the projection falls through
                    // to the object-handle fallback and reads 0 or x.
                    if hier.path.len() >= 3
                        && !self.module.classes.is_empty()
                        && hier.path.iter().all(|s| s.selects.is_empty())
                    {
                        let n = hier.path.len();
                        let mut h2 = hier.clone();
                        h2.path.truncate(n - 1);
                        h2.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                        h2.cached_resolved_name = crate::ast::cache::NameCache::new();
                        let base = Expression::new(ExprKind::Ident(Box::new(*h2)), hier.span);
                        if let Some(v) =
                            self.class_param_struct_member(&base, &hier.path[n - 1].name)
                        {
                            return v;
                        }
                    }
                    if hier.path.len() == 2 {
                        let prop = &hier.path[1].name.name;
                        if !hier.path[1].scoped && hier.path[0].selects.is_empty()
                            && !self.module.classes.is_empty()
                            && let Some(class) = self.class_of_var(&hier.path[0].name.name)
                            && let Some(value) = self.class_enum_member(&class, prop)
                        {
                            return value;
                        }
                        // §8.25: the leading segment may be a class TYPE
                        // PARAMETER (e.g. `T::m_type_name` inside a
                        // parameterized-class method). Resolve it
                        // to the concrete bound class via the active
                        // specialization / `this` instance before the
                        // class/typedef lookups below. Without this, `T::prop`
                        // silently read as zero/empty because `T` is not in
                        // `module.classes`.
                        let eff_cls: String = self
                            .resolve_type_param_binding(&hier.path[0].name.name)
                            .unwrap_or_else(|| hier.path[0].name.name.clone());
                        let cls = &eff_cls;
                        // §8.25.1: typedef alias to a parameterized-class
                        // specialization (e.g. `typedef Reg#("foo") FooReg;`)
                        // — resolve the specialization and key the static
                        // cell per-spec. The same holds for a type
                        // parameter bound to a specialization. §13.5.1: a
                        // no-argument static FUNCTION named without parens
                        // is a call, so it runs under that specialization
                        // too.
                        if !self.module.classes.contains_key(cls)
                            && self
                                .class_member_names()
                                .scope_prefixes
                                .contains(&hier.path[0].name.name)
                            && let Some(v) =
                                self.class_scope_member_value(&hier.path[0].name.name, prop)
                        {
                            return v;
                        }
                        if hier.path[0].selects.is_empty()
                            && hier.path[1].selects.is_empty()
                            && self.module.classes.contains_key(cls)
                            && (hier.path[1].scoped
                                || (!self
                                    .signal_name_to_id
                                    .contains_key(&format!("{}.{}", cls, prop))
                                    && !self.signal_name_to_id.contains_key(cls)))
                            && let Some(v) = self.class_scoped_enum_literal(cls, prop)
                        {
                            return v;
                        }
                        if self.module.classes.contains_key(cls)
                            && (hier.path[1].scoped
                                || !self
                                    .signal_name_to_id
                                    .contains_key(self.resolve_hier_name(hier).as_ref()))
                        {
                            // `Class::method` with NO parens invokes a
                            // parameterless STATIC function (LRM §13.4.1: a
                            // no-arg function may be called by name alone).
                            // e.g. UVM's `TYPE::type_name` in `uvm_misc`
                            // where `type_name` is `static function string
                            // type_name();`. Previously the flat 2-segment
                            // ident fell through `class_static_get` (which
                            // only reads static PROPERTIES), so the call
                            // returned garbage instead of invoking
                            // `comp_b::type_name()`. If it's a parameterless
                            // static function, invoke it and return its result.
                            if self.is_static_method(cls, prop)
                                && self.class_parameterless_function(cls, prop)
                            {
                                if let Some(v) = self.exec_static_method(cls, prop, &[]) {
                                    return v;
                                }
                            }
                            if let Some(v) = self.active_spec_param_value(cls, prop) {
                                return v;
                            }
                            if let Some(v) = self.class_qualified_instance_value(cls, prop) {
                                return v;
                            }
                            if let Some(v) = self.class_static_get(cls, prop) {
                                return v;
                            }
                            // §8.26.5: a class-scoped constant inherited from an
                            // interface class's extra `extends` base (or a directly
                            // implemented interface) lives only on that interface
                            // class in the static table — fall back to the full
                            // inheritance-chain lookup, which walks `implements`
                            // for interface classes.
                            if let Some(v) = self.class_scoped_const(cls, prop) {
                                return v;
                            }
                            if let Some(Some(this_h)) = self.this_stack.last().copied()
                                && this_h != 0
                                && let Some(inst) = self.heap.get(this_h).and_then(|o| o.as_ref())
                                && (inst.class_name.as_str() == cls.as_str()
                                    || self.class_is_a(inst.class_name.as_str(), cls))
                                && !self.member_is_static_prop(cls, prop)
                            {
                                let key = self
                                    .shadowed_prop_key_in(cls, this_h, prop)
                                    .unwrap_or_else(|| prop.clone());
                                if let Some(v) = inst.read_prop(&key) {
                                    return v.clone();
                                }
                            }
                        }
                    }
                    // Check local stack for dotted names like "item.index"
                    if let Some(locals) = self.local_stack.last() {
                        let dotted = hier
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        if let Some(val) = locals.get(&dotted) {
                            return val.clone();
                        }
                    }
                    // §8.4: the object's own storage wins over the signal table.
                    // `tb.u_leaf.obj.field` used to be looked up as the flat name
                    // "tb.u_leaf.obj.field", which fell through to the leaf and
                    // returned tb's own `field` signal — the object was never
                    // consulted.  Only taken when the parent really is a live
                    // object AND declares the member, so struct/net paths are
                    // untouched.
                    if let Some(h) = self.hier_parent_handle(hier) {
                        let member_name = hier.path[hier.path.len() - 1].name.name.as_str();
                        let via = hier.path[hier.path.len() - 2].name.name.as_str();
                        let mut mval = self.static_read_via_handle(h, Some(via), None, member_name);
                        if mval.is_none() {
                            mval = self.read_member_value(h, member_name);
                        }
                        if let Some(mval) = mval {
                            return mval;
                        }
                    }
                    // SV-2023: class-handle dereference. If a leading dotted
                    // prefix names a signal storing a class handle (e.g. a
                    // parameterized static like `registry#(byte)::singleton`),
                    // walk into heap[handle].properties for the suffix.
                    {
                        let segs: Vec<&str> =
                            hier.path.iter().map(|s| s.name.name.as_str()).collect();
                        for split in (1..segs.len()).rev() {
                            let dotted = segs[..split].join(".");
                            let bare = segs[split - 1].to_string();
                            let mut candidates: Vec<String> = Vec::new();
                            candidates.push(dotted);
                            if !candidates.contains(&bare) {
                                candidates.push(bare);
                            }
                            let mut handle_value: Option<Value> = None;
                            // id-collision-in-heap: a leading dotted prefix may
                            // steer the read into the heap only when it
                            // statically names a class object (class-typed
                            // root, frame-dotted handle member, class-typed
                            // composed signal, or handle-collection element).
                            // A struct/hierarchical prefix (`ov_r.inner`,
                            // `u2.sv_sub`, `q[0]`) holds integral data, not a
                            // handle — its value must not be read back as one.
                            if self.dotted_prefix_is_class_channel(&segs[..split]) {
                                for c in &candidates {
                                    if let Some(v) = self.get_signal_value_by_name(c) {
                                        handle_value = Some(v);
                                        break;
                                    }
                                }
                            }
                            // `Class::static_prop` prefix — the leading
                            // segment names a class and the prefix's last
                            // segment is one of its static properties.
                            if handle_value.is_none() && self.module.classes.contains_key(segs[0]) {
                                if let Some(v) = self.class_static_get(segs[0], segs[split - 1]) {
                                    handle_value = Some(v);
                                }
                            }
                            if let Some(v) = handle_value {
                                let h = v.to_u64().unwrap_or(0) as usize;
                                // §8.4: reading an instance property through a
                                // NULL declared class handle is a runtime
                                // fatal, not a silent x.
                                if h == 0 && split == segs.len() - 1 {
                                    let prefix = segs[..split].join(".");
                                    if self.null_deref_fatal(&prefix, segs[split]) {
                                        return Value::new(32);
                                    }
                                }
                                if h != 0 && h < self.heap.len() {
                                    if self.heap.get(h).is_some_and(|x| x.is_some()) {
                                        let mut cur_handle = h;
                                        let mut found: Option<Value> = None;
                                        let mut sub_handle: Option<usize> = None;
                                        let tail = &segs[split..];
                                        for (i, seg) in tail.iter().enumerate() {
                                            let val = self
                                                .heap
                                                .get(cur_handle)
                                                .and_then(|x| x.as_ref())
                                                .and_then(|inst| inst.read_prop(*seg));
                                            if let Some(val) = val {
                                                if i + 1 == tail.len() {
                                                    // The leaf may be a whole
                                                    // unpacked-struct property
                                                    // stored member-wise: any
                                                    // container cell is stale,
                                                    // so assemble the member
                                                    // cells from the CURRENT
                                                    // object handle (§10.6/§18.4).
                                                    if let Some(v) = self
                                                        .read_whole_struct_class_prop(
                                                            cur_handle, seg,
                                                        )
                                                    {
                                                        found = Some(v);
                                                    } else {
                                                        found = Some(val.clone());
                                                    }
                                                } else {
                                                    sub_handle =
                                                        Some(val.to_u64().unwrap_or(0) as usize);
                                                }
                                            } else {
                                                break;
                                            }
                                            if let Some(sh) = sub_handle.take() {
                                                if sh == 0 || sh >= self.heap.len() {
                                                    break;
                                                }
                                                if self.heap.get(sh).is_some_and(|x| x.is_some()) {
                                                    // Hop to the sub-object for the next
                                                    // segment; `cur_handle` is re-read via
                                                    // `read_prop` at the top of the loop.
                                                    cur_handle = sh;
                                                } else {
                                                    break;
                                                }
                                            }
                                        }
                                        if let Some(v) = found {
                                            return v;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let obj_name = &hier.path[0].name.name;
                    {
                        let sub = hier.path[1..]
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        if let Some((off, w)) =
                            self.module.packed_struct_fields.get(obj_name).and_then(|fs| {
                                fs.iter()
                                    .find(|(m, _, _)| m == &sub)
                                    .map(|&(_, o, w)| (o, w))
                            })
                        {
                            if let Some(sig) = self.get_local_or_signal(obj_name) {
                                let mut v =
                                    sig.range_select((off + w - 1) as usize, off as usize);
                                // §7.2.1: the member's DECLARED signedness
                                // (the slice itself is an unsigned bit
                                // pattern; `int s` printed as unsigned).
                                if self.struct_member_signed(obj_name, &sub) {
                                    v.is_signed = true;
                                }
                                if v.has_xz() && self.packed_member_two_state(obj_name, &sub) {
                                    let signed = v.is_signed;
                                    v = v.to_two_state();
                                    v.is_signed = signed;
                                }
                                return v;
                            }
                        }
                    }
                    if hier.path.len() == 2 {
                        let mname = hier.path[1].name.name.as_str();
                        if self.is_associative_array(obj_name) {
                            if mname == "size" || mname == "num" {
                                let count = self.assoc_top_level_keys(obj_name).len();
                                return Self::int_count(count as u64);
                            }
                            if mname == "delete" {
                                self.assoc_clear(obj_name, false);
                                return Value::zero(32);
                            }
                        }
                        if mname == "delete" && self.has_array_entry(obj_name) {
                            self.set_queue_size(obj_name, 0);
                            return Value::zero(32);
                        }
                        // §15.4.2: `mb[i].num()` on an ARRAY OF MAILBOXES. The
                        // ELEMENT holds the handle and the messages live in
                        // `self.mailboxes` keyed by it, but `obj_name` above is
                        // the BARE first segment — the index is dropped — so
                        // the array branch below matched the enclosing array
                        // and reported ITS element count instead of the
                        // mailbox's depth. `num()` then read 0 however many
                        // times a producer had put, making every put look like
                        // it vanished; a scalar mailbox in the same scope was
                        // fine, which is what made this look like a
                        // mailbox-in-instance bug rather than an indexing one.
                        // Resolve the element's own handle first and fall
                        // through only when it is not a mailbox.
                        if mname == "num"
                            && hier.path[0].selects.len() == 1
                            && let Some(idx) = self.eval_scalar_self(&hier.path[0].selects[0])
                            && let Some(hv) =
                                self.get_signal_value_by_name(&format!("{}[{}]", obj_name, idx))
                            && let Some(q) =
                                self.mailboxes.get(&(hv.to_u64().unwrap_or(0) as usize))
                        {
                            return Self::int_count(q.len() as u64);
                        }
                        if (mname == "size" || mname == "num")
                            && self.has_array_entry(obj_name)
                        {
                            return Self::int_count(self.get_queue_size(obj_name));
                        }
                        if mname == "pop_front" && self.has_array_entry(obj_name) {
                            return self
                                .eval_builtin_method(obj_name, "pop_front", &[])
                                .unwrap_or(Value::zero(32));
                        }
                        if mname == "pop_back" && self.has_array_entry(obj_name) {
                            return self
                                .eval_builtin_method(obj_name, "pop_back", &[])
                                .unwrap_or(Value::zero(32));
                        }
                        if matches!(
                            mname,
                            "sort"
                                | "rsort"
                                | "reverse"
                                | "sum"
                                | "product"
                                | "min"
                                | "max"
                                | "unique"
                                | "unique_index"
                                | "find"
                                | "find_first"
                                | "find_last"
                                | "find_index"
                                | "find_first_index"
                                | "find_last_index"
                                | "and"
                                | "or"
                                | "xor"
                        ) && self.has_array_entry(obj_name)
                        {
                            return self
                                .eval_builtin_method(obj_name, mname, &[])
                                .unwrap_or(Value::zero(32));
                        }
                    }
                    // Local struct variable field read: `t.field1` where `t` is a
                    // local var of unpacked-struct typedef type. Extract the field
                    // from the local's whole Value via the struct layout.
                    // Also handles signal-stored whole-value structs (initial-block
                    // locals and module signals without per-field member signals).
                    if hier.path.len() == 2 {
                        let member_name = hier.path[1].name.name.as_str();
                        let tn = self.var_typedef_types.get(obj_name).cloned();
                        let layout = tn
                            .as_ref()
                            .and_then(|t| self.module.typedef_types.get(t.as_str()))
                            .and_then(|dt| {
                                let resolved =
                                    Self::resolve_type_ref(dt, &self.module.typedef_types);
                                self.struct_field_layout(&resolved)
                            })
                            .or_else(|| {
                                // Signal-stored struct: resolve type via
                                // signal_name_to_id → signal_type_names.
                                let sig_tn = self
                                    .signal_name_to_id
                                    .get(obj_name.as_str())
                                    .and_then(|id| self.signal_type_names.get(id).cloned());
                                sig_tn
                                    .as_ref()
                                    .and_then(|t| self.module.typedef_types.get(t.as_str()))
                                    .and_then(|dt| {
                                        let resolved =
                                            Self::resolve_type_ref(dt, &self.module.typedef_types);
                                        self.struct_field_layout(&resolved)
                                    })
                            });
                        if let Some(fields) = layout {
                            // Only take this path if there is NO separate
                            // `<obj>.<member>` signal (the per-field scheme has
                            // its own signal and should be preferred).
                            let dotted = format!("{}.{}", obj_name, member_name);
                            let has_sep_sig = self.signal_name_to_id.contains_key(dotted.as_str())
                                || self.sig_contains_key(&dotted);
                            if !has_sep_sig {
                                let base_val = self
                                    .local_stack
                                    .last()
                                    .and_then(|f| f.get(obj_name).cloned())
                                    .or_else(|| self.get_signal_value_by_name(obj_name));
                                if let Some(base_val) = base_val {
                                    if let Some((_, off, w, fr)) =
                                        fields.iter().find(|(m, _, _, _)| m == member_name).cloned()
                                    {
                                        let mut v = base_val
                                            .range_select((off + w - 1) as usize, off as usize);
                                        if fr {
                                            v.is_real = true;
                                        }
                                        return v;
                                    }
                                }
                            }
                        }
                    }
                    // Handle hierarchical ident that might be class member access: obj.prop
                    // Unpacked-struct member paths (e.g. `t_unpacked_struct.val_r`)
                    // are pre-registered as separate signals by elaboration.
                    // Prefer the separate-signal read so VPI-forced values stay
                    // in sync with the SV-visible value.
                    {
                        let full_path = hier
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        if let Some(v) = self.get_signal_value_by_name(&full_path) {
                            return v;
                        }
                    }
                    // Resolve the head to a handle from any storage: a
                    // static class property (e.g. `the_mid` inside a static
                    // method), a local, a `this` property, or a signal.
                    // `eval_ident_handle` covers local/this/static; signals
                    // need an explicit fallback.
                    let cur_handle = self
                        .eval_ident_handle(obj_name)
                        .filter(|&h| h != 0 && h < self.heap.len())
                        .or_else(|| {
                            self.local_stack
                                .last()
                                .and_then(|m| m.get(obj_name))
                                .and_then(|v| v.to_u64())
                                .map(|h| h as usize)
                                .filter(|&h| h != 0 && h < self.heap.len())
                        })
                        .or_else(|| {
                            self.get_signal_value_by_name(obj_name)
                                .and_then(|v| v.to_u64())
                                .map(|h| h as usize)
                                .filter(|&h| h != 0 && h < self.heap.len())
                        });
                    if let Some(h) = cur_handle {
                        for i in 1..hier.path.len() {
                            if h == 0 || h >= self.heap.len() {
                                break;
                            }
                            let member_name = &hier.path[i].name.name;
                            // §8.9: a static property is the class's shared
                            // cell, never the object's own storage.
                            let via = (i == 1).then_some(obj_name.as_str());
                            let mval = match self.static_read_via_handle(h, via, None, member_name)
                            {
                                Some(v) => Some(v),
                                None => self.read_member_value(h, member_name),
                            };
                            if let Some(mval) = mval {
                                if i == hier.path.len() - 1 {
                                    return mval;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                }
                // §26.3: `pkg::MEMBER` reaching here is an enum member of a
                // package. `fast_signal_read` would discard the package scope
                // and look the leaf up flat, which silently reads a local
                // declaration that shadows the member. Checked last so any
                // genuinely hierarchical `pkg.member` signal still wins.
                if hier.path.len() == 2 && hier.path.iter().all(|s| s.selects.is_empty()) {
                    if let Some(v) =
                        self.package_enum_member(&hier.path[0].name.name, &hier.path[1].name.name)
                    {
                        return v;
                    }
                }
                // §7.2: a bare UNPACKED-struct name evaluated as a VALUE — the
                // struct has no container signal, only member leaves, so every
                // lookup above misses and the read came back x. That is what
                // `return s;` from a struct-returning function produced. Last
                // resort, so a real signal always wins.
                if hier.path.len() == 1
                    && hier.path[0].selects.is_empty()
                    && !self
                        .signal_name_to_id
                        .contains_key(hier.path[0].name.name.as_str())
                    && !self.sig_contains_key(&hier.path[0].name.name)
                    && self
                        .local_stack
                        .last()
                        .is_none_or(|l| !l.contains_key(&hier.path[0].name.name))
                {
                    let base = &hier.path[0].name.name;
                    if let Some(dt) = self.p_elem_type(base) {
                        if let Some(su) = self.unpacked_struct_of(&dt) {
                            if let Some(v) = self.pack_unpacked_struct(base, &su) {
                                return v;
                            }
                        }
                    }
                }
                if hier.path.iter().all(|seg| seg.selects.is_empty()) {
                    if hier.path.len() == 1 {
                        let name = hier.path[0].name.name.as_str();
                        if (self.module.functions.contains_key(name)
                            || self.module.lets.contains_key(name))
                            && self.get_signal_value_by_name(name).is_none()
                        {
                            return self.eval_call(expr, &[]);
                        }
                    } else {
                        let leaf = hier.path.last().unwrap().name.name.as_str();
                        let joined = hier
                            .path
                            .iter()
                            .map(|seg| seg.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join(".");
                        let scoped = hier
                            .path
                            .iter()
                            .map(|seg| seg.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("::");
                        let package_head = self.module.packages.contains(&hier.path[0].name.name);
                        let package_fn = package_head
                            && self.get_signal_value_by_name(leaf).is_none()
                            && self.module.functions.contains_key(&scoped)
                            && self
                                .module
                                .pkg_subr_owner
                                .get(leaf)
                                .is_some_and(|owner| owner == &hier.path[0].name.name);
                        let instance_fn =
                            !package_head && self.module.functions.contains_key(&joined);
                        let package_let = package_head
                            && self.get_signal_value_by_name(leaf).is_none()
                            && (self.module.lets.contains_key(&scoped)
                                || self.module.lets.contains_key(leaf));
                        let instance_let = !package_head && self.module.lets.contains_key(&joined);
                        if package_fn || package_let || instance_fn || instance_let {
                            return self.eval_call(expr, &[]);
                        }

                        if Self::is_parenless_zero_arg_builtin(leaf) {
                            let head = hier_prefix(hier);
                            let recv = Expression::new(ExprKind::Ident(Box::new(head)), expr.span);
                            let recv_name = self.expr_assoc_name(&recv).or_else(|| {
                                Self::plain_ident_name(&recv).filter(|name| {
                                    self.has_dynamic_array(name)
                                        || self.has_assoc_entry(name)
                                        || self.has_array_entry(name)
                                })
                            });
                            if self.expr_is_string_valued(&recv) || recv_name.is_some() {
                                return self.eval_call(expr, &[]);
                            }
                        }
                    }
                }
                self.fast_signal_read(hier)
            }
            ExprKind::Unary { op, operand } => {
                // §11.6.1: `~` and unary `-` are CONTEXT-determined — the
                // operand extends to the surrounding width BEFORE the
                // operation. The VM path got this fix earlier; this arm
                // evaluated at the operand's own width and zero-extended
                // after, so `~a + 32'd0` printed 0000005c for ffffff5c while
                // the identical assign was right. Reductions/! stay
                // self-determined.
                // §11.4.2: freeze side-effecting indices before the read
                // so the increment reads and writes the same element.
                let own_operand;
                let write_operand: &Expression = if matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr
                ) {
                    match Self::lvalue_has_incdec_index(operand)
                        .then(|| self.rewrite_lvalue_index_side_effects(operand))
                        .flatten()
                    {
                        Some(f) => {
                            own_operand = f;
                            &own_operand
                        }
                        None => operand,
                    }
                } else {
                    operand
                };
                let v = if ctx_width > 0
                    && matches!(op, UnaryOp::Minus | UnaryOp::BitNot | UnaryOp::Plus)
                {
                    let v0 = self.eval_expr_typed(operand, ctx_width, unsigned_context);
                    if ctx_width > v0.width {
                        v0.resize(ctx_width)
                    } else {
                        v0
                    }
                } else {
                    self.eval_expr(write_operand)
                };
                match op {
                    UnaryOp::Plus => v,
                    UnaryOp::Minus => Self::negate_value(&v),
                    UnaryOp::LogNot => v.logic_not(),
                    UnaryOp::BitNot => v.bitwise_not(),
                    UnaryOp::BitAnd => v.reduce_and(),
                    UnaryOp::BitOr => v.reduce_or(),
                    UnaryOp::BitXor => v.reduce_xor(),
                    UnaryOp::BitNand => v.reduce_and().logic_not(),
                    UnaryOp::BitNor => v.reduce_or().logic_not(),
                    UnaryOp::BitXnor => v.reduce_xor().logic_not(),
                    UnaryOp::PreIncr => {
                        let nv = v.add(&Self::inc_dec_step(&v));
                        self.assign_value(write_operand, &nv);
                        nv
                    }
                    UnaryOp::PostIncr => {
                        let nv = v.add(&Self::inc_dec_step(&v));
                        self.assign_value(write_operand, &nv);
                        v
                    }
                    UnaryOp::PreDecr => {
                        let nv = v.sub(&Self::inc_dec_step(&v));
                        self.assign_value(write_operand, &nv);
                        nv
                    }
                    UnaryOp::PostDecr => {
                        let nv = v.sub(&Self::inc_dec_step(&v));
                        self.assign_value(write_operand, &nv);
                        v
                    }
                    UnaryOp::HashHash => Value::zero(1),
                    // LRM §16.12.6 temporal operators outside their
                    // SVA context — evaluate operand as a boolean (the
                    // SVA executor handles the temporal semantics
                    // separately when these appear inside a property
                    // body).
                    UnaryOp::SEventually | UnaryOp::SAlways => v,
                }
            }
            ExprKind::Binary { op, left, right } => {
                // §6.23 Type operator comparisons use matching types.
                if matches!(op, BinaryOp::Eq | BinaryOp::Neq | BinaryOp::CaseEq | BinaryOp::CaseNeq)
                    && let Some(lhs) = self.type_operator_operand(left)
                    && let Some(rhs) = self.type_operator_operand(right)
                {
                    let negated = matches!(op, BinaryOp::Neq | BinaryOp::CaseNeq);
                    let matched = crate::compiler::packed_assignment_pattern_plan::types_match_with_unpacked(
                        &lhs.0, &lhs.1, &rhs.0, &rhs.1, self,
                    );
                    return Value::from_u64((matched ^ negated) as u64, 1);
                }
                if matches!(op, BinaryOp::Add | BinaryOp::Sub)
                    && let Some(value) =
                        self.plain_literal_add_sub(*op, left, right, ctx_width, unsigned_context)
                {
                    return value;
                }
                // Short-circuit evaluation for logical operators (IEEE §11.3.5,
                // §11.4.7). §11.6.1 Table 11-21: the operands of `&&`, `||`,
                // `->` and `<->` are self-determined, so the surrounding width
                // does not reach them: `(a << 1) || 1'b0` for `logic [7:0] a =
                // 8'h80` shifts at 8 bits and is 0 in a 32-bit context too.
                //
                // The truth probe is `is_nonzero()` over the WHOLE value, not
                // `to_u64()`: a `>64`-bit operand whose low words are zero
                // (e.g. `128'd1 << 64`) must still be treated as truthy
                // (issue #2026 #3).
                // §12.6.2 / §12.6.3: `&&&`-chained `cond_predicate` evaluated
                // standalone as a boolean expression (bindings are scoped to
                // the chain and popped before returning).
                if matches!(op, BinaryOp::CondAnd) {
                    let (v, frames) = self.eval_cond_predicate(expr);
                    self.pop_pattern_binding_frames(frames);
                    return v;
                }
                if matches!(
                    op,
                    BinaryOp::LogAnd | BinaryOp::LogOr | BinaryOp::LogImplies
                ) {
                    let l = self.eval_expr(left);
                    // Some(false)=logical 0, Some(true)=nonzero, None=X/Z.
                    let l_truth = l.is_nonzero();
                    match (op, l_truth) {
                        // `&&` short-circuits to 0 when the left is a KNOWN
                        // logic 0. An X/Z left is ambiguous — the right (with
                        // its side effects) must still be evaluated, because
                        // `x && 1` is x, not 0.
                        (BinaryOp::LogAnd, Some(false)) => return Value::from_u64(0, 1),
                        // `||` short-circuits to 1 when the left is nonzero.
                        (BinaryOp::LogOr, Some(true)) => return Value::from_u64(1, 1),
                        // `a -> b` is `!a || b`: a KNOWN false left makes `!a`
                        // true, so the right never needs to run.
                        (BinaryOp::LogImplies, Some(false)) => return Value::from_u64(1, 1),
                        _ => {}
                    }
                    let r = self.eval_expr(right);
                    return match op {
                        BinaryOp::LogAnd => l.logic_and(&r),
                        BinaryOp::LogOr => l.logic_or(&r),
                        BinaryOp::LogImplies => l.logic_impl(&r),
                        _ => unreachable!(),
                    };
                }
                if let Some(frozen) = self.freeze_binary_effect_selects(expr, *op, left, right) {
                    return self.eval_expr_ctx_inner(&frozen, ctx_width, unsigned_context);
                }
                if let Some(v) = self.plain_compare(*op, left, right, ctx_width) {
                    return v;
                }
                // §25.9: equality where a side is a VIRTUAL-INTERFACE
                // VARIABLE compares BINDINGS, not (x) values — `val == t` in
                // uvm_resource::write with t bound and val unbound must be
                // FALSE, or the guarded store never runs (issue #113). The
                // classifier is deliberately narrow (declared vif vars only,
                // never `iface.signal` selects) so ordinary comparisons keep
                // their value semantics.
                if matches!(op, BinaryOp::Eq | BinaryOp::Neq) {
                    let l_null = matches!(&left.kind, ExprKind::Null);
                    let r_null = matches!(&right.kind, ExprKind::Null);
                    if l_null ^ r_null {
                        let other = if r_null { left } else { right };
                        if let Some(is_bound) = self.vif_operand_is_bound(other) {
                            let eq = !is_bound;
                            let bit = if matches!(op, BinaryOp::Eq) { eq } else { !eq };
                            return Value::from_u64(bit as u64, 1);
                        }
                    } else if !l_null {
                        let lv = self.vif_operand_eval(left);
                        let rv = self.vif_operand_eval(right);
                        let engaged = lv.is_some() || rv.is_some();
                        if engaged {
                            // A bare `null` on the other side of a vif operand is
                            // the unbound value.
                            let l =
                                lv.or_else(|| matches!(&left.kind, ExprKind::Null).then_some(None));
                            let r = rv
                                .or_else(|| matches!(&right.kind, ExprKind::Null).then_some(None));
                            match (l, r) {
                                (Some(l), Some(r)) => {
                                    let eq = l == r;
                                    let bit = if matches!(op, BinaryOp::Eq) { eq } else { !eq };
                                    return Value::from_u64(bit as u64, 1);
                                }
                                // A BOUND vif never equals an operand that is not
                                // itself vif-classifiable (its untracked storage
                                // reads x/0 — `val == t` in uvm_resource::write).
                                (Some(Some(_)), None) | (None, Some(Some(_))) => {
                                    let bit = if matches!(op, BinaryOp::Eq) { 0 } else { 1 };
                                    return Value::from_u64(bit, 1);
                                }
                                // Unbound vs unclassifiable: keep value semantics.
                                _ => {}
                            }
                        }
                    }
                }
                // #1311, §25.9, §11.4.5: an unpacked variable of an interface
                // reached through a virtual interface (`vif.arr == w`) is
                // compared as the bound instance's variable is. A literal on
                // the other side leaves a scalar comparison.
                if PatternCmpMode::of(*op).is_some() {
                    let chain = |e: &Expression| match &e.kind {
                        ExprKind::MemberAccess(_bx_member_access3) => { true },
                        ExprKind::Ident(h) => h.path.len() >= 2,
                        _ => false,
                    };
                    let (pl, pr) = (Self::peel_parens(left), Self::peel_parens(right));
                    if (chain(pl) && !Self::cmp_literal_like(pr))
                        || (chain(pr) && !Self::cmp_literal_like(pl))
                    {
                        let cl = chain(pl).then(|| self.vif_aggregate_canon(pl)).flatten();
                        let cr = chain(pr).then(|| self.vif_aggregate_canon(pr)).flatten();
                        if cl.is_some() || cr.is_some() {
                            let rebased = Expression::new(
                                ExprKind::Binary {
                                    op: *op,
                                    left: Box::new(cl.unwrap_or_else(|| (**left).clone())),
                                    right: Box::new(cr.unwrap_or_else(|| (**right).clone())),
                                },
                                expr.span,
                            );
                            return self.eval_expr_ctx(&rebased, ctx_width);
                        }
                    }
                }
                // §11.4.5 / §10.9: equality against an ASSIGNMENT PATTERN
                // (`a == '{9, 5, 5, 5}`) compares element- / member-wise. A
                // typed pattern of an unpacked type compares the same way;
                // against another pattern it is a value of its type.
                if matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::CaseEq
                        | BinaryOp::CaseNeq
                        | BinaryOp::WildcardEq
                        | BinaryOp::WildcardNeq
                ) {
                    let (lt, rt) = (
                        self.unpacked_typed_pattern(left),
                        self.unpacked_typed_pattern(right),
                    );
                    // `(a) == ('{...})`: parentheses do not change the
                    // pattern's context, as in an assignment (§10.8).
                    let (l, r) = (
                        lt.unwrap_or(Self::peel_parens(left)),
                        rt.unwrap_or(Self::peel_parens(right)),
                    );
                    let pat = |e: &Expression| matches!(e.kind, ExprKind::AssignmentPattern(_));
                    let v = if pat(l) && pat(r) {
                        // Two patterns: a typed one is the value of its type.
                        if lt.is_some() {
                            self.with_typed_pattern_storage(left, |sim, held| {
                                sim.compare_with_pattern(*op, held, r)
                            })
                            .flatten()
                        } else if rt.is_some() {
                            self.with_typed_pattern_storage(right, |sim, held| {
                                sim.compare_with_pattern(*op, l, held)
                            })
                            .flatten()
                        } else {
                            None
                        }
                    } else if pat(l) || pat(r) {
                        self.compare_with_pattern(*op, l, r)
                    } else {
                        None
                    };
                    if let Some(v) = v {
                        return v;
                    }
                }
                // §11.4.5, §11.4.6: equality on unpacked structs is member-wise,
                // on unpacked arrays element-wise (below). Both operands must
                // be aggregates: a literal or a plain scalar name on either
                // side skips the probes. §11.3.2: parentheses do not change
                // an operand's value, so the probes look through them (UVM's
                // comparer writes `(LVALUE) !== (RVALUE)`).
                let (agg_l, agg_r) = (Self::peel_parens(left), Self::peel_parens(right));
                let agg_cmp = PatternCmpMode::of(*op)
                    .filter(|_| self.may_be_aggregate(agg_l) && self.may_be_aggregate(agg_r));
                // §11.3.2: the struct and collection probes below resolve each
                // operand several times. Run a receiver call (`get().q`) once,
                // left operand first, and hold its value for the comparison.
                // A slice of a collection-returning call is the exception:
                // pinning runs both sides' calls into the one reserved
                // return store before the slice comparison can snapshot
                // the left slice, so the slices compared as one store.
                let slice_of_coll_call = |e: &Expression| {
                    matches!(&e.kind, ExprKind::RangeSelect(rs)
                        if matches!(&rs.expr.kind, ExprKind::Call(c)
                            if self.call_returns_collection(&c.func)))
                };
                if agg_cmp.is_some()
                    && !slice_of_coll_call(agg_l)
                    && !slice_of_coll_call(agg_r)
                    && let Some(base) = self.pin_stmt_recv_calls(&[agg_l, agg_r])
                {
                    let v = self.eval_expr_ctx_inner(expr, ctx_width, unsigned_context);
                    self.recv_call_memo.truncate(base);
                    return v;
                }
                if let Some((mode, want_eq)) = agg_cmp
                    && let Some(c) = self.compare_unpacked_structs(agg_l, agg_r, mode)
                {
                    return c.value(want_eq);
                }
                // Logical implication / equivalence (IEEE §11.4.7). The SVA
                // `iff` (§16.12.8), `property_expr1 iff property_expr2`, is
                // logical equivalence too: true iff both hold or both don't.
                if matches!(
                    op,
                    BinaryOp::LogImplies | BinaryOp::LogEquiv | BinaryOp::Iff
                ) {
                    let l = self.eval_expr(left);
                    let r = self.eval_expr(right);
                    return match op {
                        BinaryOp::LogImplies => l.logic_impl(&r),
                        BinaryOp::LogEquiv => l.logic_equiv(&r),
                        // §16.12.8: iff compares PROPERTY truth values. An
                        // unknown Boolean expression is a failed property.
                        BinaryOp::Iff => Value::from_u64(u64::from(l.is_true() == r.is_true()), 1),
                        _ => unreachable!(),
                    };
                }
                // LRM §16.12 — SVA implication operators `|->` (overlapping)
                // and `|=>` (non-overlapping). For our deferred-eval
                // observed-region framework (M9), evaluating both as plain
                // logical implication `!a || b` is the right minimum-viable
                // shape: the antecedent + consequent both already see the
                // post-NBA settled state. The temporal-cycle distinction
                // between `|->` and `|=>` would matter once we had a real
                // automaton (one cycle of delay for `|=>`) — that's L2 in
                // full and remains the larger follow-up.
                if matches!(op, BinaryOp::OrMinusArrow | BinaryOp::OrFatArrow) {
                    let l = self.eval_expr_ctx(left, ctx_width);
                    let r = self.eval_expr_ctx(right, ctx_width);
                    return l.logic_impl(&r);
                }
                // LRM §16.9 sequence operators — minimum-viable
                // single-cycle evaluation (the SVA executor handles
                // the temporal cases inside a property body; this is
                // the fallback for a bare overlap check):
                //   `a throughout b`  → a && b  (a must hold while b)
                //   `a within b`      → a && b  (a inside b)
                //   `a and b` (seq)   → a && b
                //   `a or b` (seq)    → a || b
                //   `a intersect b`   → a && b
                //   `a until b`       → a || b  (a holds until b)
                //   `a s_until b`     → a || b
                if matches!(
                    op,
                    BinaryOp::Throughout
                        | BinaryOp::Within
                        | BinaryOp::Intersect
                        | BinaryOp::SeqAnd
                ) {
                    let l = self.eval_expr_ctx(left, ctx_width);
                    let r = self.eval_expr_ctx(right, ctx_width);
                    return l.logic_and(&r);
                }
                if matches!(op, BinaryOp::SeqOr | BinaryOp::Until | BinaryOp::SUntil) {
                    let l = self.eval_expr_ctx(left, ctx_width);
                    let r = self.eval_expr_ctx(right, ctx_width);
                    return l.logic_or(&r);
                }
                // §7.4.3, §11.4.5: unpacked arrays — fixed, multi-dimensional,
                // dynamic, queue and associative — compare element by
                // element, not as the container's packed scalar. UVM's
                // `uvm_resource#(T)::do_write` guards on `val == t` for a
                // `T`-typed queue.
                if let Some((mode, want_eq)) = agg_cmp
                    && let Some(c) = self.compare_unpacked_arrays(agg_l, agg_r, mode)
                {
                    return c.value(want_eq);
                }
                let is_arith_or_bitwise = matches!(
                    op,
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::BitAnd
                        | BinaryOp::BitOr
                        | BinaryOp::BitXor
                        | BinaryOp::BitXnor
                );
                // IEEE §11.6.1: For context-determined operations, the width is
                // max(lhs_width, rhs_width, context_width), computed BEFORE evaluation
                // so that sub-expressions are widened to the full expression width.
                // §11.4.10 / §11.6.1: a shift's LEFT operand (and the operands
                // of / % **) is context-determined, but the context width is
                // the MAXIMUM of the surrounding context and the operand's own
                // width — never smaller. Propagating a narrow LHS width down
                // truncated the operand before the operation:
                // `logic [4:0] r; r <= (1 << s) >> 3;` evaluated `1 << 5` at
                // 5 bits (0) instead of 32 (32), so r read 0 instead of 4.
                // (+ - * & | ^ preserve the low bits either way, which is why
                // only this family showed it.) A shift's RIGHT operand stays
                // self-determined.
                let widens_left = matches!(
                    op,
                    BinaryOp::ShiftLeft
                        | BinaryOp::ShiftRight
                        | BinaryOp::ArithShiftLeft
                        | BinaryOp::ArithShiftRight
                        | BinaryOp::Div
                        | BinaryOp::Mod
                        | BinaryOp::Power
                );
                let is_comparison = matches!(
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
                );
                // Operands the width probe had to evaluate are kept and
                // reused below instead of being evaluated again.
                let shift_scanned = is_arith_or_bitwise
                    || is_comparison
                    || matches!(op, BinaryOp::Div | BinaryOp::Mod);
                // An operand whose parent found it shift-free is, and so are
                // its operands (see `shift_free_operand`).
                let shift_free = std::mem::take(&mut self.shift_free_operand)
                    == expr as *const Expression as usize;
                let has_shift = shift_scanned
                    && !shift_free
                    && (super::bytecode::has_context_shift(left)
                        || super::bytecode::has_context_shift(right));
                // The operand of a shift-free scan that the scan recursed
                // into, marked while it is evaluated.
                let shift_free_mark = |e: &Expression| -> usize {
                    match &e.kind {
                        ExprKind::Binary {
                            op:
                                BinaryOp::Add
                                | BinaryOp::Sub
                                | BinaryOp::Mul
                                | BinaryOp::Div
                                | BinaryOp::Mod
                                | BinaryOp::BitAnd
                                | BinaryOp::BitOr
                                | BinaryOp::BitXor
                                | BinaryOp::BitXnor,
                            ..
                        } if shift_scanned && !has_shift => e as *const Expression as usize,
                        _ => 0,
                    }
                };
                let mut pre_l: Option<Value> = None;
                let mut pre_r: Option<Value> = None;
                let self_det_w = if is_arith_or_bitwise {
                    // A shift's count and carry-aware width estimate do not
                    // size its parent expression (§11.6.1). Keep fallback
                    // values for operands whose declared width is unavailable.
                    let (lw, lv) = if has_shift {
                        self.lrm_self_width(left)
                            .map(|w| (w, None))
                            .unwrap_or_else(|| self.width_probe(left))
                    } else {
                        self.width_probe(left)
                    };
                    let (rw, rv) = if has_shift {
                        self.lrm_self_width(right)
                            .map(|w| (w, None))
                            .unwrap_or_else(|| self.width_probe(right))
                    } else {
                        self.width_probe(right)
                    };
                    // §11.8.2: a real operand is 64 bits wide, so only then
                    // can `+ - *` have a real operand; each integral operand
                    // is then converted from its self-determined value (the
                    // probes above already evaluated some operands that way).
                    let (mut lv, mut rv) = (lv, rv);
                    if (lw == 64 || rw == 64)
                        && matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
                        && let Some(v) = self.real_arith_probed(*op, left, right, &mut lv, &mut rv)
                    {
                        return v;
                    }
                    pre_l = lv;
                    pre_r = rv;
                    let w = lw.max(rw).max(ctx_width);
                    // A narrow x/z value (a missing associative key reads as
                    // x) fills the whole context when evaluated there; keep
                    // that by letting such an operand evaluate again. A fill
                    // literal replicates on resize and needs no re-run.
                    let keep = |v: &Option<Value>| {
                        !v.as_ref()
                            .is_some_and(|v| v.width < w && v.has_xz() && !v.is_fill)
                    };
                    if !keep(&pre_l) {
                        pre_l = None;
                    }
                    if !keep(&pre_r) {
                        pre_r = None;
                    }
                    w
                } else if widens_left {
                    // The LRM self width, NOT the carry-aware infer_width:
                    // `(a<<4)>>2` in an 8-bit context otherwise evaluates the
                    // inner shift at 12 bits and the dropped carry returns.
                    // (Unknown shapes keep the historical infer_width.)
                    let llw = self.lrm_self_width(left);
                    // §11.6.1: `/` and `%` size from BOTH operands (only a
                    // shift amount or an exponent is self-determined), so
                    // `(a + b) / 3` over 8-bit a, b divides at the literal's
                    // 32 bits, as the compiled path already does.
                    let rlw = if matches!(op, BinaryOp::Div | BinaryOp::Mod | BinaryOp::Power) {
                        self.lrm_self_width(right)
                    } else {
                        Some(0)
                    };
                    // §11.8.2: `/` and `**` with a REAL operand (64 bits, or a
                    // literal the LRM width cannot size).
                    if matches!(op, BinaryOp::Div | BinaryOp::Power)
                        && (llw.is_none_or(|w| w == 64) || rlw.is_none_or(|w| w == 64))
                        && let Some(v) = self.eval_real_operator(*op, left, right)
                    {
                        return v;
                    }
                    let lw = llw.unwrap_or_else(|| self.infer_width(left));
                    let rw = if matches!(op, BinaryOp::Div | BinaryOp::Mod) {
                        rlw.unwrap_or(0)
                    } else {
                        0
                    };
                    lw.max(rw).max(ctx_width)
                } else if is_comparison {
                    // §11.6.1: a comparison's operands take the MAX OF EACH
                    // OTHER's widths — never the SURROUNDING context. The
                    // assignment width leaked in, so `t32 = (a + a) > 8'h50`
                    // compared at 32 bits (0x146 > 0x50 = 1) where the
                    // reference compares the joint 8-bit width (0x46 > 0x50 =
                    // 0). Reference-validated corner: an UNSIZED literal
                    // counts as 32, so `(8'hFF << 9) == 0` widens the shift
                    // to 32 bits and compares FALSE (0x1FE00 != 0).
                    // Any operand this cannot size without evaluating keeps
                    // the historical behavior (the outer context) — sizing
                    // through infer_width would EXECUTE method calls.
                    let (llw, rlw) = (self.lrm_self_width(left), self.lrm_self_width(right));
                    // §11.8.2: a REAL operand (64 bits, or a literal the LRM
                    // width cannot size) makes the comparison real.
                    if (llw.is_none_or(|w| w == 64) || rlw.is_none_or(|w| w == 64))
                        && let Some(v) = self.eval_real_operator(*op, left, right)
                    {
                        return v;
                    }
                    match (llw, rlw) {
                        (Some(lw), Some(rw)) => lw.max(rw),
                        // §7.5.1/§7.10.2: `size()` and `num()` return an int,
                        // so `a.size() == n + m` over 6-bit n, m adds at 32
                        // bits. Asked only when the other side is narrower.
                        (l, r)
                            if l.max(r).is_none_or(|w| w < 32)
                                && (self.count_method_call(left)
                                    || self.count_method_call(right)) =>
                        {
                            ctx_width.max(32)
                        }
                        _ => ctx_width,
                    }
                } else {
                    ctx_width
                };
                // §15.5.4 / §15.5.5.3: comparing event variables compares their
                // IDENTITY (`==`, `!=`, `===`, `!==`), not a toggle value,
                // and null compares equal only to null. Guard on shape + live
                // event presence so non-event compares pay zero overhead.
                if matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Neq | BinaryOp::CaseEq | BinaryOp::CaseNeq
                ) && Self::expr_could_be_event(left)
                    && Self::expr_could_be_event(right)
                    && self.any_events_possible()
                {
                    if let Some(lk) = self.event_operand_key(left) {
                        if let Some(rk) = self.event_operand_key(right) {
                            let eq = lk == rk;
                            let is_eq = matches!(op, BinaryOp::Eq | BinaryOp::CaseEq);
                            let res = if is_eq { eq } else { !eq };
                            return Value::from_u64(res as u64, 1);
                        }
                    }
                }
                // §11.4.8 gated-call elision, RIGHT-hand mask. Handled BEFORE
                // the left operand is evaluated, because the left operand is
                // the call we are trying to avoid. Evaluating the mask first is
                // unobservable precisely because the call is pure — it has no
                // effects to reorder against.
                if matches!(op, BinaryOp::BitAnd | BinaryOp::BitOr)
                    && pre_l.is_none()
                    && pre_r.is_none()
                    && self.pure_call_name(left).is_some()
                {
                    let want_ones = matches!(op, BinaryOp::BitOr);
                    let r0 = self.eval_expr_ctx(right, self_det_w);
                    if (!want_ones || r0.width >= self_det_w)
                        && Self::absorbs_operand(&r0, want_ones) {
                        let w = self_det_w.max(1);
                        return if want_ones {
                            Value::ones(w)
                        } else {
                            Value::zero(w)
                        };
                    }
                    pre_r = Some(r0);
                }
                // §11.8.2: propagate unsigned type before nested arithmetic
                // runs or its operands widen. Type probes never execute calls.
                let joint_unsigned = if is_arith_or_bitwise
                    || matches!(op, BinaryOp::Div | BinaryOp::Mod)
                    || is_comparison
                {
                    (!is_comparison && unsigned_context)
                        || (pre_l
                            .as_ref()
                            .map(|v| v.is_signed)
                            .or_else(|| self.expression_signed_hint(left))
                            == Some(false)
                            || pre_r
                                .as_ref()
                                .map(|v| v.is_signed)
                                .or_else(|| self.expression_signed_hint(right))
                                == Some(false))
                } else if widens_left {
                    unsigned_context
                } else {
                    false
                };
                let literal_comparison = matches!(
                    op,
                    BinaryOp::CaseEq
                        | BinaryOp::CaseNeq
                        | BinaryOp::WildcardEq
                        | BinaryOp::WildcardNeq
                );
                let left_unsigned =
                    joint_unsigned && !(literal_comparison && Self::expr_is_negative_literal(left));
                // §11.6.1: an exponent is self-determined and keeps its type.
                let right_unsigned = joint_unsigned
                    && !matches!(op, BinaryOp::Power)
                    && !(literal_comparison && Self::expr_is_negative_literal(right));
                let mut l = match pre_l.take() {
                    Some(mut v) => {
                        if left_unsigned && !v.is_real {
                            v.is_signed = false;
                        }
                        v
                    }
                    None => {
                        self.shift_free_operand = shift_free_mark(left);
                        let v = self.eval_expr_typed(left, self_det_w, left_unsigned);
                        self.shift_free_operand = 0;
                        v
                    }
                };
                // §11.4.8 zero-mask elision. `0 & anything` is 0 for EVERY
                // value the other side can take — `0 & x` and `0 & z` are both
                // 0 — so the result cannot depend on the call. Gating a
                // function result with a reset mask (`{N{rst_n}} & f(..)`) is
                // ordinary RTL, and evaluating `f` for a result that is thrown
                // away dominated such a design: on a 200k-cycle benchmark the
                // call cost the same during reset as out of it.
                //
                // The LRM does evaluate both operands of a bitwise `&` (unlike
                // `&&`), so this is only legal for a callee with no observable
                // effect — hence the purity check. `self_det_w` already carries
                // the max of both operand widths, computed by INFERENCE rather
                // than evaluation, so the skipped side still sizes the result.
                // Restricted to <=64 bits, where `raw_bits` sees every bit.
                if matches!(op, BinaryOp::BitAnd | BinaryOp::BitOr) && pre_r.is_none() {
                    let want_ones = matches!(op, BinaryOp::BitOr);
                    if (!want_ones || l.width >= self_det_w)
                        && Self::absorbs_operand(&l, want_ones) && self.pure_call_name(right).is_some()
                    {
                        let w = self_det_w.max(1);
                        return if want_ones {
                            Value::ones(w)
                        } else {
                            Value::zero(w)
                        };
                    }
                }
                let is_shift_op = matches!(
                    op,
                    BinaryOp::ShiftLeft
                        | BinaryOp::ShiftRight
                        | BinaryOp::ArithShiftLeft
                        | BinaryOp::ArithShiftRight
                );
                let mut r = if let Some(mut v) = pre_r {
                    if right_unsigned && !v.is_real {
                        v.is_signed = false;
                    }
                    v
                } else if matches!(op, BinaryOp::Power) {
                    // §11.6.1: the exponent keeps its own width as well as type.
                    self.eval_expr_ctx(right, 0)
                } else if is_shift_op {
                    let rw = self.infer_width(right);
                    self.eval_expr_ctx(right, rw)
                } else {
                    self.shift_free_operand = shift_free_mark(right);
                    let v = self.eval_expr_typed(right, self_det_w, right_unsigned);
                    self.shift_free_operand = 0;
                    v
                };
                // IEEE 1800-2023 §6.16 / Table 6-9: the `==`/`!=` operators
                // are 2-STATE when applied to the `string` data type — they
                // compare the textual content and always yield a definite
                // 0 or 1, never X/Z.  xezim stores a `string` value as a
                // fixed-width 1024-bit packed vector (128-char capacity)
                // whose unused high bits are X when the string is shorter
                // than the capacity; routing a string `==`/`!=` through
                // the integral 4-state equality path would therefore
                // wrongly return X whenever either side has X padding
                // (e.g. comparing an empty string to a non-empty one).
                // Apply the 2-state text comparison ONLY when BOTH
                // operands are string-typed (a string literal counts as
                // string type): a mixed `byte != "."` comparison is an
                // INTEGRAL comparison per §11.4 (the literal is treated
                // as a packed value), and forcing string semantics on it
                // corrupts code such as hierarchical scope-string walking.
                // Both string probes below ask the same questions of an
                // unchanged state; answer each at most once.
                // IEEE 1800-2017 §11.8.1/§11.8.2: an expression is UNSIGNED as
                // soon as ANY operand is unsigned, and §11.8.2 step 2 converts
                // every operand to the EXPRESSION's signedness BEFORE it is
                // extended to the result width. So a signed operand sitting in
                // an unsigned expression is ZERO-extended, not sign-extended:
                //   `$signed(8'hFF) + 32'd1` == 32'd256, not 32'd0.
                // This is the "operands follow normal expression rules" clause
                // that §18.5.12 defers to for constraint expressions, so the
                // constraint evaluator (which routes through here) inherits it.
                // Div/Mod are context-determined in BOTH operands (§11.6.1
                // Table 11-21) and follow the same §11.8.1/§11.8.2 rules —
                // they were excluded from this widening, so `smin / sm1` in a
                // 32-bit context divided at 8 bits (wrapping -128/-1 to -128)
                // and a divide-by-zero produced x at 8 bits zero-extended
                // instead of x across the context.
                let widen_both = (is_arith_or_bitwise
                    || matches!(op, BinaryOp::Div | BinaryOp::Mod))
                    // §11.8.1 is an INTEGRAL rule: a real operand makes the
                    // expression real and sign-clearing an integer next to it
                    // turned `-1 / 1.0e-6` into 1.8e25.
                    && !l.is_real
                    && !r.is_real;
                if widen_both && !(l.is_signed && r.is_signed) {
                    l.is_signed = false;
                    r.is_signed = false;
                }
                let max_w = l.width.max(r.width).max(self_det_w);
                let wl = if widen_both && max_w > l.width {
                    l.resize(max_w)
                } else {
                    l
                };
                let wr = if widen_both && max_w > r.width {
                    r.resize(max_w)
                } else {
                    r
                };
                // §6.16.3: the relational operators on `string` operands compare
                // LEXICOGRAPHICALLY, not as zero-extended bit vectors. Comparing
                // the packed values made the comparison depend on LENGTH first:
                // "Jello" (40 bits) against "z" (8 bits) widened "z" to
                // 0x000000007A, so `"Jello" < "z"` came out FALSE even though
                // 'J' < 'z'. Equality was already correct — two byte strings
                // are equal iff their packed values are — so only the four
                // ordering operators are routed here.
                if matches!(
                    op,
                    BinaryOp::Lt
                        | BinaryOp::Leq
                        | BinaryOp::Gt
                        | BinaryOp::Geq
                        | BinaryOp::Eq
                        | BinaryOp::Neq
                ) && (self.operand_has_string_type(left) || self.operand_has_string_type(right))
                {
                    // §6.16: string comparison is by TEXT (unsigned byte order).
                    // Normalize non-string-typed operands (literals/integrals) by
                    // stripping NULs while preserving any `%u`/`%z` NULs already
                    // inside string-typed operands.
                    let a = if self.operand_has_string_type(left) {
                        wl
                    } else {
                        wl.sv_string_strip_nul()
                    };
                    let b = if self.operand_has_string_type(right) {
                        wr
                    } else {
                        wr.sv_string_strip_nul()
                    };
                    let cmp = a.sv_string_cmp(&b, false);
                    let t = match op {
                        BinaryOp::Lt => cmp < 0,
                        BinaryOp::Leq => cmp <= 0,
                        BinaryOp::Gt => cmp > 0,
                        BinaryOp::Geq => cmp >= 0,
                        BinaryOp::Eq => cmp == 0,
                        _ => cmp != 0,
                    };
                    return Value::from_u64(t as u64, 1);
                }
                    // §11.4.5/§11.4.6 widening of a signed NEGATIVE literal: the
                    // commercial consensus sign-extends `-16` against a wider
                    // unsigned operand (`u64 !== -16` is false for 64'hFF..F0)
                    // while a signed VARIABLE — or a bare signed sized literal
                    // (`4'sb1101`) — in the same position follows §11.8 and
                    // zero-extends when the expression is unsigned. The
                    // distinction lives in the EXPRESSION (unary-minus vs
                    // sized literal/variable), so it is applied here rather
                    // than in Value::case_eq.
                    if matches!(
                        op,
                        BinaryOp::CaseEq
                            | BinaryOp::CaseNeq
                            | BinaryOp::WildcardEq
                            | BinaryOp::WildcardNeq
                    ) {
                        let (mut a, mut b) = (wl, wr);
                        if a.is_signed
                            && a.width < b.width
                            && Self::expr_is_negative_literal(left)
                        {
                            a = a.resize(b.width);
                        }
                        if b.is_signed
                            && b.width < a.width
                            && Self::expr_is_negative_literal(right)
                        {
                            b = b.resize(a.width);
                        }
                    return match op {
                        BinaryOp::CaseEq => a.case_eq(&b),
                        BinaryOp::CaseNeq => a.case_eq(&b).logic_not(),
                        BinaryOp::WildcardEq => a.wildcard_eq(&b),
                        _ => a.wildcard_ne(&b),
                    };
                }
                match op {
                    BinaryOp::Add => wl.add(&wr),
                    BinaryOp::Sub => wl.sub(&wr),
                    BinaryOp::Mul => wl.mul(&wr),
                    BinaryOp::Div => wl.div(&wr),
                    BinaryOp::Mod => wl.modulo(&wr),
                    // §11.6.1: `**`'s LEFT operand is context-determined;
                    // the load gave its declared width, so `a ** 2` in a
                    // 32-bit context computed at 8 bits and read 0x90 for
                    // 0x7e90. Widen to the operation width first (the right
                    // operand stays self-determined).
                    BinaryOp::Power => {
                        let opw = self_det_w.max(wl.width);
                        wl.resize(opw).power(&wr)
                    }
                    // §11.8.1: the integral result is signed when both
                    // operands are signed. The bit-plane helpers clear it.
                    BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::BitXnor => {
                        let mut value = match op {
                            BinaryOp::BitAnd => wl.bitwise_and(&wr),
                            BinaryOp::BitOr => wl.bitwise_or(&wr),
                            BinaryOp::BitXor => wl.bitwise_xor(&wr),
                            _ => wl.bitwise_xor(&wr).bitwise_not(),
                        };
                        value.is_signed = wl.is_signed && wr.is_signed;
                        value
                    }
                    BinaryOp::LogAnd => wl.logic_and(&wr),
                    BinaryOp::LogOr => wl.logic_or(&wr),
                    BinaryOp::LogImplies => wl.logic_impl(&wr),
                    BinaryOp::LogEquiv => wl.logic_equiv(&wr),
                    BinaryOp::Eq => wl.is_equal(&wr),
                    BinaryOp::Neq => wl.is_not_equal(&wr),
                    BinaryOp::CaseEq => wl.case_eq(&wr),
                    BinaryOp::CaseNeq => wl.case_eq(&wr).logic_not(),
                    BinaryOp::WildcardEq => wl.wildcard_eq(&wr),
                    BinaryOp::WildcardNeq => wl.wildcard_ne(&wr),
                    BinaryOp::Lt => wl.less_than(&wr),
                    BinaryOp::Leq => wl.leq(&wr),
                    BinaryOp::Gt => wl.greater_than(&wr),
                    BinaryOp::Geq => wl.geq(&wr),
                    BinaryOp::ShiftLeft | BinaryOp::ArithShiftLeft => {
                        // Widen left operand to context width before shifting
                        let wide_l = if self_det_w > wl.width {
                            wl.resize(self_det_w)
                        } else {
                            wl
                        };
                        wide_l.shift_left(&wr)
                    }
                    BinaryOp::ShiftRight | BinaryOp::ArithShiftRight => {
                        // §11.4.10: a shift's LEFT operand is
                        // context-determined, so it is resized to the
                        // expression's width BEFORE the shift — exactly as the
                        // left-shift arm above already does. Without it a
                        // signed operand shifted at its own narrow width and
                        // only then widened, so the vacated high bits came from
                        // the narrow result rather than the sign extension:
                        // `int i = 4'sb1100 >> 1` gave 6 instead of
                        // 32'h7FFF_FFFE. Only `>>` shows it — `>>>` and `<<`
                        // agree either way, which is why it survived.
                        let wide_l = if self_det_w > wl.width {
                            wl.resize(self_det_w)
                        } else {
                            wl
                        };
                        if matches!(op, BinaryOp::ShiftRight) {
                            wide_l.shift_right(&wr)
                        } else {
                            wide_l.arith_shift_right(&wr)
                        }
                    }
                    _ => Value::new(wl.width.max(wr.width)),
                }
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                // §11.4.11/§11.8.2: with a REAL arm the result is real; the
                // integral arm converts from its self-determined value
                // (`c ? (u - 2) : 1.5` is 4294967295.0 for `int unsigned u =
                // 1`).
                // (A node with a known non-64 static width is integral.)
                let maybe_real = |e: &Expression| !e.cached_width.get().is_some_and(|w| w != 64);
                if (maybe_real(then_expr) || maybe_real(else_expr))
                    && let Some(v) = self.eval_real_conditional(condition, then_expr, else_expr)
                {
                    return v;
                }
                // §12.6.3: a conditional expression predicate may use `matches`
                // and `&&&`; any pattern bindings stay in scope for `then_expr`
                // (including the §11.4.11 ambiguous-condition merge) and are
                // popped before evaluating `else_expr`.
                let (c, pat_frames) = if Self::cond_uses_pattern_match(condition) {
                    self.eval_cond_predicate(condition)
                } else {
                    (self.eval_expr(condition), Vec::new())
                };
                let arms_unsigned = unsigned_context
                    || self.expression_signed_hint(then_expr) == Some(false)
                    || self.expression_signed_hint(else_expr) == Some(false);
                // §11.6.1 Table 11-21: `?:` is context-determined — its result
                // is the MAX of the two operands' widths and the assignment
                // context. Both arms are sized to that width BEFORE evaluating
                // the chosen one, so `c ? (a + b) : d` with signed 4-bit
                // `a + b` and 8-bit `d` computes `a + b` at 8 bits (10), not
                // at 4 bits and then widened (−6) — issue #2028 #8. (Signed
                // ternaries widened only when an arm was unsigned, so a
                // fully-signed ternary computed its chosen arm at the
                // self-determined width.)
                let arm_ctx = ctx_width
                    .max(self.lrm_self_width(then_expr).unwrap_or(0))
                    .max(self.lrm_self_width(else_expr).unwrap_or(0));
                if c.is_nonzero().is_none() {
                    // §11.4.11: both arms run for an unknown condition.
                    // Nonintegral arms preserve equal values and otherwise
                    // return the default value for their result type.
                    let t_is_string = self.operand_has_string_type(then_expr);
                    let e_is_string = self.operand_has_string_type(else_expr);
                    if t_is_string || e_is_string {
                        let t = self.eval_expr(then_expr);
                        self.pop_pattern_binding_frames(pat_frames);
                        let e = self.eval_expr(else_expr);
                        let t = if t_is_string { t } else { t.sv_string_strip_nul() };
                        let e = if e_is_string { e } else { e.sv_string_strip_nul() };
                        return t.merge_unknown_string(&e);
                    }
                    if self.expr_is_class_handle(then_expr)
                        || self.expr_is_class_handle(else_expr)
                    {
                        let t = self.eval_expr(then_expr);
                        self.pop_pattern_binding_frames(pat_frames);
                        let e = self.eval_expr(else_expr);
                        return Value::merge_unknown_class_handle(&t, &e);
                    }
                    // IEEE 1800 §11.4.11 Table 11-21: per-bit merge — bit is known
                    // only where both branches agree; otherwise X.
                    let mut t = self.eval_expr_typed(then_expr, arm_ctx, arms_unsigned);
                    self.pop_pattern_binding_frames(pat_frames);
                    let mut e = self.eval_expr_typed(else_expr, arm_ctx, arms_unsigned);
                    // §5.7.1: a fill branch widens to the other branch before
                    // the per-bit merge (resize consumes the fill flag).
                    if t.is_fill && !e.is_fill {
                        t = t.resize(e.width);
                    } else if e.is_fill && !t.is_fill {
                        e = e.resize(t.width);
                    }
                    // §11.6.1 Table 11-21: BOTH branches sit at the same width
                    // before the bit merge. `eval_expr_typed` returns a bare
                    // ident at its declared width regardless of arm_ctx, so a
                    // narrow signed arm keeps leading unknowns (`1'bx ? n4 :
                    // n8` with a 4-bit n4 and 8-bit n8 merged n4 as 4-bit,
                    // ORing in four leading Xs). Equalize to the wider arm;
                    // each arm extends by its own signedness, so a signed 4
                    // bit -1 -> 8'hff and merges cleanly with the 8-bit arm —
                    // issue #2028 #12.
                    let mw = t.width.max(e.width).max(arm_ctx);
                    if arms_unsigned {
                        t.is_signed = false;
                        e.is_signed = false;
                    }
                    if t.width < mw {
                        t = t.resize(mw);
                    }
                    if e.width < mw {
                        e = e.resize(mw);
                    }
                    t.merge_unknown(&e)
                } else {
                    let is_true = c.is_true();
                    let taken = if is_true {
                        then_expr
                    } else {
                        self.pop_pattern_binding_frames(pat_frames);
                        let mut v = self.eval_expr_typed(else_expr, arm_ctx, arms_unsigned);
                        let str_result = self.operand_has_string_type(then_expr)
                            || self.operand_has_string_type(else_expr);
                        if str_result && !v.is_real && !self.operand_has_string_type(else_expr) {
                            v = v.sv_string_strip_nul();
                        }
                        if !str_result && !v.is_real {
                            if arms_unsigned {
                                v.is_signed = false;
                            }
                            if v.width < arm_ctx || (v.is_fill && arm_ctx != 0) {
                                v = v.resize_for_assign(arm_ctx);
                            }
                        }
                        return v;
                    };
                    let mut v = self.eval_expr_typed(taken, arm_ctx, arms_unsigned);
                    self.pop_pattern_binding_frames(pat_frames);
                    let str_result = self.operand_has_string_type(then_expr)
                        || self.operand_has_string_type(else_expr);
                    if str_result && !v.is_real && !self.operand_has_string_type(taken) {
                        v = v.sv_string_strip_nul();
                    }
                    // §11.6.1, §11.8.1: a plain read can still return its
                    // declared width. Fit it to the type of the conditional
                    // without evaluating the unselected expression.
                    if !str_result && !v.is_real {
                        if arms_unsigned {
                            v.is_signed = false;
                        }
                        if v.width < arm_ctx || (v.is_fill && arm_ctx != 0) {
                            v = v.resize_for_assign(arm_ctx);
                        }
                    }
                    v
                }
            }
            ExprKind::Concatenation(parts) => {
                // IEEE 1800-2023 §6.16 Table 6-9: concatenation with at least
                // one `string`-typed operand is a string concatenation.
                // Literal-only / literal+integral concats stay integral bit-vector
                // concatenations.
                if parts.iter().any(|p| self.operand_has_string_type(p)) {
                    let mut out: Vec<u8> = Vec::new();
                    for p in parts {
                        let pv = self.eval_expr(p);
                        let bytes = pv.sv_string_bytes_cow();
                        if self.operand_has_string_type(p) {
                            out.extend_from_slice(&bytes);
                        } else {
                            out.extend(bytes.iter().copied().filter(|&b| b != 0));
                        }
                    }
                    return Value::from_bytes(&out);
                }
                if parts.is_empty() {
                    Value::zero(0)
                } else {
                    let mut vals = Vec::with_capacity(parts.len());
                    for p in parts.iter().rev() {
                        vals.push(self.eval_expr(p));
                    }
                    Value::concat_refs(vals.iter().rev())
                }
            }
            ExprKind::StreamOp(bx_stream_op) => {let (left_to_right, slice_size, exprs) = (&bx_stream_op.left_to_right, &bx_stream_op.slice_size, &bx_stream_op.exprs);
                // §11.4.14.1: a class handle streams its object's members.
                let expanded = self.expand_class_stream_operands(exprs);
                let exprs = expanded.as_ref().unwrap_or(exprs);
                // Concat in source order: MSB = first expr. Build by concatenating from LSB (last expr).
                let concat = if exprs.is_empty() {
                    Value::zero(0)
                } else {
                    let mut pieces = Vec::with_capacity(exprs.len());
                    for p in exprs.iter().rev() {
                        // §11.4.14.1: an unpacked struct streams its members
                        // in declaration order.
                        if let Some((name, su)) = self.stream_struct_operand(p) {
                            // §6.24.3: a dynamically sized member streams
                            // its current contents, not one leaf.
                            pieces.push(if self.struct_streams_member_wise(&su, 0) {
                                self.struct_member_stream_packed(p, &su)
                            } else {
                                self.stream_struct_bits(&name, &su)
                            });
                            continue;
                        }
                        // An array, a collection or a class object may hold
                        // such structs too.
                        if let Some(v) = self.struct_stream_packed(p) {
                            pieces.push(v);
                            continue;
                        }
                        // §11.4.14.1: an associative array streams its entries
                        // in index order, a collection of collections its
                        // elements row by row.
                        if let Some((name, ew)) = self.dyn_stream_operand(p) {
                            let mut acc = Value::zero(0);
                            for elem in self.dyn_stream_elems(&name) {
                                acc = acc.concat_with(&self.dyn_stream_read(&elem, ew));
                            }
                            pieces.push(acc);
                            continue;
                        }
                        let piece = self
                            .stream_operand_packed(p)
                            .unwrap_or_else(|| self.eval_expr(p));
                        pieces.push(piece);
                    }
                    Value::concat_refs(pieces.iter().rev())
                };
                let streamed = {
                    // §11.4.14.4: the slice-size legality check applies to
                    // BOTH streaming directions — `{>> 0 {a}}` errors just
                    // like `{<< 0 {a}}`, though only `<<` (left-to-right)
                    // performs the per-slice reversal (`>>` streams MSB-first
                    // and leaves the bits in place).
                    let slice = self.stream_slice_size_bits(slice_size.as_deref());
                    if !*left_to_right {
                        concat
                    } else {
                        concat.reverse_slices(slice)
                    }
                };
                // §11.4.14.2: a stream assigned to a WIDER integral target is
                // LEFT-justified — the LRM's own example is
                //   `bit [99:0] d = {>>{a, b, c}};  // d[3:0] = 0`
                // (a 96-bit stream landing in d[99:4]), and the companion
                // `int j = {>>{a, b, c}};` is called an ERROR precisely because
                // a stream may not be truncated. This is the opposite of an
                // ordinary assignment, which zero-extends on the LEFT, and the
                // rule holds for a cast too (`int'({<<8{16'hABCD}})` is
                // 32'hcdab_0000, not 32'h0000_cdab).
                //
                // `ctx_width` is the assignment/cast target width; it is 0
                // wherever no target width applies, so the self-determined
                // value is returned unchanged there. A NARROWER target is an
                // LRM error (a stream may not be truncated — `int j =
                // {>>{a, b, c}}`), reported fatal like the reference.
                let is_string_stream = exprs
                    .iter()
                    .any(|p| self.operand_has_string_type(p));
                let may_trunc = !is_string_stream
                    && ctx_width > 0
                    && ctx_width < streamed.width;
                if may_trunc {
                    self.emit_severity_text(
                        "Error",
                        "Width do not match between LHS and RHS: streaming concat may not be truncated",
                    );
                    self.saw_fatal = true;
                    streamed
                } else if ctx_width > streamed.width {
                    let pad = Value::zero(ctx_width - streamed.width);
                    Value::concat_refs([&streamed, &pad].into_iter())
                } else {
                    streamed
                }
            }
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                // Replication evaluation. Two correctness/perf fixes vs. the
                // old `for _ in 0..n { r = inner.concat_with(&r); }` loop:
                //
                // 1) **O(n × inner.width) instead of O(n²)**: pre-allocate
                //    the result `Value::zero(n × inner.width)` and copy
                //    `inner` into each slot at offset `k × inner.width`.
                //    Mirrors a reference simulator's `of_REPLICATE` (`vvp_vector4_t res
                //    (val.size() * rept, BIT4_X); for (idx) res.set_vec
                //    (idx * val.size(), val);`). The old loop allocated a
                //    growing `Value` each iteration and copied the
                //    accumulator — quadratic in `n`.
                //
                // 2) **Clamp the count**. `to_u64()` on a Value with X bits
                //    returns the masked value, which can be u64::MAX for
                //    pathological signals; the resulting `Value::zero(huge)`
                //    + `for _ in 0..huge` would either OOM or run forever.
                //    IEEE 1800 says replication with X count is undefined;
                //    treat anything above MAX_REPL as 0 and let downstream
                //    resize handle it.
                const MAX_REPL: u64 = 1 << 20;
                let count_val = self.eval_expr(count);
                if exprs.iter().any(|e| self.operand_has_string_type(e)) {
                    let Some(c) = count_val.to_i64() else {
                        return Value::zero(0);
                    };
                    if count_val.has_xz() || c <= 0 || (c as u64) > MAX_REPL {
                        return Value::zero(0);
                    }
                    let mut unit: Vec<u8> = Vec::new();
                    for e in exprs {
                        let pv = self.eval_expr(e);
                        let bytes = pv.sv_string_bytes_cow();
                        if self.operand_has_string_type(e) {
                            unit.extend_from_slice(&bytes);
                        } else {
                            unit.extend(bytes.iter().copied().filter(|&b| b != 0));
                        }
                    }
                    if unit.is_empty() {
                        return Value::zero(0);
                    }
                    let n = c as usize;
                    let mut out = Vec::with_capacity(unit.len().saturating_mul(n));
                    for _ in 0..n {
                        out.extend_from_slice(&unit);
                    }
                    return Value::from_bytes(&out);
                }
                let n_raw = count_val.to_u64().unwrap_or(1);
                let n = if n_raw > MAX_REPL { 0 } else { n_raw };
                let inner = if exprs.is_empty() {
                    Value::zero(0)
                } else {
                    let mut vals = Vec::with_capacity(exprs.len());
                    for e in exprs.iter().rev() {
                        vals.push(self.eval_expr(e));
                    }
                    Value::concat_refs(vals.iter().rev())
                };
                inner.replicate(n as usize)
            }
            ExprKind::Index { expr, index } => {
                // §7.4.1: packed record parameters have one entry for
                // each declared element of an array member.
                let param_member = match &expr.kind {
                    ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty()
                        && h.path[1].selects.is_empty() && !h.path[1].scoped =>
                        Some((&h.path[0].name.name, &h.path[1].name.name)),
                    ExprKind::MemberAccess(m) if !m.scoped => match &m.expr.kind {
                        ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() =>
                            Some((&h.path[0].name.name, &m.member.name)),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((name, field)) = param_member
                    && self.module.parameters.contains_key(name)
                    && self.frame_get(name).is_none()
                    && !self.enclosing_class_property_shadows(name)
                    && let Some(i) = self.eval_scalar_self(index)
                    && let Some(v) = self.module.parameters.get(&format!("{name}.{field}[{i}]"))
                {
                    return v.clone();
                }
                // §7.8.1, §11.4.2: probing whether an associative row is
                // a queue must not consume the first key's side effects.
                if self.has_any_assoc_arrays()
                    && let ExprKind::Index { expr: root, index: first } = &expr.kind
                    && !Self::cond_expr_is_effect_free(first, false)
                    && self.assoc_array_storage_name(root).is_some()
                {
                    let row = Expression::new(
                        ExprKind::Index {
                            expr: root.clone(),
                            index: Box::new(self.capture_index_literal(first, root)),
                        },
                        expr.span,
                    );
                    let frozen = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(row),
                            index: index.clone(),
                        },
                        whole.span,
                    );
                    return self.eval_expr_ctx_inner(&frozen, ctx_width, unsigned_context);
                }
                // §7.4.1/§11.5.1: a bit of a vector the call frame holds, at
                // the bit its declared range labels; it hides a design
                // variable of its name.
                if !self.local_stack.is_empty()
                    && let Some(v) = self.frame_vector_select_read(expr, None, index, None)
                {
                    return v;
                }
                // §6.16, §6.16.3 (#1829, #1830): character select `h.s[i]`,
                // `this.s[i]`, `C::st[i]`, `h.q[k][i]`, `h.parr[1].name[0]`,
                // `get().n.t[1]`, `mkst().name[1]` returns signed `byte` (0 out
                // of range), not bit `i` of the 1024-bit container.
                let string_call = matches!(&Self::unparen(expr).kind, ExprKind::Call(_));
                if (string_call || !self.module.classes.is_empty() || !self.string_member_names.is_empty())
                    && self.string_prop_char_receiver(expr)
                {
                    let s = self.eval_expr(expr);
                    let iv = self.eval_expr(index);
                    let bytes = s.sv_string_bytes();
                    let ch = iv
                        .to_i64()
                        .filter(|&i| !iv.has_xz() && i >= 0 && (i as usize) < bytes.len())
                        .map(|i| bytes[i as usize])
                        .unwrap_or(0);
                    let mut v = Value::from_u64(u64::from(ch), 8);
                    v.is_signed = true;
                    return v;
                }
                // §8.23: an element of a class-qualified property
                // (`storage::arr[1]`) reads it through the current object.
                if matches!(
                    expr.kind,
                    ExprKind::Index { .. } | ExprKind::MemberAccess(_)
                ) && let Some(this_rel) = self.class_qualified_canon(expr)
                {
                    let folded = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(this_rel),
                            index: index.clone(),
                        },
                        expr.span,
                    );
                    return self.eval_expr_ctx(&folded, ctx_width);
                }
                // #1108: an element of an array member of an instance-array
                // element (`lane[0].nest[1][j]`).
                if let Some(base) = self.inst_array_member_canon(expr) {
                    let folded = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(base),
                            index: index.clone(),
                        },
                        expr.span,
                    );
                    return self.eval_expr_ctx(&folded, ctx_width);
                }
                if let Some(selected) = self.selected_aggregate_rhs(None, expr) {
                    let selected = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(selected),
                            index: index.clone(),
                        },
                        expr.span,
                    );
                    return self.eval_expr_ctx(&selected, ctx_width);
                }
                // §6.16: `p.name[i]` on a `string` member of an unpacked struct
                // (one held in a class property too) reads a character.
                if self.string_member_char_base(expr) {
                    let text = self.eval_expr(expr).sv_string_bytes();
                    let i = self.eval_expr(index).to_u64().unwrap_or(0) as usize;
                    return Self::sv_byte(text.get(i).copied().unwrap_or(0));
                }

                if self.any_events_possible() && !matches!(&expr.kind, ExprKind::Call(_)) {
                    let leaf = match &expr.kind {
                        ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                        ExprKind::MemberAccess(bx_member_access4) => { let member = &bx_member_access4.member; Some(member.name.as_str()) },
                        _ => None,
                    };
                    if let Some(l) = leaf
                        && (self.module.events.contains(l)
                            || self.class_event_names().contains(l))
                    {
                        if let Some(v) = self.event_bool_value(whole) {
                            return v;
                        }
                    }
                }
                // §14.13 (#1850): packed element/bit select of a clocking-block
                // input (`cb.pc[1]`, `cb.pc[1][12]`, `cb.asc[1]`) inside a
                // module process or task/function body.
                if !self.clocking_meta.is_empty()
                    && let Some(v) = self.clocking_packed_index_read(expr, index)
                {
                    return v;
                }
                if matches!(expr.kind, ExprKind::MemberAccess(_))
                    && let Some(value) = self.declared_module_memory_read(expr, index)
                {
                    return value;
                }
                // §13.4/§7.4: an element of a function's or method's returned
                // collection (`f()[k]`, `o.build()[k]`). Evaluating the call
                // as a scalar and bit-selecting it read 0 or x.
                if let ExprKind::Call(bx_call2) = &expr.kind
                    && self.call_returns_collection(&bx_call2.func)
                {let (cf, cargs) = (&bx_call2.func, &bx_call2.args);
                    self.pending_ret_collection = None;
                    let _ = self.eval_call(cf, cargs);
                    if let Some(src) = self.take_pending_ret_collection() {
                        let iv = self.eval_expr(index);
                        if self.is_associative_array(&src) {
                            return self.coll_elem_read(&src, &src, iv, ctx_width);
                        }
                        if let Some(i) = iv.to_i64().filter(|_| !iv.has_xz()) {
                            if i >= 0 && (i as u64) < self.get_queue_size(&src) {
                                if let Some(v) =
                                    self.get_signal_value_by_name(&format!("{}[{}]", src, i))
                                {
                                    return v;
                                }
                            }
                        }
                        // §7.4.6: out of range or x/z reads the element default.
                        return self
                            .coll_missing_elem_value(&src)
                            .unwrap_or_else(|| Value::new(32));
                    }
                }
                // §8.25: class constant arrays precede packed-property probes.
                // The declaration-name cache excludes ordinary indexed reads
                // before constructing or resolving a class-scope path.
                if !self.module.classes.is_empty()
                    && Self::receiver_prop_name(expr).is_some_and(|name| {
                        self.class_member_names().constant_arrays.contains(name)
                    })
                    && let Some(v) = self.class_param_array_element(expr, index)
                {
                    return v;
                }
                // Element select on a packed multi-dimensional CLASS property.
                if let Some((h, prop, idx_exprs)) = self.prop_index_chain_parts(expr, index) {
                    // §7.4: an element of an unpacked array property of
                    // multi-dimensional packed elements, then packed selects.
                    if idx_exprs.len() >= 2
                        && !self.class_prop_packed_dims(h, &prop).is_some()
                        && let Some((ev, pd, pidx, _)) =
                            self.class_packed_operand(h, &prop, &idx_exprs)
                        && !pidx.is_empty()
                        && pidx.len() <= pd.len()
                    {
                        return match Self::packed_chain_slice(ev.width as u64, &pd, &pidx) {
                            Some((lsb, w)) => ev.range_select((lsb + w - 1) as usize, lsb as usize),
                            None => Value::new(Self::packed_chain_width(
                                ev.width as u64,
                                &pd,
                                pidx.len(),
                            ) as u32),
                        };
                    }
                    if let Some(dims) = self.class_prop_packed_dims(h, &prop) {
                        if idx_exprs.len() <= dims.len() {
                            let idx: Vec<Value> =
                                idx_exprs.iter().map(|ie| self.eval_expr(ie)).collect();
                            if let Some(base_v) = self.read_member_value(h, &prop) {
                                return match Self::packed_chain_slice(
                                    base_v.width as u64,
                                    &dims,
                                    &idx,
                                ) {
                                    Some((lsb, w)) => {
                                        base_v.range_select((lsb + w - 1) as usize, lsb as usize)
                                    }
                                    None => Value::new(Self::packed_chain_width(
                                        base_v.width as u64,
                                        &dims,
                                        idx.len(),
                                    )
                                        as u32),
                                };
                            }
                        }
                    }
                }
                // §7.4.5: an element of a packed-array field of a packed
                // struct reached through a member chain (`h.r.t[k]`,
                // `a[0].r.t[k]`): the field's first dimension picks an
                // element, not a bit.
                //
                // The resolver usually flattens such a chain to a bare Ident
                // (`h.frame.lanes[0]` → `Ident h.frame.lanes`), so the
                // MemberAccess-only probe above misses it; reconstruct the
                // struct-side of the chain (`h.frame`) and reuse the same
                // element slicing.
                if let ExprKind::Ident(h) = &expr.kind
                    && h.path.len() >= 2
                    && !h.path.iter().any(|s| !s.selects.is_empty())
                    // Only a chain through a struct-typed class property can
                    // name such a field; `obj.arr[i]` and `u.mem[i]` skip
                    // building the receiver.
                    && h.path[..h.path.len() - 1]
                        .iter()
                        .any(|s| self.struct_prop_name_possible(&s.name.name))
                {
                    let last = h.path.len() - 1;
                    // `h.frame.lanes` → sb = `(h).frame` (MemberAccess),
                    // member = `lanes`.
                    let sb = Self::ident_prefix_member_access(expr, last);
                    let member = crate::ast::Identifier {
                        name: h.path[last].name.name.clone(),
                        span: expr.span,
                    };
                    if let Some(v) = self.struct_field_elem_read(&sb, &member, index) {
                        return v;
                    }
                }
                if let ExprKind::MemberAccess(bx_member_access5) = &expr.kind
                    && (matches!(bx_member_access5.expr.kind, ExprKind::MemberAccess(_))
                        // Â§7.4.5 implicit-`this` receiver: `frame.lanes[0]`
                        // inside a method flattens to
                        // `MemberAccess{ Ident[frame], lanes }`.
                        || (matches!(&bx_member_access5.expr.kind, ExprKind::Ident(bh)
                                if bh.path.len() == 1
                                    && self.struct_prop_name_possible(&bh.path[0].name.name))
                            && self.this_stack.last().copied().flatten().is_some())
                        // `arr[i].lanes[k]`: an element of an unpacked-array
                        // property of the struct (Â§7.4.1).
                        || matches!(&bx_member_access5.expr.kind, ExprKind::Index { expr: ab, .. }
                            if matches!(&ab.kind, ExprKind::Ident(ah)
                                if ah.path.len() <= 2
                                    && self.struct_prop_name_possible(
                                        &ah.path[ah.path.len() - 1].name.name))))
                    && let Some(v) = self.struct_field_elem_read(&bx_member_access5.expr, &bx_member_access5.member, index)
                {let (_sb, _member) = (&bx_member_access5.expr, &bx_member_access5.member);
                    return v;
                }
                // Every shape probe below used to re-resolve this same base
                // identifier from scratch — up to ten resolutions, each with
                // its own allocation, per indexed read. On an axi4Lite UVM run
                // that was ~24M of the 52.8M total resolutions. Resolve once.
                // Sound: for one AST node the result is idempotent — the
                // memoized path deliberately skips the scope-hint ratchet, so
                // the repeats were pure overhead, not a second decision.
                let base_nm: Option<std::borrow::Cow<str>> = match &expr.kind {
                    ExprKind::Ident(h) => Some(self.resolve_hier_name(h)),
                    _ => None,
                };
                // §8.9: `Cls::S[i]` of a static fixed array — the resolver
                // collapses the two-segment form to the bare leaf, which
                // named no array and read a bit of a scalar cell instead.
                if let ExprKind::Ident(h) = &expr.kind
                    && h.path.len() == 2
                    && base_nm
                        .as_deref()
                        .is_some_and(|n| !self.has_array_entry(n))
                    && let Some(k) = self.static_fixed_key_from_hier(h)
                {
                    let ew = self.array_bounds_opt(&k).map(|t| t.2).unwrap_or(1).max(1);
                    let iv = self.eval_expr(index);
                    return match iv.to_i64().filter(|_| !iv.has_xz()) {
                        Some(i) => self
                            .get_signal_value_by_name(&format!("{}[{}]", k, i))
                            .unwrap_or_else(|| Value::new(ew)),
                        None => Value::new(ew),
                    };
                }
                // §7.4.6 / §11.5.1: an x/z index reads x at the ELEMENT width,
                // NOT element 0. `to_u64`/`to_i64` mask x bits to zero and
                // never fail, so every `unwrap_or` below silently addressed
                // element 0 and an unknown index returned real array data.
                // Only for a side-effect-free index, so the extra evaluation
                // cannot run a call twice.
                if let ExprKind::Ident(_h) = &expr.kind
                    && Self::cond_expr_is_effect_free(index, false)
                {
                    let nm = base_nm.as_deref().unwrap_or("");
                    if !self.is_associative_array(nm)
                        && let Some((_, _, ew)) = self.array_bounds_opt(nm)
                    {
                        if self.eval_expr(index).has_xz() {
                            if let Some(v) = self.coll_missing_elem_value(nm) {
                                return v;
                            }
                            if self.is_string_collection(nm) {
                                return Value::from_string("");
                            }
                            if self.module.two_state_signals.contains(nm) {
                                let mut v = Value::zero(ew.max(1));
                                v.is_signed = self.signed_signals.contains(nm);
                                return v;
                            }
                            return Value::new(ew.max(1));
                        }
                    }
                }
                // §7.4.2: `arr[i]…[j].field[k]` over a PACKED array of packed
                // structs. `arr[i]` is a bit slice of one backing vector, so
                // there is no `arr[i]` signal to select from — resolve the
                // whole path to an offset instead. Shares the resolver with
                // the write side so the two cannot drift: reading and writing
                // the same expression must address the same bits.
                if let Some((sig, lsb, w)) = self.packed_struct_elem_slice(expr, index)
                    && let Some(v) = self.get_signal_value_by_name(&sig)
                    && lsb + w <= v.width
                {
                    return v.range_select((lsb + w - 1) as usize, lsb as usize);
                }
                // §11.5.1: a constant part-select of a packed ARRAY keeps the
                // original element labels, so `(X[15:0])[11]` selects ELEMENT
                // 11 of X — not bit 11 of a 16-bit slice. Port connections
                // like `.p(arr[15:0])` produce exactly this shape after
                // inlining grafts the port's select onto the connection; the
                // slice-of-bits reading returned a single widened bit (0/x)
                // and the consumer never saw the element. Normalize to a plain
                // element select of the underlying signal.
                if let ExprKind::RangeSelect(bx_range_select5) = &expr.kind {let rs_base = &bx_range_select5.expr;
                    if let ExprKind::Ident(h) = &rs_base.kind {
                        let nm = self.resolve_hier_name(h);
                        let elemish = self
                            .module
                            .packed_signal_elem_widths
                            .get(&*nm)
                            .is_some_and(|&ew| ew > 1)
                            || self
                                .module
                                .packed_full_dims
                                .get(&*nm)
                                .is_some_and(|d| d.len() > 1);
                        if elemish {
                            let norm = Expression::new(
                                ExprKind::Index {
                                    expr: rs_base.clone(),
                                    index: index.clone(),
                                },
                                expr.span,
                            );
                            return self.eval_expr_ctx(&norm, ctx_width);
                        }
                    }
                }
                // §7.4.1: an ELEMENT select of a multi-dimensional PACKED
                // array (`logic [3:0][1:0] arr; arr[1]`) has a self-determined
                // width — the ELEMENT width. This context-width evaluator had
                // no case for it and fell through to a one-BIT read, so the
                // value came back X.
                //
                // Only an explicit size cast routes through here, which is why
                // it hid for so long: `arr[1]`, `{6'b0, arr[1]}` and a plain
                // widening assignment were all correct, while `8'(arr[1])` was
                // X. In real RTL the symptom was `1 << arr[i]` and
                // `arr[i] + 1` going X inside a submodule, poisoning
                // everything downstream while the array itself printed fine.
                //
                // Guarded on the base NOT being an unpacked array: for
                // `wire [1:0][7:0] w [0:1]`, `w[0]` indexes the UNPACKED
                // dimension first and must stay on the existing path.
                if let ExprKind::Ident(_h) = &expr.kind {
                    let nm = base_nm.as_deref().unwrap_or("");
                    if !self.has_array_entry(nm)
                        && (self.signal_name_to_id.contains_key(nm)
                            || self.module.packed_signal_elem_widths.contains_key(nm))
                    {
                        if let Some(&ew) = self.module.packed_signal_elem_widths.get(nm) {
                            // `ew == 1` is a real element width when the inner
                            // packed dimension collapses (`[N-1:0][0:0]`, which
                            // a parameterized design produces when
                            // `$clog2(2) - 1 == 0`); accept it only when the
                            // declared packed dims really are multi-dimensional.
                            let multi_packed = self
                                .module
                                .packed_full_dims
                                .get(nm)
                                .is_some_and(|d| d.len() > 1);
                            if ew > 1 || multi_packed {
                                // Extract here rather than delegating to
                                // `eval_expr`: that path routes multi-dim
                                // packed reads back through this function, so
                                // delegating recurses forever.
                                let base_v = self.eval_expr(expr);
                                if base_v.width >= ew {
                                    // §11.5.1: an x/z or out-of-range element
                                    // index reads a whole-x element.
                                    return match self.eval_expr(index).to_index() {
                                        Some(i) => match self.packed_elem_lsb(nm, i, ew) {
                                            Some(lo)
                                                if lo + ew as usize <= base_v.width as usize =>
                                            {
                                                base_v.range_select(lo + ew as usize - 1, lo)
                                            }
                                            _ => {
                                                if self.packed_array_two_state(nm) {
                                                    Value::zero(ew)
                                                } else {
                                                    Value::new(ew)
                                                }
                                            }
                                        },
                                        None => {
                                            if self.packed_array_two_state(nm) {
                                                Value::zero(ew)
                                            } else {
                                                Value::new(ew)
                                            }
                                        }
                                    };
                                }
                            }
                        }
                    }
                }
                if env_set_cached!("XEZIM_EV_DBG") {
                    eprintln!(
                        "[EVDBG] idx-eval base_fmn={:?} qb={:?} ean={:?} nin={:?}",
                        self.flat_member_name(expr),
                        self.indexed_queue_base(expr),
                        self.expr_assoc_name(expr),
                        self.nested_index_name(expr)
                    );
                }
                // §7.4.1: `<obj>.<prop>[i]` on a multi-dimensional PACKED array
                // class property selects an ELEMENT, not a bit. Gated on the
                // receiver's shape so nothing else re-evaluates `expr`.
                if !self.no_class_objects()
                    && matches!(
                        &expr.kind,
                        ExprKind::MemberAccess(_) | ExprKind::Ident(_) | ExprKind::This
                    )
                {
                    if let Some(r) = self.class_packed_elem_ref(expr, index) {
                        return self.read_class_agg(&r);
                    }
                }
                // §7.4.1 on a CALL result: `mk_vec()[1]` where the return type
                // is a multi-dim packed vector selects an ELEMENT. Without the
                // return type in hand this fell through to a bit-select.
                if let ExprKind::Call(bx_call3) = &expr.kind {let func = &bx_call3.func;
                    let shape = self.call_return_type(func).and_then(|ret| {
                        let resolved = Self::resolve_type_ref(&ret, &self.module.typedef_types);
                        let dims = match &resolved {
                            DataType::IntegerVector { dimensions, .. } => dimensions,
                            DataType::Implicit { dimensions, .. } => dimensions,
                            _ => return None,
                        };
                        if dims.len() < 2 {
                            return None;
                        }
                        let b = |d: &crate::ast::types::PackedDimension| {
                            let crate::ast::types::PackedDimension::Range { left, right, .. } = d
                            else {
                                return None;
                            };
                            Some((
                                crate::elaborate::const_eval_i64_with_params(
                                    left,
                                    Some(&self.module.parameters),
                                )?,
                                crate::elaborate::const_eval_i64_with_params(
                                    right,
                                    Some(&self.module.parameters),
                                )?,
                            ))
                        };
                        let (l, r) = b(&dims[0])?;
                        let mut elem_w: u32 = 1;
                        for d in &dims[1..] {
                            let (il, ir) = b(d)?;
                            elem_w = elem_w.checked_mul(((il - ir).unsigned_abs() + 1) as u32)?;
                        }
                        Some((elem_w, l, r))
                    });
                    if let Some((elem_w, l, r)) = shape {
                        // Evaluate the call ONCE, then the index.
                        let base_val = self.eval_expr(expr);
                        if let Some(idx) = self.eval_expr(index).to_i64() {
                            if idx >= l.min(r) && idx <= l.max(r) {
                                let slot = if l >= r {
                                    (l - idx) as u32
                                } else {
                                    (idx - l) as u32
                                };
                                let n = ((l - r).unsigned_abs() + 1) as u32;
                                let off = (n - 1 - slot) * elem_w;
                                if off + elem_w <= base_val.width {
                                    return base_val
                                        .range_select((off + elem_w - 1) as usize, off as usize);
                                }
                            }
                        }
                    }
                }
                // §7.12.2: a locator method (`min`/`max`/`unique`/`find*`)
                // returns a QUEUE, so `a.max()[k]` / `(a.find with (..))[k]`
                // must index that result queue — not bit-select the scalar the
                // reduction path returns. Compute the selected indices and
                // return the k-th (for `_index` forms, the index value itself).
                if let Some((arr_name, mname, filter, iter_name)) = self.locator_call(expr) {
                    let idxs = self.locator_indices_named(
                        &arr_name,
                        &mname,
                        filter.as_ref(),
                        iter_name.as_deref(),
                    );
                    // §11.5.1: an x/z index selects no element.
                    let k = self.eval_expr(index).to_i64().unwrap_or(-1);
                    let res = if k < 0 || k as usize >= idxs.len() {
                        Value::new(32) // out-of-range read -> x
                    } else if mname.ends_with("_index") {
                        idxs.index_value(k as usize)
                    } else {
                        self.get_signal_value_by_name(&format!(
                            "{}[{}]",
                            arr_name,
                            idxs.sel(k as usize)
                        ))
                        .unwrap_or_else(|| Value::new(32))
                    };
                    self.cleanup_chained_locator_temps();
                    return res;
                }
                // §7.4.2: an element of an N-D fixed-array CLASS property —
                // `obj.m[i][j]` — resolves to its per-instance cell.
                let has_nd_props = match self.has_any_array_nd_properties.get() {
                    Some(b) => b,
                    None => {
                        let b = self.module.classes.values().any(|c| !c.array_nd_properties.is_empty());
                        self.has_any_array_nd_properties.set(Some(b));
                        b
                    }
                };
                if has_nd_props && !self.no_class_objects() {
                    if let Some(nm) = self.class_nd_elem_name(expr, index) {
                        if let Some(v) = self.get_signal_value_by_name(&nm) {
                            return v;
                        }
                    }
                }
                // Element of an unpacked ARRAY OF QUEUES: `q[i][k]` selects
                // element k of the queue `q[i]` (§7.4.5). Without this the base
                // resolves to a scalar and `[k]` becomes a bit-select.
                if let Some(qn) = self.indexed_queue_base(expr) {
                    // `$` is the last valid index of THIS queue.
                    self.dollar_bound.push(self.get_queue_size(&qn) as i64 - 1);
                    // §7.4.6: an x/z index reads the element default
                    // (the out-of-range arm below), not element 0.
                    let k = self.eval_expr(index).to_i64().unwrap_or(-1);
                    self.dollar_bound.pop();
                    // §7.10.1, §7.8.6: past the queue's size the element does
                    // not exist (a shrink leaves the old cells in the store)
                    // and reads the element type's default.
                    let default =
                        |s: &Self| s.coll_missing_elem_value(&qn).unwrap_or(Value::new(32));
                    if self
                        .live_coll_size(&qn)
                        .is_some_and(|n| k < 0 || k as u64 >= n)
                    {
                        return default(self);
                    }
                    return self
                        .get_signal_value_by_name(&format!("{}[{}]", qn, k))
                        .unwrap_or_else(|| default(self));
                }
                // §11.5.1: a select past an associative array's unpacked
                // dimensions selects into the element (`a[k][3]`).
                if self.has_any_assoc_arrays()
                    && let Some(v) = self.assoc_elem_select_read(expr, index)
                {
                    return v;
                }
                // Element of an unpacked array of ASSOCIATIVE arrays:
                // `a[i][key]` looks the key up in the assoc array `a[i]`.
                if let Some(an) = self.indexed_assoc_base(expr) {
                    return self.assoc_read_expr(&an, &an, index, ctx_width);
                }
                // Multidimensional associative-array read `m[k1][k2]...[kn]`:
                // look up the flat compound key `m[K1][K2]...[Kn]`. Mirrors
                // the write path (`multidim_assoc_elem`) so the two agree on
                // the key for every type (handle / int / signed / string).
                if let Some((base, key)) = self.multidim_assoc_elem(expr, index) {
                    if let Some((row, canon)) = key.rsplit_once('[')
                        && canon.ends_with(']')
                        && self.is_associative_array(row)
                        && let Some(v) = self.assoc_get_by_canon(row, &canon[..canon.len() - 1])
                    {
                        return v;
                    }
                    if let Some(v) = self.get_signal_value_by_name(&key) {
                        return v;
                    }
                    // §7.8.6: a missing element reads the element type's
                    // default, at the element's width.
                    return self
                        .coll_missing_elem_value(&base)
                        .unwrap_or_else(|| Value::new(ctx_width.max(1)));
                }
                // §7.4.2 element of a DYNAMIC ARRAY OF DYNAMIC ARRAYS reached
                // through a class member (`m[i][j]`, `obj.m[i][j]`): the base
                // `m[i]` is itself a dynamic array, stored flat under the
                // instance-scoped row name `<h>#m[i]`.
                let first_coll_row = self.coll_elem_expr_key(expr);
                if let Some(row) = first_coll_row.as_deref() {
                    if self.has_dynamic_array(row) {
                        // §7.4.6: an x/z index reads the element default.
                        let j = self.eval_coll_index(row, index).to_i64().unwrap_or(-1);
                        // §7.10.1: past the row's size the element does not
                        // exist; a shrink leaves the old cells in the store.
                        if self
                            .live_coll_size(row)
                            .is_some_and(|n| j < 0 || j as u64 >= n)
                        {
                            return self
                                .coll_missing_elem_value(row)
                                .unwrap_or_else(|| Value::zero(32));
                        }
                        return self
                            .get_signal_value_by_name(&format!("{}[{}]", row, j))
                            .unwrap_or_else(|| Value::zero(32));
                    }
                    // Associative element of an array-of-collections class
                    // property (`aa[0][key]`).
                    if self.is_associative_array(row) {
                        return self.assoc_read_expr(row, row, index, ctx_width);
                    }
                }
                if let Some(v) =
                    self.extra_fixed_oob_elem_read(expr, first_coll_row.as_deref(), ctx_width)
                {
                    return v;
                }
                // Ascending packed vector bit-select (`logic [0:7] pa; pa[i]`):
                // label i is the MSB end, so it reads internal bit (W-1)-i
                // (LRM §7.4.1, §11.5.1). Whole-value storage is normal.
                if let ExprKind::Ident(_h) = &expr.kind {
                    let nm = base_nm.as_deref().unwrap_or("");
                    if let Some((lo_l, hi_l)) = self.module.ascending_packed.get(nm).copied() {
                        // §11.5.1: unknown or out-of-range label reads x.
                        if let Some(i) = self.eval_expr(index).to_index() {
                            if i >= lo_l && i <= hi_l {
                                let pos = (hi_l - i) as usize;
                                return self.eval_expr(expr).range_select(pos, pos);
                            }
                        }
                        return Value::new(1);
                    }
                }
                // Nested-collection element read: `assoc_of_queue[key][i]`
                // (e.g. `instr_category[cat][i]`). The base `assoc[key]` maps to
                // a compound queue name; read its `[i]` element.
                if let Some(cn) = self.nested_index_name(expr) {
                    if self.is_associative_array(&cn) {
                        return self.assoc_read_expr(&cn, &cn, index, ctx_width);
                    }
                    // §11.5.1: an x/z index reads x.
                    let Some(i) = self.eval_coll_index(&cn, index).to_index() else {
                        return Value::new(ctx_width.max(1));
                    };
                    return self
                        .get_signal_value_by_name(&format!("{}[{}]", cn, i))
                        .unwrap_or_else(|| Value::zero(32));
                }
                // Class associative-array / queue member element read — base
                // may be a bare member (`m[k]`) or another object's (`obj.m[k]`).
                if let Some(an) = self.expr_assoc_name(expr) {
                    if self.is_associative_array(&an) {
                        return self.assoc_read_expr(&an, &an, index, ctx_width);
                    }
                    // For a queue member, `$` in the index means last-index;
                    // make its bound available (e.g. `instr_list[$]`).
                    let is_dyn = self.has_dynamic_array(&an);
                    if is_dyn {
                        self.dollar_bound
                            .push((self.get_queue_size(&an) as i64) - 1);
                    }
                    let idx_val = self.eval_expr(index);
                    if is_dyn {
                        self.dollar_bound.pop();
                    }
                    // §7.4.6: use the same numeric label as a write, even
                    // when the index expression is wider than 64 bits.
                    let Some(label) = idx_val.to_index() else {
                        if let Some(v) = self.coll_missing_elem_value(&an) {
                            return v;
                        }
                        if self.is_string_collection(&an) {
                            return Value::from_string("");
                        }
                        let ew = self.assoc_elem_width(&an).unwrap_or(ctx_width.max(1));
                        return Value::new(ew.max(1));
                    };
                    let elem_name = Self::name_with_key(&an, &label.to_string());
                    // §7.9 / §7.10.4: an element at or past a queue's or
                    // dynamic array's current SIZE does not exist. Shrinking
                    // (`delete()`, `delete(i)`, `pop_front`/`pop_back`) only
                    // moves `.size` and leaves the orphaned cells in the
                    // store, so the lookups below returned the retired
                    // element instead of falling through to the element
                    // type's default (x / 0 / null / "" as its type dictates).
                    let in_range = !is_dyn
                        || (label >= 0 && (label as u64) < self.get_queue_size(&an));
                    if in_range {
                        if let Some(ev) = self.sig_get(&elem_name) {
                            return ev.clone();
                        }
                    }
                    // A struct member queue of a FIXED array element
                    // (`fa[1].q[0]`) can have its cells in the signal table.
                    if in_range
                        && is_dyn
                        && let Some(ev) = self.table_elem_value(&elem_name)
                    {
                        return ev;
                    }
                    // §7.9.11: a `default:` the array was assigned (rides
                    // the AssociTable's evaluated_default, never a global
                    // `class_assoc_defaults` key).
                    if let Some(v) = self.assoc_default_val(&an) {
                        return v.clone();
                    }
                    // §7.8.6: a missing key reads the element type's default
                    // (x for `integer m[int]`, a signed 0 for `int`); §7.10.1:
                    // so does a queue or dynamic-array read past the end.
                    return self
                        .assoc_missing_elem_value(&an)
                        .unwrap_or_else(|| Value::zero(32));
                }
                // N-dimensional (N >= 3) unpacked array element access
                {
                    let mut cur = expr.as_ref();
                    let mut rev_idxs: Vec<&Expression> = vec![index.as_ref()];
                    while let ExprKind::Index {
                        expr: inner_e,
                        index: inner_i,
                    } = &cur.kind
                    {
                        rev_idxs.push(inner_i.as_ref());
                        cur = inner_e.as_ref();
                    }
                    if let Some(base_name) = self.multidim_root_store(cur, |s, n| s.has_array_nd(n))
                    {
                        let oob_default_val = |sim: &Self, arr_name: &str, w: u32| -> Value {
                            if let Some(v) = sim.coll_missing_elem_value(arr_name) {
                                return v;
                            }
                            let is_ts = sim.module.two_state_signals.contains(arr_name)
                                || sim.module.var_decl_types.get(arr_name).is_some_and(|dt| {
                                    super::elaborate::is_type_two_state_resolved(
                                        dt,
                                        &sim.module.typedef_types,
                                    )
                                });
                            if is_ts {
                                Value::zero(w.max(1))
                            } else {
                                Value::new(w.max(1))
                            }
                        };
                        if let Some((shape, w)) = self.array_nd_opt(&*base_name).map(|(sh, w)| (sh.to_vec(), w)) {
                            if rev_idxs.len() == shape.len() {
                                let mut name = base_name.to_string();
                                let mut valid = true;
                                for (index, &(left, right)) in rev_idxs.iter().rev().zip(&shape) {
                                    if let Some(v) = self.eval_expr(index).to_index()
                                        && (left.min(right)..=left.max(right)).contains(&v)
                                    {
                                        name.push('[');
                                        Self::push_i64(&mut name, v);
                                        name.push(']');
                                    } else {
                                        valid = false;
                                    }
                                }
                                if !valid {
                                    return oob_default_val(self, &base_name, w);
                                }
                                if let Some(eid) = self
                                    .signal_name_to_id
                                    .get(name.as_str())
                                    .copied()
                                    .or_else(|| resolve_nd_array_elem_id(name.as_str(), &self.array_nd_first_id))
                                {
                                    if is_packed_id(eid) {
                                        return self.packed.read(eid);
                                    }
                                    let mut v = self.signal_table[eid].clone();
                                    if self.signal_signed[eid] {
                                        v.is_signed = true;
                                    }
                                    return v;
                                }
                                if let Some(sv) = self.sig_get(&name) {
                                    return sv.clone();
                                }
                                return oob_default_val(self, &base_name, w);
                            }
                        } else if rev_idxs.len() >= 3 {
                            // Mixed fixed-outer + dynamic/fixed-inner (e.g., `int m23[2][][3]`).
                            let root = &base_name;
                            for split in 1..rev_idxs.len() {
                                let mut pref = root.to_string();
                                let mut oob = false;
                                for ix in rev_idxs[rev_idxs.len() - split..].iter().rev() {
                                    if split == 1
                                        && let Some((lo, hi, _)) = self.array_bounds_opt(pref.as_str())
                                    {
                                        if let Some(k) = self.eval_expr(ix).to_index()
                                            && (lo.min(hi)..=lo.max(hi)).contains(&k)
                                        {
                                            pref.push('[');
                                            Self::push_i64(&mut pref, k);
                                            pref.push(']');
                                        } else {
                                            oob = true;
                                            break;
                                        }
                                    } else if let Some(k) = self.eval_expr(ix).to_index() {
                                        pref.push('[');
                                        Self::push_i64(&mut pref, k);
                                        pref.push(']');
                                    } else {
                                        oob = true;
                                        break;
                                    }
                                }
                                if oob {
                                    let w = self.width_get(root.as_ref()).unwrap_or(32);
                                    return oob_default_val(self, root.as_ref(), w);
                                }
                                let rem = rev_idxs.len() - split;
                                if rem == 2 && let Some((rows, cols, w)) = self.array_2d_opt(pref.as_str()) {
                                    let dyn_outer = self.has_dynamic_array(pref.as_str());
                                    if dyn_outer {
                                        self.dollar_bound.push(self.get_queue_size(&pref) as i64 - 1);
                                    }
                                    let row = self.eval_expr(rev_idxs[1]).to_index();
                                    if dyn_outer {
                                        self.dollar_bound.pop();
                                    }
                                    let col = self.eval_expr(rev_idxs[0]).to_index();
                                    let row = row.filter(|&r| {
                                        if dyn_outer {
                                            r >= 0 && (r as u64) < self.get_queue_size(&pref)
                                        } else {
                                            (rows.0.min(rows.1)..=rows.0.max(rows.1)).contains(&r)
                                        }
                                    });
                                    let col = col.filter(|c| (cols.0.min(cols.1)..=cols.0.max(cols.1)).contains(c));
                                    let (Some(i), Some(j)) = (row, col) else {
                                        return oob_default_val(self, &pref, w);
                                    };
                                    let elem_name = format!("{}[{}][{}]", pref, i, j);
                                    if let Some(eid) = self.signal_name_to_id.get(elem_name.as_str()).copied() {
                                        let mut v = self.signal_table[eid].clone();
                                        if self.signal_signed[eid] {
                                            v.is_signed = true;
                                        }
                                        return v;
                                    }
                                    if let Some(sv) = self.sig_get(&elem_name) {
                                        return sv.clone();
                                    }
                                    return oob_default_val(self, &pref, w);
                                }
                                if let Some((shape, w)) = self.array_nd_opt(pref.as_str()).map(|(sh, w)| (sh.to_vec(), w))
                                    && rem == shape.len()
                                {
                                    let mut elem_name = pref.clone();
                                    let mut valid = true;
                                    for (ix, &(l, r)) in rev_idxs[..rem].iter().rev().zip(&shape) {
                                        if let Some(v) = self.eval_expr(ix).to_index()
                                            && (l.min(r)..=l.max(r)).contains(&v)
                                        {
                                            elem_name.push('[');
                                            Self::push_i64(&mut elem_name, v);
                                            elem_name.push(']');
                                        } else {
                                            valid = false;
                                        }
                                    }
                                    if !valid {
                                        return oob_default_val(self, &pref, w);
                                    }
                                    if let Some(eid) = self.signal_name_to_id.get(elem_name.as_str()).copied() {
                                        let mut v = self.signal_table[eid].clone();
                                        if self.signal_signed[eid] {
                                            v.is_signed = true;
                                        }
                                        return v;
                                    }
                                    if let Some(sv) = self.sig_get(&elem_name) {
                                        return sv.clone();
                                    }
                                    return oob_default_val(self, &pref, w);
                                }
                            }
                        }
                    }
                }
                // 2D array element access: mem[i][j]
                if let ExprKind::Index {
                    expr: inner_expr,
                    index: inner_idx,
                } = &expr.kind
                {
                    if let Some(name) =
                        self.multidim_root_store(inner_expr, |s, n| s.has_array_2d(n))
                    {
                        if let Some((rows, cols, w)) = self.array_2d_opt(&*name) {
                            // §7.10.1: in the row select of a queue of
                            // fixed-size rows (`q[$][1]`), `$` is the queue's
                            // last index.
                            let queue_rows = self.has_dynamic_array(&*name);
                            if queue_rows {
                                self.dollar_bound
                                    .push(self.get_queue_size(&name) as i64 - 1);
                            }
                            let row = self.eval_expr(inner_idx).to_index();
                            if queue_rows {
                                self.dollar_bound.pop();
                            }
                            // §7.4.6, Table 7-1: both an unknown index and
                            // an out-of-range index read the element default.
                            let col = self.eval_expr(index).to_index();
                            let row = row.filter(|&i| {
                                if queue_rows {
                                    i >= 0 && (i as u64) < self.get_queue_size(&name)
                                } else {
                                    (rows.0.min(rows.1)..=rows.0.max(rows.1)).contains(&i)
                                }
                            });
                            let (left, right) = cols;
                            let col = col.filter(|j| (left.min(right)..=left.max(right)).contains(j));
                            let oob_2d = |sim: &Self| -> Value {
                                if let Some(v) = sim.coll_missing_elem_value(&name) {
                                    return v;
                                }
                                let is_ts = sim.module.two_state_signals.contains(&*name)
                                    || sim.module.var_decl_types.get(&*name).is_some_and(|dt| {
                                        super::elaborate::is_type_two_state_resolved(
                                            dt,
                                            &sim.module.typedef_types,
                                        )
                                    });
                                if is_ts {
                                    Value::zero(w.max(1))
                                } else {
                                    Value::new(w.max(1))
                                }
                            };
                            let (Some(i), Some(j)) = (row, col) else {
                                return oob_2d(self);
                            };
                            let elem_name = format!("{}[{}][{}]", name, i, j);
                            if let Some(eid) = self
                                .signal_name_to_id
                                .get(elem_name.as_str())
                                .copied()
                                .or_else(|| resolve_nd_array_elem_id(elem_name.as_str(), &self.array_nd_first_id))
                            {
                                if is_packed_id(eid) {
                                    return self.packed.read(eid);
                                }
                                let mut v = self.signal_table[eid].clone();
                                if self.signal_signed[eid] {
                                    v.is_signed = true;
                                }
                                return v;
                            }
                            if let Some(sv) = self.sig_get(&elem_name) {
                                return sv.clone();
                            }
                            return oob_2d(self);
                        }
                    }
                }
                // §7.4.2: an element of a struct member with two or more
                // unpacked dimensions is its own leaf.
                if matches!(expr.kind, ExprKind::Index { .. })
                    && self.multidim_members != Some(false)
                {
                    if let Some(leaf) = self.struct_member_elem_leaf(expr, index) {
                        if let Some(v) = self.get_signal_value_by_name(&leaf) {
                            return v;
                        }
                    }
                }
                // Check if this is an array element access (memory[idx]) vs bit select
                // The base may be a flat/hier Ident OR a MemberAccess chain
                // (`u_h.mem[q]` from a parent scope) — mirror of the same
                // shape in assign_value.
                let idx_base_name: Option<std::borrow::Cow<str>> = match &expr.kind {
                    ExprKind::Ident(hier) => Some(self.resolve_hier_name(hier)),
                    ExprKind::MemberAccess(_bx_member_access6) => {
                        self.flat_member_name(expr).map(std::borrow::Cow::Owned)
                    }
                    _ => None,
                };
                if let Some(mut name) = idx_base_name {
                    // `ClassName.staticColl[i]` / `ClassName::staticColl[i]` —
                    // a static-collection element read reaching the Index
                    // handler as a qualified dotted name (the MemberAccess
                    // form `(ClassName).coll` that `flat_member_name` renders
                    // as `ClassName.coll`). The static collection itself is
                    // registered under the BARE collection name (module scope
                    // resolves the same `::` form to `q` via the hier collapse),
                    // so a dotted `Class.coll` never matches
                    // `dynamic_arrays`/`arrays`/`associative_arrays` here and
                    // falls through to a scalar bit-select — reading null.
                    if let Some((cls, coll)) = name.split_once('.') {
                        // §8.25: the leading segment may be a class-LOCAL
                        // TYPEDEF alias of a parameterized class (`this_type`
                        // -> `seqlib#(REQ,RSP)`), which the parser folds into
                        // a dotted member access `this_type.member`. Resolve it
                        // to the concrete per-spec class, so a STATIC-collection
                        // ELEMENT read `this_type::m[i]` keys under the per-spec
                        // cell (`seqlib#item,item::m`) that the ::-form size()
                        // and bare static writes share — NOT the literal
                        // `this_type.m` (which reads empty).
                        let real_cls = if self.module.classes.contains_key(cls) {
                            Some(cls.to_string())
                        } else {
                            self.resolve_typedef_spec(cls)
                                .map(|(b, _)| b)
                                .filter(|b| self.module.classes.contains_key(b))
                        };
                        // §8.23: a dotted `Cls.coll[i]` under a shadowing
                        // property is the property's element; only the
                        // explicit `Cls::coll[i]` (or an unshadowed name)
                        // claims the static store.
                        let idx_scoped = match &expr.kind {
                            ExprKind::Ident(h) => {
                                h.path.get(1).is_some_and(|s| s.scoped)
                            }
                            ExprKind::MemberAccess(access) => access.scoped,
                            _ => false,
                        };
                        if let Some(real_cls) = real_cls
                            && (idx_scoped || !self.enclosing_class_property_shadows(cls))
                            && self.member_is_static_coll(&real_cls, coll)
                        {
                            // Sibling-collision storage is per-DECLARING class
                            // (`ClassName::coll` — e.g. the four
                            // `uvm_cmdline_set_*` classes each declaring
                            // `static … settings[$]`); a non-colliding static
                            // collection keeps the BARE name its accessors and
                            // store use. Match `spec_static_coll_key`.
                            name = if self.static_coll_name_collides(coll) {
                                std::borrow::Cow::Owned(
                                    self.static_prop_key(&real_cls, coll)
                                        .unwrap_or_else(|| coll.to_string()),
                                )
                            } else if self.class_is_parameterized(&real_cls) {
                                // PARAMETERIZED class: elements live
                                // per-specialization via the qualified form
                                // (§8.25) — see the matching receiver rewrite
                                // in the MemberAccess handler. For a TYPEDEF
                                // alias of a parameterized class (`this_type`)
                                // resolve its specialization explicitly, since
                                // the MemberAccess pre-rewrite only fires for a
                                // plain class receiver.
                                if let Some((b, sig)) = self.resolve_typedef_spec(cls) {
                                    std::borrow::Cow::Owned(format!(
                                        "{}#{}::{}",
                                        b,
                                        self.canonicalize_spec_sig(&b, &sig),
                                        coll
                                    ))
                                } else {
                                    name
                                }
                            } else {
                                std::borrow::Cow::Owned(coll.to_string())
                            };
                        }
                    }
                    if let Some(scoped) = self.instance_assoc_member(&name) {
                        name = std::borrow::Cow::Owned(scoped);
                    }
                    // A bare name inside a SUBMODULE process resolves under
                    // the process's instance scope (name_resolve_hint), like
                    // scalar reads/writes already do. A port actual of the
                    // parent (§23.3.3) does not.
                    if !self.has_array_entry(&*name)
                        && !self.is_associative_array(&name)
                        && Self::name_root(expr) != Some(crate::ast::expr::HierRoot::Root)
                    {
                        if let Some(scoped) = self.hint_scoped(&name) {
                            if self.has_array_entry(&scoped)
                                || self.is_associative_array(&scoped)
                            {
                                name = std::borrow::Cow::Owned(scoped);
                            }
                        }
                    }
                    if (self.has_array_entry(&*name)
                        || self.has_dynamic_array(&*name)
                        || self.is_associative_array(&name)
                        || self.is_per_spec_dynamic_static(&name))
                        // §23.9 / §8.10: `str[0]` on a scalar `string str`
                        // formal or property is its character, not an
                        // element of a same-named module-level `str[$]`.
                        && !self.bare_scalar_hides_coll(expr, &name)
                    {
                        // Check if `name` is a queue/dynamic array. This
                        // handles struct-field sub-paths (`info.addr`) and
                        // class-property paths (`c.addr`) that aren't in
                        // `arrays` or `associative_arrays` but ARE in
                        // `dynamic_arrays` (registered by assignment-pattern
                        // handling on first write). Without this check, an
                        // element read like `info.addr[0]` returns X because
                        // the enum arm exits before reaching the dynamic-array
                        // signal lookup below.
                        if self.has_dynamic_array(&*name) {
                            // fall through to the element lookup below
                        }
                        // Per-spec storage key for STATIC collection properties
                        // of parameterized classes: membership stays on the
                        // bare `name` (registered globally), but element/size
                        // STORAGE must use the spec-aware key so each
                        // specialization gets its own cells (matching
                        // `eval_builtin_method`'s push_back/size).
                        let store_name = self.spec_static_coll_key(&name);
                        if self.is_associative_array(&name) {
                            return self.assoc_read_expr(&name, &store_name, index, ctx_width);
                        }
                        // Array element access: look up signal "name[idx]"
                        if self.has_dynamic_array(&*name) {
                            self.dollar_bound
                                .push((self.get_queue_size(&store_name) as i64) - 1);
                        }
                        let idx_val = self.eval_expr(index);
                        if self.has_dynamic_array(&*name) {
                            self.dollar_bound.pop();
                        }
                        return self.coll_elem_read(&name, &store_name, idx_val, ctx_width);
                    }
                }
                // String character read: `s[i]` returns the i-th character
                // (byte), `s[0]` being the leftmost. Index the actual string
                // CONTENT, not `width/8`: a string variable is stored in a
                // fixed-width container (e.g. 1024 bits), so `width/8` is the
                // container size, not the string length — indexing that read
                // the empty leading bytes and always returned 0.
                if let ExprKind::Ident(_hier) = &expr.kind {
                    let nm = base_nm.as_deref().unwrap_or("");
                    let active_cls = self
                        .this_stack
                        .last()
                        .copied()
                        .flatten()
                        .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                        .map(|i| i.class_name.as_str())
                        .or_else(|| self.class_context_stack.last().and_then(|c| c.as_deref()));
                    let is_str = _hier.path.len() == 1
                        && !self.method_local_shadows(nm)
                        && active_cls.is_some_and(|c| self.class_declares_property(c, nm));
                    if if is_str {
                        self.class_member_is_string(expr)
                    } else {
                        // The running task frame decides for its own formals: a
                        // string flag another frame left on the name is not it.
                        self.frame_name_is_string(nm)
                    } {
                        let base = self.eval_expr(expr);
                        let idx_val = self.eval_expr(index);
                        return Self::sv_index_read(&base, &idx_val);
                    }
                }
                // Nested packed multi-D select (`a[i][j]` on
                // `reg [1:0][15:0][7:0] a;`) — resolve the whole index chain
                // against the signal's full packed dims, normalizing indices
                // for ascending / non-zero-based / negative ranges (§7.4.1).
                if let Some((base, lo_opt, w)) = self.packed_nested_select(expr, index) {
                    // §13.5, §6.21: a formal or local of the running frame
                    // shadows a design signal of its name (an `initial`
                    // block's static `a` beside a function's `a`, #650).
                    let frame_v = self.frame_get(&base).cloned();
                    if let Some(base_v) = frame_v.or_else(|| self.get_signal_value_by_name(&base)) {
                        return match lo_opt {
                            Some(lo) => base_v.range_select(lo + w as usize - 1, lo),
                            None => {
                                if self.packed_array_two_state(&base) {
                                    Value::zero(w)
                                } else {
                                    Value::new(w)
                                }
                            }
                        };
                    }
                }
                // §13.4.1, §7.4.1: an element of a packed-array member of a
                // call result (`mk().f0[i]`, `set(a).f0[i][j][k]`). The
                // name-keyed shapes below know no call value, so each index
                // was a bit select of the member.
                let indexed_struct_member = {
                    let mut base = &**expr;
                    while let ExprKind::Index { expr, .. } = &base.kind {
                        base = expr;
                    }
                    matches!(&base.kind, ExprKind::MemberAccess(__z) if matches!(&__z.expr.kind, ExprKind::Index { .. }))
                };
                if (Self::chain_has_call_base(expr) || indexed_struct_member)
                    && let Some(v) = self.call_member_elem_select(expr, index)
                {
                    return v;
                }
                // §7.4.1: MULTI-LEVEL packed element select — `x[i][j]` on
                // `T [0:0][1:0] x;` peels the whole index chain against the
                // DECLARED packed dims. The single-level arm below knows only
                // one element width, so the second level degraded to a BIT
                // select of the first slice ($bits(x[0][0]) read 1 and every
                // nested-element read returned one bit).
                {
                    let mut rev_idx_exprs: Vec<&Expression> = vec![index];
                    let mut cur: &Expression = expr;
                    while let ExprKind::Index { expr: b, index: i2 } = &cur.kind {
                        rev_idx_exprs.push(i2);
                        cur = b;
                    }
                    if rev_idx_exprs.len() >= 2 {
                        if let ExprKind::Ident(h) = &cur.kind {
                            let nm = self.resolve_hier_name(h);
                            if let Some(dims) = self.module.packed_full_dims.get(&*nm).cloned() {
                                if dims.len() >= rev_idx_exprs.len() {
                                    let base_v = self.eval_expr(cur);
                                    let total = base_v.width as u64;
                                    let mut w = total;
                                    let mut lsb: i64 = 0;
                                    let mut oob = false;
                                    let mut xz = false;
                                    for (k, ie) in rev_idx_exprs.iter().rev().enumerate() {
                                        let (dl, dr) = dims[k];
                                        let count = (dl - dr).unsigned_abs() + 1;
                                        if count == 0 || w % count != 0 {
                                            oob = true;
                                            break;
                                        }
                                        w /= count;
                                        let iv = self.eval_expr(ie);
                                        if iv.has_xz() {
                                            xz = true;
                                            break;
                                        }
                                        let i = iv.to_i64().unwrap_or(i64::MIN);
                                        let lo_b = dl.min(dr);
                                        let off = i - lo_b;
                                        if off < 0 || off as u64 >= count {
                                            oob = true;
                                            break;
                                        }
                                        let slot = if dl >= dr {
                                            off
                                        } else {
                                            (count as i64 - 1) - off
                                        };
                                        lsb += slot * w as i64;
                                    }
                                    if xz || oob {
                                        // §11.5.1: x/z or out-of-range index
                                        // reads all-x at the element width.
                                        // A TWO-STATE (bit/int) packed array
                                        // cannot hold x: relativize to a known
                                        // zero element (reference simulators).
                                        return if self.packed_array_two_state(&*nm) {
                                            Value::zero(w.max(1) as u32)
                                        } else {
                                            Value::new(w.max(1) as u32)
                                        };
                                    }
                                    return base_v
                                        .range_select((lsb as u64 + w - 1) as usize, lsb as usize);
                                }
                            }
                        }
                    }
                }
                // Packed multi-D signal element select (LRM §7.4.1): for
                // `logic [3:0][7:0] w;`, `w[i]` selects the i-th 8-bit slice
                // rather than the i-th bit. Triggered when the signal's name
                // (or `obj.field`) is in `packed_signal_elem_widths`.
                {
                    // Build candidate base names. For `obj.field[i]` the
                    // expression may parse as either MemberAccess or as a
                    // multi-segment Ident; try both forms.
                    let mut candidates: Vec<String> = Vec::new();
                    match &expr.kind {
                        ExprKind::Ident(h) => {
                            candidates.push(self.resolve_hier_name(h).into_owned());
                            if h.path.len() >= 2 {
                                let dotted: String = h
                                    .path
                                    .iter()
                                    .map(|s| s.name.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(".");
                                candidates.push(dotted);
                            }
                        }
                        ExprKind::MemberAccess(bx_member_access7) => {let (e, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                            if let ExprKind::Ident(h) = &e.kind {
                                candidates.push(format!(
                                    "{}.{}",
                                    self.resolve_hier_name(h),
                                    member.name
                                ));
                            }
                            // `arr[i].field[j]` — the receiver is an ELEMENT of
                            // an unpacked array of structs, so the base parses
                            // as MemberAccess over an Index and neither arm
                            // above fires. Try the flattened element name
                            // (`arr[2].wdata`, the concrete signal) and the
                            // DECLARATION-keyed form with the element index
                            // stripped (`arr.wdata`) — the field's element
                            // width is the same for every element. Without
                            // these the select degraded to a 1-BIT read, so a
                            // reference model comparing `ref[i].wdata[j]`
                            // against a 64-bit lane checked one bit of it.
                            if let Some(flat) = self.flat_member_name(expr) {
                                if let (Some(bl), Some(br)) = (flat.find('['), flat.find(']')) {
                                    if bl < br {
                                        candidates.push(format!(
                                            "{}{}",
                                            &flat[..bl],
                                            &flat[br + 1..]
                                        ));
                                    }
                                }
                                candidates.push(flat);
                            }
                        }
                        _ => {}
                    };
                    // A hierarchical path through a PORT (`dut.result.member`)
                    // names the formal, but the port collapsed onto the
                    // parent's signal, so the width map is keyed by THAT
                    // (`r.member`). Rewrite the base through `port_aliases`.
                    // Without it the select degraded to a 1-BIT read, so a
                    // structural check comparing `dut.result.field[i]` against
                    // a 16-bit lane compared a single bit and always failed.
                    {
                        let mut aliased: Vec<String> = Vec::new();
                        for c in &candidates {
                            if let Some(dot) = c.rfind('.') {
                                let (base, member) = (&c[..dot], &c[dot..]);
                                if let Some(parent) = self.module.port_aliases.get(base) {
                                    aliased.push(format!("{}{}", parent, member));
                                }
                            }
                        }
                        candidates.extend(aliased);
                    }
                    if let Some((matched_key, &elem_w)) = candidates
                        .iter()
                        .find_map(|n| self.module.packed_signal_elem_widths.get_key_value(n))
                    {
                        let matched_key = matched_key.clone();
                        let idx = self.eval_expr(index).to_u64().unwrap_or(0) as usize;
                        // For `pp.words[i]`, the base eval reads the WHOLE
                        // struct, so we slice at struct-field-offset +
                        // i*elem_w. Detect 2-segment Ident form and route
                        // through packed_struct_fields.
                        if let ExprKind::Ident(h) = &expr.kind
                        && self.frame_bound_bare_name(h).is_none()
                    {
                            if h.path.len() == 2 {
                                let struct_var = h.path[0].name.name.as_str();
                                let field_name = h.path[1].name.name.as_str();
                                if let Some((field_off, _field_w)) = self
                                    .module
                                    .packed_struct_fields
                                    .get(struct_var)
                                    .and_then(|fs| {
                                        fs.iter()
                                            .find(|(m, _, _)| m == field_name)
                                            .map(|&(_, o, w)| (o, w))
                                    })
                                {
                                    if let Some(struct_v) =
                                        self.get_signal_value_by_name(struct_var)
                                    {
                                        let lo = (field_off as usize) + idx * (elem_w as usize);
                                        let hi = lo + (elem_w as usize) - 1;
                                        return struct_v.range_select(hi, lo);
                                    }
                                }
                            }
                        }
                        let base_v = self.eval_expr(expr);
                        let Some(lo) = self.packed_elem_lsb(&matched_key, idx as i64, elem_w)
                        else {
                            if self.packed_array_two_state(&matched_key) {
                                return Value::zero(elem_w);
                            }
                            return Value::new(elem_w);
                        };
                        let hi = lo + (elem_w as usize) - 1;
                        return base_v.range_select(hi, lo);
                    }
                }
                if let Some(((left, right), width, two_state)) =
                    self.struct_member_packed_element(expr)
                {
                    let base = self.eval_expr(expr);
                    let index = self.eval_expr(index).to_index();
                    if let Some(index) = index.filter(|i| (left.min(right)..=left.max(right)).contains(i))
                        && let Some(lo) = usize::try_from(index.abs_diff(right)).ok()
                            .and_then(|i| i.checked_mul(width as usize))
                        && let Some(hi) = lo.checked_add(width as usize - 1)
                    {
                        return base.range_select(hi, lo);
                    }
                    return if two_state { Value::zero(width) } else { Value::new(width) };
                }
                // §6.16.3 `str[i]` is a CHARACTER select, not a bit select.
                // That works for a plain `string` variable, whose name is in
                // `string_signals` — but an ELEMENT of a string collection
                // (`q[0][3]`, `arr[i][0]`) has an Index base, so it missed the
                // name-keyed check and fell through to a 1-bit select, reading
                // empty even though `len()` reported the right length.
                if matches!(
                    expr.kind,
                    ExprKind::Index { .. } | ExprKind::MemberAccess(_)
                ) {
                    if let Some(fname) = self.flat_member_name(expr) {
                        if self.is_string_collection(&fname) {
                            let base = self.eval_expr(expr);
                            let idx_val = self.eval_expr(index);
                            return Self::sv_index_read(&base, &idx_val);
                        }
                    }
                    if self.string_array_elem_receiver(expr) {
                        let base = self.eval_expr(expr);
                        let idx_val = self.eval_expr(index);
                        return Self::sv_index_read(&base, &idx_val);
                    }
                }
                // `s.arr[i]` READ where `arr` is an UNPACKED ARRAY MEMBER of
                // an unpacked struct — mirror of the write arm in
                // `assign_value`. The elements are individual signals and the
                // base is not a signal, so this otherwise bit-selected a
                // phantom scalar and always read x.
                {
                    // `s.arr[i]` where `s` may itself be an element
                    // (`q[0].arr[i]`), so the base is a MemberAccess over an
                    // Index rather than a plain Ident.
                    let base = match &expr.kind {
                        ExprKind::Ident(h) => Some(self.resolve_hier_name(h)),
                        ExprKind::MemberAccess(_bx_member_access8) => {
                            self.flat_member_name(expr).map(std::borrow::Cow::Owned)
                        }
                        _ => None,
                    };
                    if let Some(base) = base {
                        if !self.signal_name_to_id.contains_key(base.as_ref())
                            && !self.sig_contains_key(&*base)
                        {
                            // §11.5.1: an x/z index reads an all-x element,
                            // sized from the array's element width.
                            let Some(i) = self.eval_expr(index).to_index() else {
                                // A qualified packed vector also reaches this fallback.
                                if (self.array_bounds_opt(&base).is_some() || self.is_associative_array(&base))
                                    && let Some(v) = self.coll_missing_elem_value(base.as_ref())
                                {
                                    return v;
                                }
                                let ew = self.array_bounds_opt(base.as_ref())
                                    .map(|a| a.2)
                                    .or_else(|| self.assoc_elem_width(base.as_ref()))
                                    .unwrap_or(ctx_width.max(1));
                                return Value::new(ew.max(1));
                            };
                            let elem = Self::name_with_index(&base, i);
                            if let Some(v) = self.get_signal_value_by_name(&elem) {
                                return v;
                            }
                            if let Some(elem) = self.class_coll_elem_leaf(&base, i) {
                                if let Some(v) = self.get_signal_value_by_name(&elem) {
                                    return v;
                                }
                            }
                            // §7.4.6: a declared array with no such element
                            // is an out-of-range read of the element
                            // type's default (Table 7-1; the bit-select
                            // fallback below made it a 1-bit x that a
                            // store zero-extended).
                            // A qualified packed vector also reaches this fallback.
                            if (self.array_bounds_opt(&base).is_some() || self.is_associative_array(&base))
                                && let Some(v) = self.coll_missing_elem_value(base.as_ref())
                            {
                                return v;
                            }
                            if let Some(ew) = self.array_bounds_opt(base.as_ref()).map(|a| a.2) {
                                return Value::new(ew.max(1));
                            }
                        }
                    }
                }
                // Fall back to bit select
                if let Some((dl, dr)) = self.class_prop_select_dim(expr) {
                    return match self.eval_expr(index).to_index() {
                        Some(i) if i >= dl.min(dr) && i <= dl.max(dr) => {
                            let physical = if dl < dr { dr - i } else { i - dr };
                            self.eval_expr(expr).bit_select(physical as usize)
                        }
                        _ => Value::new(1),
                    };
                }
                if let ExprKind::Ident(h) = &expr.kind
                    && self.frame_bound_bare_name(h).is_none()
                {
                    let nm = self.resolve_hier_name(h);
                    if let Some(dims) = self.module.packed_full_dims.get(&*nm) {
                        if let Some(&(dl, dr)) = dims.first() {
                            let lo_b = dl.min(dr);
                            if lo_b != 0 {
                                // §11.5.1: below the declared low bound (or an
                                // x/z index) reads x for a 4-state type, 0 for a
                                // 2-state one (issue #2028 #1).
                                let ts = self.module.two_state_signals.contains(&*nm);
                                return match self.eval_expr(index).to_index() {
                                    Some(i) if i >= lo_b => {
                                        self.eval_expr(expr).bit_select((i - lo_b) as usize)
                                    }
                                    _ if ts => Value::zero(1),
                                    _ => Value::new(1),
                                };
                            }
                        }
                    }
                }
                // §11.5.1: a bit-select into a 2-state vector out of the
                // declared range reads 0 (issue #2028 #1); a 4-state one reads
                // x. `Value::bit_select` only knows the runtime value (which
                // for an all-defined `bit` is indistinguishable from an
                // all-defined `logic`), so the declared 2-state-ness has to be
                // supplied here, from the elaborated `two_state_signals`.
                let base_two_state = self
                    .module
                    .two_state_signals
                    .contains(base_nm.as_deref().unwrap_or(""));
                match self.eval_expr(index).to_index() {
                    Some(i) if i >= 0 => {
                        let base = self.eval_expr(expr);
                        if base_two_state && (i as u64) >= base.width as u64 {
                            Value::zero(1)
                        } else {
                            base.bit_select(i as usize)
                        }
                    }
                    _ => {
                        if base_two_state {
                            Value::zero(1)
                        } else {
                            Value::new(1)
                        }
                    }
                }
            }
            ExprKind::RangeSelect(bx_range_select6) => {let (expr, left, right, kind) = (&bx_range_select6.expr, &bx_range_select6.left, &bx_range_select6.right, &bx_range_select6.kind);
                // §7.4.1/§11.5.1: a part of a vector the call frame holds.
                if !self.local_stack.is_empty()
                    && let Some(v) =
                        self.frame_vector_select_read(expr, Some(*kind), left, Some(right))
                {
                    return v;
                }
                // §11.5.1: a part-select into a multi-dimensional packed
                // associative array element selects whole packed elements.
                if self.has_any_assoc_arrays()
                    && matches!(expr.kind, ExprKind::Index { .. })
                    && let Some(v) = self.assoc_elem_range_read(expr, left, right, *kind)
                {
                    return v;
                }
                // A module-level plain name is never a class property.
                let plain = matches!(&expr.kind, ExprKind::Ident(h) if h.path.len() == 1);
                if (!plain || !self.this_stack.is_empty())
                    && let Some(v) = self.class_packed_part_select(expr, *kind, left, right)
                {
                    return v;
                }
                // §14.13 (#1850): packed part-select of a clocking-block input
                // (`cb.pc[1:0]`, `cb.pc[1][7:0]`, `cb.asc[0:3]`).
                if !self.clocking_meta.is_empty()
                    && let Some(v) = self.clocking_packed_range_read(expr, *kind, left, right)
                {
                    return v;
                }
                // Unpacked array slice: concatenate elements (not a frame local).
                if let ExprKind::Ident(hier) = &expr.kind
                    && self.frame_bound_bare_name(hier).is_none()
                {
                    let name = self.resolve_hier_name(hier);
                    if let Some((arr_lo, arr_hi, elem_w)) = self.array_bounds_opt(&*name) {
                        let is_dyn = self.has_dynamic_array(&*name);
                        let upper_bound: i64 = if is_dyn {
                            (self.get_queue_size(&name) as i64) - 1
                        } else {
                            arr_hi
                        };
                        self.dollar_bound.push(upper_bound);
                        let l = self.eval_expr(left).to_i64().unwrap_or(0);
                        let r = self.eval_expr(right).to_i64().unwrap_or(0);
                        self.dollar_bound.pop();
                        // §7.10.1: `q[a:b]` with a > b is the EMPTY queue
                        // (`q[3:1]`, and `q[n:$]` on n elements) — not the
                        // swapped range.
                        if is_dyn && matches!(kind, RangeKind::Constant) && l > r {
                            return Value::zero(0);
                        }
                        let (lo, hi) = match kind {
                            RangeKind::Constant => (l.min(r), l.max(r)),
                            RangeKind::IndexedUp => (l, l + r - 1),
                            RangeKind::IndexedDown => (l - r + 1, l),
                        };
                        if hi < lo {
                            return Value::zero(0);
                        }
                        let lo = lo.max(arr_lo);
                        let hi = hi.min(if is_dyn { upper_bound } else { arr_hi });
                        if hi < lo {
                            return Value::zero(0);
                        }
                        let count = (hi - lo + 1) as usize;
                        let total_w = count as u32 * elem_w;
                        let mut acc = Value::zero(total_w);
                        for i in 0..count {
                            let idx = lo + i as i64;
                            if idx < arr_lo || idx > arr_hi {
                                continue;
                            }
                            let elem_name = format!("{}[{}]", name, idx);
                            let v = self
                                .get_signal_value_by_name(&elem_name)
                                .unwrap_or(Value::zero(elem_w));
                            for b in 0..elem_w as usize {
                                acc.set_bit(i * elem_w as usize + b, v.get_bit(b));
                            }
                        }
                        return acc;
                    }
                }
                // Packed multi-D ELEMENT range select (LRM §7.4.1): for
                // `logic [1:0][63:0] pv;` or a packed array of a struct typedef
                // (`bundle_t [1:0] arr;`), a constant `arr[1:0]` selects BOTH
                // elements — 2×elem_w bits — not bits 1..0. This mirrors the
                // single-element select above; without it a port actual written
                // as `.p(arr[1:0])` carried 2 bits into a 256-bit port.
                {
                    if let ExprKind::Ident(h) = &expr.kind
                        && self.frame_bound_bare_name(h).is_none_or(|n| self.frame_packed_array(n))
                    {
                        let nm = self.resolve_hier_name(h);
                        if let Some(&elem_w) = self
                            .module
                            .packed_signal_elem_widths
                            .get(&*nm)
                            .filter(|&&w| w > 1)
                        {
                            let li = self.eval_expr(left).to_i64().unwrap_or(0);
                            let ri = self.eval_expr(right).to_i64().unwrap_or(0);
                            // Label bounds per select kind; `[i +: c]` covers
                            // elements i..i+c-1, `[i -: c]` covers i-c+1..i
                            // (§7.4.1 + §11.5.1 element semantics).
                            let (l, r): (i64, i64) = match kind {
                                RangeKind::Constant => (li, ri),
                                RangeKind::IndexedUp => (li, li + ri - 1),
                                RangeKind::IndexedDown => (li, li - (ri - 1)),
                            };
                            // LSB offset of a labeled element under the DECLARED
                            // outer range: `[N-1:0]` reduces to idx*elem_w, an
                            // ascending `[0:1]` reverses slot order.
                            let dim = self
                                .module
                                .packed_full_dims
                                .get(&*nm)
                                .and_then(|d| d.first())
                                .copied();
                            let lsb_of = |idx: i64| -> i64 {
                                match dim {
                                    None => idx * elem_w as i64,
                                    Some((dl, dr)) => {
                                        let (lo_b, hi_b) = (dl.min(dr), dl.max(dr));
                                        let count = hi_b - lo_b + 1;
                                        let off = idx - lo_b;
                                        let slot = if dl >= dr { off } else { count - 1 - off };
                                        slot * elem_w as i64
                                    }
                                }
                            };
                            let lsb_l = lsb_of(l);
                            let lsb_r = lsb_of(r);
                            let lo = lsb_l.min(lsb_r);
                            let hi = lsb_l.max(lsb_r) + elem_w as i64 - 1;
                            let base_v = self.eval_expr(expr);
                            return oob_range_select(&base_v, hi, lo);
                        }
                    }
                }
                // Ascending packed vector part-select (`logic [0:7] pa; pa[0:3]`):
                // labels index from the MSB end, so map [a:b] to internal
                // [(W-1)-a : (W-1)-b] (LRM §7.4.1, §11.5.1).
                if let ExprKind::Ident(h) = &expr.kind
                    && self.frame_bound_bare_name(h).is_none()
                {
                    let nm = self.resolve_hier_name(h);
                    if let Some((_, hi_l)) = self.module.ascending_packed.get(&*nm).copied() {
                        // Label p is physical bit `high - p`. Every position
                        // outside the declared range reads x (§11.5.1), which
                        // `range_select_signed` does per bit; an x/z bound
                        // makes the whole select x.
                        let base = self.eval_expr(expr);
                        let (av, bv) = (self.eval_expr(left), self.eval_expr(right));
                        let (Some(a), Some(b)) = (av.to_index(), bv.to_index()) else {
                            let n = match kind {
                                RangeKind::Constant => 1,
                                _ => bv.to_u64().unwrap_or(1).max(1),
                            };
                            return Value::new(n as u32);
                        };
                        let (hi, lo) = match kind {
                            RangeKind::Constant => (hi_l - a.min(b), hi_l - a.max(b)),
                            RangeKind::IndexedUp => (hi_l - a, hi_l - a - (b - 1)),
                            RangeKind::IndexedDown => (hi_l - a + (b - 1), hi_l - a),
                        };
                        return oob_range_select(&base, hi, lo);
                        #[allow(unreachable_code)]
                        {
                            // §11.5.1: the INDEXED forms need the same mapping. Only
                            // the constant form was remapped, so `av[4 +: 4]` on a
                            // `logic [0:15]` read the bits a DESCENDING vector would
                            // have — the labels run from the MSB end, and a bit
                            // select on the same vector already honoured that, so
                            // the two disagreed about what `av[4]` meant.
                        }
                    }
                }
                let base = self.eval_expr(expr);
                // §11.5.1: a part-select bound may be NEGATIVE — those bits read
                // x, they are not dropped. Reading the bounds through `to_u64`
                // turned a negative base into a huge unsigned index, so
                // `w[-4 +: 8]` computed `l + r - 1` on 0xFFFF_FFFC and panicked
                // in the shift rather than returning `fx`. `to_i64` only
                // sign-extends a value whose type IS signed, so an ordinary
                // unsigned index is unaffected.
                //
                // Offset a part-select's bit indices by the declared lower
                // bound of a PLAIN packed vector (`logic [7:4] v; v[6:5]` ->
                // storage bits [2:1]), mirroring the WRITE path. In
                // `[base +: W]` / `[base -: W]` the right operand is a WIDTH,
                // not an index, so it is not shifted — only the constant
                // `[msb:lsb]` form has two indices (LRM §7.4.1 / §11.5.1).
                let (li_v, ri_v) = (self.eval_expr(left), self.eval_expr(right));
                let (Some(mut li), Some(mut ri)) = (li_v.to_index(), ri_v.to_index()) else {
                    // §11.5.1: an x/z bound selects nothing: the whole
                    // select reads x at the select's width.
                    let n = match kind {
                        RangeKind::Constant => 1,
                        _ => ri_v.to_u64().unwrap_or(1).max(1),
                    };
                    return Value::new(n as u32);
                };
                // Plain packed vector: the declared lower bound offsets the
                // labels (`logic [7:4] v; v[6:5]` → storage bits [2:1]),
                // mirroring the WRITE path. Ascending plain vectors were
                // intercepted by the ascending arm above.
                let plain_dim: Option<(i64, i64)> = match &expr.kind {
                    ExprKind::Ident(h) if self.frame_bound_bare_name(h).is_none() => {
                        let nm = self.resolve_hier_name(h);
                        self.module
                            .packed_full_dims
                            .get(&*nm)
                            .and_then(|d| d.first())
                            .copied()
                    }
                    _ => None,
                }
                .or_else(|| self.class_prop_select_dim(expr));
                if let Some((dl, dr)) = plain_dim.filter(|&(l, r)| l >= r) {
                    let _ = dl;
                    if dr != 0 {
                        li -= dr;
                        if matches!(kind, RangeKind::Constant) {
                            ri -= dr;
                        }
                    }
                } else if let Some((dl, dr)) = plain_dim.or_else(|| self.select_base_elem_dim(expr))
                {
                    // ELEMENT of an unpacked array/queue/assoc (or a packed
                    // element): `logic [31:8] q[$]; q[0][31:8]` selects the
                    // whole element (this read xxabcd — bits 23:8 plus
                    // out-of-range x — before). Descending offsets the labels
                    // by the low bound; an ASCENDING dim mirrors them
                    // (physical = right - label), handled by a direct select
                    // since the shared tail below is descending-only.
                    if dl < dr {
                        let phys_hi: i64;
                        let phys_lo: i64;
                        match kind {
                            RangeKind::Constant => {
                                phys_hi = dr - li.min(ri);
                                phys_lo = dr - li.max(ri);
                            }
                            RangeKind::IndexedUp => {
                                phys_hi = dr - li;
                                phys_lo = dr - li - (ri - 1);
                            }
                            RangeKind::IndexedDown => {
                                phys_hi = dr - li + (ri - 1);
                                phys_lo = dr - li;
                            }
                        }
                        return oob_range_select(&base, phys_hi, phys_lo);
                    }
                    let lo_b = dr.min(dl);
                    if lo_b != 0 {
                        li -= lo_b;
                        if matches!(kind, RangeKind::Constant) {
                            ri -= lo_b;
                        }
                    }
                }
                let l = li.max(0) as usize;
                let r = ri.max(0) as usize;

                match kind {
                    RangeKind::Constant => {
                        let _ = (l, r);
                        oob_range_select(&base, li.max(ri), li.min(ri))
                    }
                    RangeKind::IndexedUp => oob_range_select(&base, li + ri - 1, li),
                    RangeKind::IndexedDown => {
                        // §11.5.1: `[l -: r]` selects r bits down from l. When
                        // `l < r-1` the low bound is negative — those bits read
                        // x, and saturating to 0 would drop them AND shrink the
                        // width. Use the signed-bound select in that case.
                        let lo_signed = li - (ri - 1);
                        oob_range_select(&base, li, lo_signed)
                    }
                }
            }
            // §12.6 `e matches p` used as a plain boolean.
            ExprKind::Matches { expr, pattern } => {
                let mut binds: Vec<(String, Value)> = Vec::new();
                let ok = self.match_pattern(expr, pattern, &mut binds);
                if ok { Value::ones(1) } else { Value::zero(1) }
            }
            ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                // §11.4.13: the operands are compared like `==`, at the width
                // of ALL of them, so `(a8 + 8'd1) inside {256}` adds at 32
                // bits (256), not at the 8 bits of `a8`.
                let jw = self.inside_joint_width(expr, ranges);
                let val = match jw {
                    Some(w) => {
                        let v = self.eval_expr_ctx(expr, w);
                        if v.is_fill { v.resize(w) } else { v }
                    }
                    None => self.eval_expr(expr),
                };
                let item = |me: &mut Self, e: &Expression| match jw {
                    Some(w) => {
                        let v = me.eval_expr_ctx(e, w);
                        if v.is_fill { v.resize(w) } else { v }
                    }
                    None => me.eval_expr(e),
                };
                // §11.4.13 (#1866): each member comparison yields 1 (match),
                // 0 (definite mismatch), or x (ambiguous x/z in LHS or range
                // bound). Return 1 immediately on any match; otherwise return
                // x if any comparison was x, else 0.
                let mut saw_x = false;
                for r in ranges {
                    match &r.kind {
                        ExprKind::Range(lo, hi) => {
                            // §11.4.13: `$` bound = type extreme; an empty
                            // range (`lo > hi`) never matches (gives 0).
                            let lo_v = (!matches!(lo.kind, ExprKind::Dollar))
                                .then(|| item(self, lo));
                            let hi_v = (!matches!(hi.kind, ExprKind::Dollar))
                                .then(|| item(self, hi));
                            if let (Some(lv), Some(hv)) = (&lo_v, &hi_v) {
                                // §11.4.13 / §11.8.1: compare bounds using the
                                // same signedness as the range comparisons
                                // (`val >= lo && val <= hi`) — if any operand
                                // is unsigned, the empty-range check is
                                // unsigned too.
                                let empty = if !val.is_real
                                    && !lv.is_real
                                    && !hv.is_real
                                    && (!val.is_signed || !lv.is_signed || !hv.is_signed)
                                {
                                    let mut lu = lv.clone();
                                    let mut hu = hv.clone();
                                    lu.is_signed = false;
                                    hu.is_signed = false;
                                    lu.greater_than(&hu).is_true()
                                } else {
                                    lv.greater_than(hv).is_true()
                                };
                                if empty {
                                    continue;
                                }
                            }
                            let lo_cmp = lo_v
                                .as_ref()
                                .map_or_else(|| Value::from_u64(1, 1), |lv| val.greater_equal(lv));
                            let hi_cmp = hi_v
                                .as_ref()
                                .map_or_else(|| Value::from_u64(1, 1), |hv| val.less_equal(hv));
                            let cmp = lo_cmp.logic_and(&hi_cmp);
                            if cmp.is_true() {
                                return Value::from_u64(1, 1);
                            }
                            if cmp.has_xz() {
                                saw_x = true;
                            }
                        }
                        _ => {
                            // A queue/array operand means set membership: the
                            // value matches any element (e.g. `group inside
                            // {supported_isa}`). Scalars compare directly.
                            if let Some(vals) = self.inside_operand_values(r) {
                                for ev in vals {
                                    let cmp = Self::inside_values_equal(&val, &ev);
                                    if cmp.is_true() {
                                        return Value::from_u64(1, 1);
                                    }
                                    if cmp.has_xz() {
                                        saw_x = true;
                                    }
                                }
                                continue;
                            }
                            // §8.3.2/§6.20.2 (issue #388): a class-scope ARRAY
                            // constant operand (`v inside {pkg::Cls::T}`,
                            // `{Cls::T}` from a foreign class, bare `{T}` in
                            // a method of the declaring class) is set
                            // membership over its elements, like any other
                            // array operand — the whole-array reference has
                            // no scalar value, so the direct compare below
                            // matched against a zero.
                            if let Some(c) = self.resolve_class_scope_array_const(r) {
                                for i in c.lo..=c.hi {
                                    if let Some(ev) = self.class_scope_array_const_elem(&c, i) {
                                        let cmp = Self::inside_values_equal(&val, &ev);
                                        if cmp.is_true() {
                                            return Value::from_u64(1, 1);
                                        }
                                        if cmp.has_xz() {
                                            saw_x = true;
                                        }
                                    }
                                }
                                continue;
                            }
                            // §11.4.13: real pairs use `==`; integral pairs
                            // use `==?`, with x/z in the item as don't-cares.
                            let ev = item(self, r);
                            let cmp = Self::inside_values_equal(&val, &ev);
                            if cmp.is_true() {
                                return Value::from_u64(1, 1);
                            }
                            if cmp.has_xz() {
                                saw_x = true;
                            }
                        }
                    }
                }
                if saw_x {
                    Value::new(1)
                } else {
                    Value::zero(1)
                }
            }
            ExprKind::Range(lo, hi) => {
                // Standalone range shouldn't really happen except inside Inside, but handle it
                let l = self.eval_expr(lo);
                let h = self.eval_expr(hi);
                l.concat_with(&h) // Dummy representation
            }
            ExprKind::Paren(inner) => self.eval_expr_typed(inner, ctx_width, unsigned_context),
            // §8.10 (Syntax 8-2, footnote 23): the parentheseless `new
            // src` shallow-copy constructor. `<expr>` evaluates to an object
            // handle; a fresh object copies the source's fields (deep
            // cloning of instance-scoped collections per §8.13).
            ExprKind::ShallowCopy { source } => {
                let src_v = self.eval_expr(source);
                let src_h = src_v.to_u64().unwrap_or(0) as usize;
                if src_h != 0 && matches!(self.heap.get(src_h), Some(Some(_))) {
                    self.copy_construct(src_h)
                } else {
                    Value::zero(32)
                }
            }
            ExprKind::AssignExpr { lvalue, rvalue } => {
                // §11.4.1: an lvalue index with a side effect (`x[i++] = v`,
                // `x[i++] += 2`) is evaluated exactly ONCE. `assign_value`
                // re-evaluates it in several candidate branches, so fold it to
                // the literal of its value first. A compound assign was
                // desugared by the parser into `x[i++] = x[i++] + 2` with a
                // CLONED lvalue (same span) on the RHS — point that clone at
                // the same folded index so the increment still happens once.
                let (own_lhs, own_rhs);
                let (lvalue_ref, rvalue_ref): (&Expression, &Expression) =
                    if Self::lvalue_has_incdec_index(lvalue) {
                        match self.rewrite_lvalue_index_side_effects(lvalue) {
                            Some(nl) => {
                                let nr = match &rvalue.kind {
                                    ExprKind::Binary { op, left, right }
                                        if left.span == lvalue.span
                                            && std::mem::discriminant(&left.kind)
                                                == std::mem::discriminant(&lvalue.kind) =>
                                    {
                                        Expression::new(
                                            ExprKind::Binary {
                                                op: *op,
                                                left: Box::new(nl.clone()),
                                                right: right.clone(),
                                            },
                                            rvalue.span,
                                        )
                                    }
                                    _ => (**rvalue).clone(),
                                };
                                own_lhs = nl;
                                own_rhs = nr;
                                (&own_lhs, &own_rhs)
                            }
                            None => (lvalue, rvalue),
                        }
                    } else {
                        (lvalue, rvalue)
                    };
                // §10.4.1: the assignment expression's value is the value
                // assigned to the LHS, evaluated in the LHS's width context and
                // truncated to it (`y = (b = 8'hAB)` with a 4-bit `b` is 4'hB).
                let lpw = self.infer_lhs_width(lvalue_ref);
                let w = if lpw == 0 { 32 } else { lpw };
                let v = self.eval_expr_ctx(rvalue_ref, w);
                let _ = self.assign_value(lvalue_ref, &v);
                // §10.4.1: the assignment expression's value is the value
                // ASSIGNED to the LHS — i.e. the LHS after the assignment's
                // own coercions (2-state X/Z drop, real<->int rounding,
                // width truncation, signedness). Re-reading the assigned
                // location captures all of those, so `(b = 8'h5x)` on a
                // 2-state `bit` yields 0x50, `(i = 2.7)` on an `int` yields
                // the rounded 3 not the real 2.7, and `(u = -1)` on an
                // unsigned 8-bit `u` yields unsigned 0xff (255) so
                // `(u = -1) < 0` is 0. Restricted to a bare ident so no
                // select/index side effect is re-run; any other lvalue falls
                // back to the rvalue truncated to the LHS width.
                if let ExprKind::Ident(_) = lvalue_ref.kind {
                    return self.eval_expr(lvalue_ref);
                }
                // §11.3.6: the value returned by an assignment whose target is
                // a concatenation is UNSIGNED, as wide as the sum of the
                // concatenated target widths — even when every target is
                // signed, and independently of the RHS signedness. (A 3-bit
                // signed `a` with a 5-bit signed `b` makes `({a,b} = 8'shff)`
                // return 255, not -1.)
                let is_concat_target = matches!(lvalue_ref.kind, ExprKind::Concatenation(_));
                if v.is_real || lpw == 0 {
                    let mut rv = v;
                    if is_concat_target {
                        rv.is_signed = false;
                    }
                    rv
                } else {
                    let mut rv = v.resize_for_assign(lpw);
                    if is_concat_target {
                        rv.is_signed = false;
                    }
                    rv
                }
            }
            ExprKind::SystemCall(bx_system_call2) => {let (name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                if name == "$__xz_named_cast" && args.len() == 2 {
                    if let Some(v) =
                        self.try_eval_specialized_named_cast(expr, &args[0], &args[1], ctx_width)
                    {
                        return v;
                    }
                }
                self.eval_expr_system_call(expr, ctx_width, name, args)
            }
            ExprKind::This => {
                if let Some(Some(handle)) = self.this_stack.last() {
                    Value::from_u64(*handle as u64, 32)
                } else {
                    Value::zero(32)
                }
            }
            ExprKind::MemberAccess(bx_member_access9) => {let (recv, member) = (&bx_member_access9.expr, &bx_member_access9.member);
                if Self::is_parenless_zero_arg_builtin(&member.name) {
                    let recv_name = self.expr_assoc_name(recv).or_else(|| {
                        Self::plain_ident_name(recv).filter(|name| {
                            self.has_dynamic_array(name)
                                || self.has_assoc_entry(name)
                                || self.has_array_entry(name)
                        })
                    });
                    if self.expr_is_string_valued(recv) || recv_name.is_some() {
                        return self.eval_call(expr, &[]);
                    }
                }
                if member.name != "triggered"
                    && self.any_events_possible()
                    && (self.class_event_names().contains(member.name.as_str())
                        || !self.module.events.is_empty())
                {
                    if let Some(v) = self.event_bool_value(expr) {
                        return v;
                    }
                }

                // §13.5.5: inside a function/task/class-method/final body a
                // parenless zero-argument method parses as MemberAccess
                // (module/initial/always scope yields a flat hierarchical
                // Ident, handled in the Ident arm above). `eval_expr_member_access`
                // has no enum-method arm, so these fell through to the
                // object-property tail and read 0 — `last` never matched, and
                // a `while` loop exiting on `e == e.last` never terminated.
                // Dispatch it as the zero-argument call §13.5.5 says it is.
                if matches!(
                    member.name.as_str(),
                    "num" | "first" | "last" | "next" | "prev" | "name"
                ) {
                    if let Some(bare) = Self::plain_ident_name(recv) {
                        let is_enum = self
                            .local_typedef_type_of(&bare)
                            .or_else(|| self.var_typedef_types.get(&bare).cloned())
                            .is_some_and(|tn| self.module.enum_members.contains_key(&tn))
                            || self
                                .type_name_of_var(&bare)
                                .is_some_and(|tn| self.module.enum_members.contains_key(&tn));
                        if is_enum {
                            return self.eval_call_inner(expr, &[]);
                        }
                    }
                    // §6.19.5: a property, member or element receiver.
                    if let Some(v) = self.enum_method_on_receiver(recv, &member.name, &[]) {
                        return v;
                    }
                }
                // §13.5.5, the same shape for a PACKAGE function: inside a
                // subroutine body `vp::pkf` parses as MemberAccess on the
                // package name (the Ident arm handles the flat form). Read as
                // a member it returned 0, so `return vp::pkf;` lost the call.
                if let Some(pkg) = Self::plain_ident_name(recv) {
                    if self.module.packages.contains(&pkg)
                        && self
                            .module
                            .functions
                            .contains_key(&format!("{}::{}", pkg, member.name))
                        && self
                            .module
                            .pkg_subr_owner
                            .get(&member.name)
                            .is_some_and(|owner| owner == &pkg)
                    {
                        return self.eval_call(expr, &[]);
                    }
                }
                self.eval_expr_member_access(recv, member, bx_member_access9.scoped, ctx_width)
            }
            ExprKind::Call(bx_call4) => { let (func, args) = (&bx_call4.func, &bx_call4.args); self.eval_call(func, args) },
            ExprKind::Dollar => {
                if let Some(&b) = self.dollar_bound.last() {
                    let mut v = Value::from_u64(b as u64, 32);
                    v.is_signed = true;
                    v
                } else {
                    Value::from_u64(u64::MAX, 32)
                }
            }
            ExprKind::Null => Value::zero(32),
            ExprKind::Empty => Value::zero(1),
            // §20.6: a type used as an operand carries only its width.
            ExprKind::TypeLiteral(dt) => {
                let w = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1);
                Value::zero(w)
            }
            ExprKind::RandomizeWith(bx_randomize_with) => {let (call, constraints) = (&bx_randomize_with.call, &bx_randomize_with.constraints);
                self.eval_randomize_with(call, constraints)
            }
            ExprKind::WithClause { expr, filter } => {
                // Array reduction with a `with` clause, e.g.
                // `fld.sum() with (item.bit_width)`: evaluate `filter` for each
                // element (with `item` bound to it) and reduce. Without this the
                // reduction would sum the raw element/handle values.
                // Three parse shapes for `q.<method>`:
                //   Call{ MemberAccess{q, method}, [] }     (with parens)
                //   Call{ Ident(hier=[q, method]), [] }     (flat)
                //   Ident(hier=[q, method])                 (no parens — `q.sort` form)
                // §7.12: the call may DECLARE an iterator name —
                // `q.sort(x) with (x)` — which the filter references instead
                // of the default `item`. Silently ignoring it left the filter
                // unresolved (0 for every element): sort became a stable
                // no-op and reductions summed zeros.
                let iter_name: Option<String> = if let ExprKind::Call(bx_call5) = &expr.kind {let args = &bx_call5.args;
                    args.first().and_then(|a| match &a.kind {
                        ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                            let mut nm = h.path[0].name.name.clone();
                            if let Some(a1) = args.get(1)
                                && let ExprKind::Ident(h1) = &a1.kind
                                && h1.path.len() == 1
                                && h1.path[0].selects.is_empty()
                            {
                                nm.push('\x00');
                                nm.push_str(&h1.path[0].name.name);
                            }
                            Some(nm)
                        }
                        _ => None,
                    })
                } else {
                    None
                };
                let parsed: Option<(String, String)> = if let ExprKind::Call(bx_call6) =
                    &expr.kind
                {let func = &bx_call6.func;
                    match &func.kind {
                        ExprKind::MemberAccess(bx_member_access10) => {let (arr_e, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                            if let ExprKind::Ident(h) = &arr_e.kind {
                                Some((self.resolve_hier_name(h).into_owned(), member.name.clone()))
                            } else {
                                None
                            }
                        }
                        ExprKind::Ident(h) if h.path.len() >= 2 => {
                            let mut head = h.clone();
                            let last = head.path.pop().unwrap().name.name;
                            Some((self.resolve_hier_name(&head).into_owned(), last))
                        }
                        _ => None,
                    }
                } else if let ExprKind::Ident(h) = &expr.kind {
                    if h.path.len() >= 2 {
                        let mut head = h.clone();
                        let last = head.path.pop().unwrap().name.name;
                        Some((self.resolve_hier_name(&head).into_owned(), last))
                    } else {
                        None
                    }
                } else if let ExprKind::MemberAccess(bx_member_access11) = &expr.kind
                {let (arr_e, member) = (&bx_member_access11.expr, &bx_member_access11.member);
                    if let ExprKind::Ident(h) = &arr_e.kind {
                        Some((self.resolve_hier_name(h).into_owned(), member.name.clone()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                // §7.12: a class-property receiver — `obj.arr`, `obj.in.arr`,
                // `this.arr`, `objs[i].arr`, `Cls::sarr` — lives at its
                // instance-scoped (`<handle>#<member>`) or class-qualified
                // storage. Left unresolved, the `with` clause was dropped and
                // the plain reduction came back.
                let parsed = match parsed {
                    Some((mut arr, method)) => {
                        if let Some(row) = self.reduction_row_alias(&arr) {
                            arr = row.to_string();
                        } else if let Some(s) = self.instance_assoc_member(&arr) {
                            arr = s;
                        }
                        if !self.is_reduction_with_receiver(&arr, &method) {
                            arr = self.resolve_locator_storage(&arr);
                        }
                        Some((arr, method))
                    }
                    None => None,
                };
                let parsed = match parsed {
                    Some((arr, method)) if self.is_reduction_with_receiver(&arr, &method) => {
                        Some((arr, method))
                    }
                    other => {
                        let recv = match &expr.kind {
                            ExprKind::Call(bx_call7) => { let func = &bx_call7.func; match &func.kind {
                                ExprKind::MemberAccess(bx_member_access12) => { let (r, member) = (&bx_member_access12.expr, &bx_member_access12.member); Some((r, member)) },
                                _ => None,
                            } },
                            ExprKind::MemberAccess(bx_member_access13) => { let (r, member) = (&bx_member_access13.expr, &bx_member_access13.member); Some((r, member)) },
                            _ => None,
                        };
                        recv.and_then(|(r, m)| {
                            self.expr_assoc_name(r)
                                .filter(|st| self.is_reduction_with_receiver(st, &m.name))
                                .map(|st| (st, m.name.clone()))
                        })
                        .or(other)
                    }
                };
                // §7.12.3 on a locator call's result queue.
                if parsed.is_none() {
                    let call = match &expr.kind {
                        ExprKind::Call(bx_call8) => { let func = &bx_call8.func; &**func },
                        _ => &**expr,
                    };
                    if let Some((tmp, method)) = self.locator_result_temp(call) {
                        let result = matches!(
                            method,
                            "sum" | "product" | "min" | "max" | "and" | "or" | "xor"
                        )
                        .then(|| self.reduce_with(&tmp, method, filter, iter_name.as_deref()));
                        self.cleanup_dyn_storage(&tmp);
                        if let Some(result) = result {
                            return result;
                        }
                    }
                }
                {
                    if let Some((arr, method)) = parsed {
                        let is_arr = self.is_reduction_with_receiver(&arr, &method);
                        if is_arr {
                            if matches!(
                                method.as_str(),
                                "sum" | "product" | "min" | "max" | "and" | "or" | "xor"
                            ) {
                                return self.reduce_with(
                                    &arr,
                                    &method,
                                    filter,
                                    iter_name.as_deref(),
                                );
                            }
                            // LRM §7.12.2: `q.sort/.rsort/.unique with
                            // (expr)` — in-place mutators with a per-
                            // element filter expression (binds `item` or the
                            // declared iterator). sort/rsort use the filter's
                            // value as the sort key; unique dedups by it.
                            if matches!(method.as_str(), "sort" | "rsort" | "unique")
                                && !self.is_associative_array(&arr)
                            {
                                self.sort_with(&arr, &method, filter, iter_name.as_deref());
                                return Value::zero(32);
                            }
                        }
                    }
                }
                self.eval_expr(expr)
            }
            ExprKind::AssignmentPattern(parts) => {
                if parts.is_empty() {
                    Value::zero(0)
                } else {
                    let mut vals = Vec::with_capacity(parts.len());
                    for p in parts.iter().rev() {
                        vals.push(self.eval_expr(p.expr()));
                    }
                    Value::concat_refs(vals.iter().rev())
                }
            }
            // §10.9: a typed pattern has its type's value.
            ExprKind::TypedPattern { .. } => self.eval_typed_pattern(expr),
            ExprKind::Tagged(bx_tagged) => { let (tag, inner) = (&bx_tagged.tag, &bx_tagged.inner); self.eval_tagged_expr_untyped(tag, inner) },
            _ => Value::zero(32),
        }
    }
}
