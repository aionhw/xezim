//! Simulator method types.

use super::*;

impl Simulator {
    pub(super) fn method_typedef_widths(&self) -> &super::elaborate::TypedefTable {
        self.declaration_typedefs
            .as_ref()
            .map_or(&self.module.typedefs, |t| &t.0)
    }

    pub(super) fn method_typedef_types(&self) -> &super::elaborate::SharedMap<DataType> {
        self.declaration_typedefs
            .as_ref()
            .map_or(&self.module.typedef_types, |t| &t.1)
    }

    /// Declared return width of the function `func` names, without calling it.
    /// `None` when the callee is not a plain module-scope function (a method,
    /// a class constructor, an array builtin), where the caller falls back to
    /// evaluation.
    /// `e` is a call of a collection's `size()` / `num()` (an int).
    pub(super) fn count_method_call(&mut self, e: &Expression) -> bool {
        let ExprKind::Call(bx_call) = &e.kind else {
            return false;
        };let (func, args) = (&bx_call.func, &bx_call.args);
        if !args.is_empty() || !self.callee_method_name_is(func, |m| matches!(m, "size" | "num")) {
            return false;
        }
        if self.collection_method_of(func).is_some() {
            return true;
        }
        // A class member (`s.size()` in a method, `obj.s.size()`): its
        // storage is instance-scoped.
        let recv = match &func.kind {
            ExprKind::MemberAccess(bx_member_access) => { let expr = &bx_member_access.expr; (**expr).clone() },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let mut r = h.clone();
                r.path.pop();
                r.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                r.cached_resolved_name = crate::ast::cache::NameCache::new();
                Expression::new(ExprKind::Ident(Box::new(*r)), func.span)
            }
            _ => return false,
        };
        self.array_operand_name(&recv).is_some()
            || self
                .expr_assoc_name(&recv)
                .is_some_and(|n| self.is_associative_array(&n))
    }

    pub(super) fn call_return_width(&mut self, func: &Expression) -> Option<u32> {
        // A queue/dyn-array method reached here through the generic Call
        // fallback and EVALUATED — so `s - q.pop_back()` popped once for the
        // width probe and once for the value, silently draining the queue.
        // Answer the value-returning builtins from the element type instead.
        //
        // GATE: only invoke `collection_method_of` (which runs
        // `flat_member_name` over the receiver on EVERY call) when the
        // callee's method name is one of the value-returning collection
        // builtins. `infer_width` probes every arithmetic/bitwise operand
        // each evaluation, so a class method used in a loop
        // (`sum += e.get_a()`) drove `flat_member_name` through the receiver
        // millions of times only to have `collection_method_of` return None.
        // Class methods (`get_a`, `compute`, …) fall through to
        // `class_method_return_width` below without that cost.
        if self.callee_method_name_is(func, |m| {
            matches!(m, "size" | "num" | "len" | "pop_front" | "pop_back")
        }) {
            if let Some((obj, mname)) = self.collection_method_of(func) {
                match mname.as_str() {
                    "size" | "num" | "len" => return Some(32),
                    "pop_front" | "pop_back" => {
                        let w = self
                            .lookup_signal_width(&format!("{}[0]", obj))
                            .or_else(|| self.array_bounds_opt(&obj).map(|t| t.2));
                        if let Some(w) = w.filter(|w| *w > 0) {
                            return Some(w);
                        }
                    }
                    _ => {}
                }
            }
        }
        // A class METHOD call (`recv.m(...)`): the width comes from the
        // method's declared return type, resolved through the inheritance
        // chain — NOT by executing the method. Without this, `infer_width`
        // of a method call fell through to `eval_expr(expr).width` and RAN
        // the method purely to read its width, so any method used inside an
        // arithmetic expression (`a + obj.compute()`) executed twice — once
        // for width, once for the value — double-firing side effects and
        // doubling the per-call cost. `class_method_return_width` is
        // conservative: it returns `None` for anything it can't cheaply
        // resolve, preserving the prior fallback behaviour there.
        if let Some(w) = self.class_method_return_width(func) {
            return Some(w);
        }
        let function = match &func.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                self.module.functions.get(&h.path[0].name.name)
            }
            // §26.3: pkg::f has a declared result width in a comparison
            // just as an unqualified function does. Sizing never calls it.
            ExprKind::Ident(h) if h.path.len() == 2 && h.root.is_none()
                && h.path.iter().all(|s| s.selects.is_empty())
                && self.module.packages.contains(&h.path[0].name.name) =>
            {
                self.module.functions.get(&format!("{}::{}", h.path[0].name.name, h.path[1].name.name))
            }
            ExprKind::MemberAccess(ma) if matches!(&ma.expr.kind, ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty()
                    && self.module.packages.contains(&h.path[0].name.name)) =>
            {
                let ExprKind::Ident(h) = &ma.expr.kind else { unreachable!() };
                self.module.functions.get(&format!("{}::{}", h.path[0].name.name, ma.member.name))
            }
            _ => None,
        };
        let fd = function?;
        if matches!(fd.return_type, DataType::Void { .. }) {
            return None;
        }
        if self.dt_is_real(&fd.return_type) {
            return Some(64);
        }
        let w = super::elaborate::resolve_type_width(
            &fd.return_type,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (w > 0).then_some(w)
    }

    /// Declared return width of a class METHOD call — `recv.m(...)` parsed as
    /// `MemberAccess`, or `recv.m` as a 2-segment hierarchical identifier —
    /// resolved through the inheritance chain WITHOUT executing the method.
    /// `None` for anything not cheaply resolvable (the caller then keeps its
    /// existing evaluation fallback), so this only ever widens the set of
    /// calls whose width is taken statically. See `call_return_width`.
    pub(super) fn class_method_return_width(&self, func: &Expression) -> Option<u32> {
        // Extract the receiver expression + method name. `infer_width` probes
        // every arithmetic/bitwise operand each evaluation, so keep this free
        // of allocations.
        let (recv_expr, mname): (&Expression, &str) = match &func.kind {
            ExprKind::MemberAccess(bx_member_access1) => { let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member); (expr, member.name.as_str()) },
            // A BARE `f(...)` call inside a class-method frame is
            // this-bounded: its width is the return type of the method
            // resolved from the CURRENT lexical class. Without this arm the
            // width probe EVALUATED the call, so a left-nested binary like
            // f(a) + f(b) + f(c) ran its inner-left operand twice (the
            // probe of the inner calls, then the value pass) — every
            // side-effecting bare call in a left-nested sub-expression
            // fired twice (reference-validated: 3 executions, not 5).
            // Bare-name shadowing stays safe: method_ret_width returns
            // None unless the chain actually declares the method, and the
            // caller then falls through to the module-function lookup.
            ExprKind::Ident(h) if h.path.len() == 1 => {
                if let Some(Some(cn)) = self.class_context_stack.last() {
                    if let Some(w) = self.method_ret_width(cn, h.path[0].name.name.as_str()) {
                        return Some(w);
                    }
                }
                return None;
            }
            ExprKind::Ident(h) if h.path.len() == 2 => {
                // `recv.m(...)` flattened to Ident([recv, m]). Reconstruct a
                // borrowable Identifier for the receiver segment (no
                // allocation).
                let seg = h.path[0].name.name.clone();
                if let Some(cn) = self.var_class_types.get(&seg) {
                    return self.method_ret_width(cn, h.path[1].name.name.as_str());
                } else if let Some(&id) = self.signal_name_to_id.get(seg.as_str()) {
                    if let Some(cn) = self.signal_type_names.get(&id) {
                        return self.method_ret_width(cn, h.path[1].name.name.as_str());
                    }
                } else if let Some(th) = self.this_stack.last().copied().flatten() {
                    if let Some(cn) = self.prop_class_type(th, &seg) {
                        return self.method_ret_width(&cn, h.path[1].name.name.as_str());
                    }
                }
                return None;
            }
            _ => return None,
        };
        let class_name: Option<String> = match &recv_expr.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let rn = h.path[0].name.name.clone();
                if let Some(cn) = self.var_class_types.get(&rn) {
                    Some(cn.clone())
                } else if let Some(&id) = self.signal_name_to_id.get(rn.as_str()) {
                    self.signal_type_names.get(&id).cloned()
                } else if let Some(th) = self.this_stack.last().copied().flatten() {
                    self.prop_class_type(th, &rn)
                } else {
                    None
                }
            }
            ExprKind::Index { expr, .. } => Self::collection_element_class(self, expr),
            _ => None,
        };
        let class_name = class_name?;
        self.method_ret_width(&class_name, mname)
    }

    /// Width of a class method's declared return type, resolved through the
    /// inheritance chain from `class_name` (read-only; never executes the
    /// method). `None` for a task / void / unresolvable.
    pub(super) fn method_ret_width(&self, class_name: &str, mname: &str) -> Option<u32> {
        use crate::ast::decl::ClassMethodKind;
        use crate::ast::types::DataType;
        // Walk the inheritance chain read-only to the method's return type.
        // `extends` must be cloned per level: the borrow of a `classes` entry
        // can't be carried across loop iterations (the entry is dropped at
        // each iteration end).
        let mut cur = class_name.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if let Some(m) = cd.methods.get(mname) {
                if let ClassMethodKind::Function(f) = &m.kind {
                    if super::elaborate::is_type_real_resolved(
                        &f.return_type,
                        &self.module.typedef_types,
                    ) {
                        return Some(64);
                    }
                    if matches!(f.return_type, DataType::Void { .. }) {
                        return None;
                    }
                    let w = super::elaborate::resolve_type_width(
                        &f.return_type,
                        Some(&self.module.parameters),
                        Some(self.method_typedef_widths()),
                    );
                    return (w > 0).then_some(w);
                }
                return None; // task / extern / pure prototype
            }
            cur = cd.extends.clone()?;
        }
        None
    }

    /// Class type of the element of a collection-index receiver `q[i]` — the
    /// dynamic-array / queue variable `q`'s element type (a class name when
    /// the elements are class handles). Mirrors how a queue element member
    /// call `cb_q[i].pre(...)` resolves its receiver class statically.
    pub(super) fn collection_element_class(&self, arr_expr: &Expression) -> Option<String> {
        let ExprKind::Ident(h) = &arr_expr.kind else {
            return None;
        };
        if h.path.len() != 1 {
            return None;
        }
        self.collection_element_class_named(&h.path[0].name.name)
    }

    /// Name-based core of `collection_element_class` (see that fn for the
    /// resolution ladder). Split out so the id-collision gates can ask by
    /// bare name (`elem_class_of_arr`) without synthesizing an
    /// `Expression` per call — the gate path runs on every member/indexed
    /// access, and the old synthetic-identifier build cost several
    /// allocations each.
    pub(super) fn collection_element_class_named(&self, name: &str) -> Option<String> {
        if let Some(cls) = self.module.array_elem_class.get(name) {
            return Some(cls.clone());
        }
        if let Some(cls) = self.declared_collection_elem_class(name) {
            return Some(cls);
        }
        // A queue/dyn-array of a TYPEDEF'd class (`cb_type cb_q[$]` where
        // `typedef uvm_event_callback#(T) cb_type;`) has an element type that
        // names the typedef, not a registered class — `array_elem_class` and
        // `declared_collection_elem_class` miss it. Some queue declarations
        // also record an EMPTY unpacked-dimensions list on `var_decl_types`
        // (`cb_type cb_q[$]`), so resolve the (possibly typedef'd) element
        // name to its base class regardless of recorded dimensions.
        if let Some(dt) = self.module.var_decl_types.get(name).cloned() {
            if let Some(elem) = Self::collection_elem_typename(&dt) {
                if let Some(cls) = self.resolve_typeref_class_name(&elem) {
                    return Some(cls);
                }
            }
        }
        // A COLLECTION FIELD of the enclosing class (`base_cb q[$];` as a
        // member of `this`) is not registered in the module-scope tables; its
        // element class comes from the property's declared type. Walk the
        // class-context chain (leaf first) for the property, like the field
        // element-class resolution at a collection assignment, and resolve the
        // declared element type to a class.
        if let Some(Some(ctx)) = self.class_context_stack.last().cloned() {
            let mut cur = Some(ctx);
            let mut seen: HashSet<String> = HashSet::default();
            while let Some(cn) = cur {
                if !seen.insert(cn.clone()) {
                    break;
                }
                let Some(cd) = self.module.classes.get(&cn) else {
                    break;
                };
                if let Some(tn) = cd.properties.get(name).and_then(|s| s.type_name.clone()) {
                    let tn = tn.trim();
                    if let Some(cls) = self.resolve_typeref_class_name_str(tn) {
                        return Some(cls);
                    }
                }
                cur = cd.extends.clone();
            }
        }
        None
    }

    /// Resolve a class name / typedef / specialization string to a class name.
    pub(super) fn resolve_typeref_class_name_str(&self, s: &str) -> Option<String> {
        let tnname = crate::ast::types::TypeName {
            scopes: Vec::new(),
            name: crate::ast::Identifier {
                name: s.to_string(),
                span: crate::ast::Span::dummy(),
            },
            span: crate::ast::Span::dummy(),
            bound: Default::default(),
        };
        self.resolve_typeref_class_name(&tnname)
    }

    /// Element type of an unpacked-collection DataType, or None for a scalar /
    /// non-collection type.
    pub(super) fn collection_elem_typename(
        dt: &crate::ast::types::DataType,
    ) -> Option<crate::ast::types::TypeName> {
        match dt {
            crate::ast::types::DataType::TypeReference {
                name, dimensions, ..
            } if !dimensions.is_empty() => Some(name.as_ref().clone()),
            crate::ast::types::DataType::TypeReference { name, .. } => Some(name.as_ref().clone()),
            _ => None,
        }
    }

    pub(super) fn infer_lhs_width(&mut self, expr: &Expression) -> u32 {
        match &expr.kind {
            ExprKind::Concatenation(p) => {
                let mut total = 0;
                for x in p {
                    total += self.infer_lhs_width(x);
                }
                total
            }
            ExprKind::Ident(h) => {
                if let Some(name) = self.frame_bound_bare_name(h) {
                    if let Some(v) = self.local_stack.last().and_then(|f| f.get(name)) {
                        return v.width.max(1);
                    }
                }
                let is_ambiguous_leaf = h.path.len() == 1 && !h.path[0].name.name.contains('.');
                if let Some(id) = h.cached_signal_id.get() {
                    if !is_ambiguous_leaf {
                        return self.signal_widths[id];
                    }
                }
                let name = self.resolve_hier_name(h);
                // A bare leaf may be a local or a signal, so the id cache above
                // is skipped for it and the whole ladder below re-ran on every
                // assignment. Its STATIC answers (a signal's declared width, a
                // declared local/module width) are remembered per identifier
                // span AND resolved name; the class-property and default answers
                // are not.
                // Synthetic identifiers all carry the dummy (0, 0) span and
                // must not share a cache slot: a never-driven trireg's implicit
                // self-driver read a 1-bit width from another synthetic name.
                let leaf_key = if is_ambiguous_leaf && !(h.span.start == 0 && h.span.end == 0) {
                    let k = (h.span.start as usize, h.span.end as usize, name.to_string());
                    if let Some(&w) = self.lhs_leaf_width_cache.get(&k) {
                        return w;
                    }
                    Some(k)
                } else {
                    None
                };
                // §6.19 a bare-leaf LHS naming an ACTIVE subroutine/block
                // local shadows any same-named design signal — the lvalue's
                // width is the LOCAL's, not the signal's. Without this, the
                // multi-top wrapper's instance signals (`module __xezim_multi_top;
                // top top();` registers a flat width-1 slot "top") leaked into
                // `width` here, and a function-local `uvm_root top` in UVM's
                // `m_uvm_get_root` inherited that 1-bit width — so `top = new()`
                // truncated the constructed handle and `top != m_inst` fired
                // `UVM/BAD_TOP` (infinite recursion) only under multi-top.
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    let leaf = &h.path[0].name.name;
                    let is_active_local = self
                        .local_stack
                        .last()
                        .is_some_and(|l| l.contains_key(leaf));
                    if is_active_local {
                        if let Some(w) = self.width_get(&*name) {
                            if w > 0 {
                                return w;
                            }
                        }
                    }
                }
                // §10.4.2/§6.12.2: a MULTI-SEGMENT path rooted at a class
                // object — a handle variable (`h.prop`) or a class name
                // (`C::prop`, flattened by elaboration into a 2-segment
                // path) — names a class property, so the signal lookup
                // below must not capture it: `resolve_hier_name` falls
                // back to the LEAF for names it cannot bind, and an
                // unrelated module-scope signal of that leaf name then
                // supplied the width AND poisoned the identifier's cached
                // signal id, which rerouted the NBA itself to that signal
                // — the property never saw the write (`hdl2.vec <= v`
                // landed in a module `vec`, sized 60 against the 64-bit
                // property). `class_prop_lvalue_width` walks the DECLARED
                // types only — no object is read, no method runs — and
                // answers None for every shape it cannot size, so
                // non-class paths keep the flat-table lookups below. Only
                // the leaf-capture shape is checked here: a name the
                // resolver kept whole reaches its own signal or none.
                //
                // §6.12, §8.25: a `real` property of the handle's object —
                // also one typed by a type parameter the object binds to
                // `real` — keeps a real RHS whole (64), which the declared
                // width walk cannot see through the parameter.
                if h.path.len() == 2
                    && h.path[1].selects.is_empty()
                    && self.may_name_real_class_prop(&h.path[1].name.name)
                    && let Some(handle) = self.eval_ident_handle(&h.path[0].name.name)
                    && self.class_prop_is_real(handle, &h.path[1].name.name)
                {
                    return 64;
                }
                if h.path.len() > 1
                    && name.as_ref() == h.path[h.path.len() - 1].name.name
                    && !self.no_class_objects()
                    && self.head_denotes_class_object(h)
                    && let Some(w) = self.class_prop_lvalue_width(h).filter(|w| *w > 0)
                {
                    return w;
                }
                if let Some(&id) = self.signal_name_to_id.get(name.as_ref()) {
                    h.cached_signal_id.set(Some(id));
                    if let Some(k) = leaf_key {
                        self.lhs_leaf_width_cache.insert(k, self.signal_widths[id]);
                    }
                    return self.signal_widths[id];
                }
                // A width of 0 is never valid for an lvalue — it usually
                // means the flat `widths` map was polluted by a same-named
                // class-handle elsewhere. Ignore it and fall through.
                if let Some(w) = self.width_get(&*name) {
                    if w > 0 {
                        if let Some(k) = leaf_key {
                            self.lhs_leaf_width_cache.insert(k, w);
                        }
                        return w;
                    }
                }
                // §7.2.1: a PACKED-STRUCT MEMBER (`s.field`) is a bit slice of
                // `s`, not a signal of its own, so every lookup above misses and
                // the 32-bit default below silently truncated the assignment —
                // a 40-bit field lost its top 8 bits on every NBA. Checked
                // BEFORE the bare-leaf fallback, which would otherwise take the
                // width from an unrelated module-scope signal of the same leaf
                // name.
                if let Some((_, _, pw)) = self.packed_leaf_of_hier(&name) {
                    if pw > 0 {
                        return pw;
                    }
                }
                // §18.4/§7.2: a class aggregate-property member at any depth
                // — its width is the resolved storage's. Gated on classes
                // existing so class-free designs pay nothing, and placed
                // before the bare-leaf fallback so an unrelated module
                // signal of the same leaf name cannot win.
                if !self.no_class_objects() {
                    if let Some(r) = self.class_agg_member(expr) {
                        let w = match r {
                            ClassAggRef::Packed { w, .. }
                            | ClassAggRef::Unpacked { w, .. }
                            | ClassAggRef::UnpackedSlice { w, .. }
                            | ClassAggRef::Flat { w, .. } => w,
                        };
                        if w > 0 {
                            return w;
                        }
                    }
                }
                let leaf = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                if let Some(&id) = self.signal_name_to_id.get(leaf) {
                    h.cached_signal_id.set(Some(id));
                    return self.signal_widths[id];
                }
                // A class property lives on the heap, not in the flat signal
                // maps, so without this it fell through to the 32-bit default
                // and `std::randomize(prop)` drew a full 32-bit value into a
                // 2-bit property.
                if let Some(&Some(handle)) = self.this_stack.last() {
                    if let Some(w) = self.heap_prop_width(handle, leaf) {
                        return w;
                    }
                    // §6.12.2: a `real` property has no integral width for
                    // `heap_prop_width`, but its NBA RHS must survive the
                    // schedule-time resize untouched — 64 keeps a real Value
                    // real (`resize` clones a real at width 64) and the
                    // commit-side `fit_class_prop` does the real↔integral
                    // conversion when the property is integral.
                    if self.class_prop_is_real(handle, leaf) {
                        return 64;
                    }
                }
                // §10.4.2/§6.12.2: a class-property lvalue the flat tables
                // above cannot see — HANDLE-qualified (`h.prop`) or
                // owner-qualified STATIC (`C::prop`, flattened by
                // elaboration into a 2-segment path) — is sized by its
                // DECLARED width, and a `real` property is 64 bits. The NBA
                // scheduler freezes the RHS at this width, so the 32-bit
                // default below truncated every wider property (a 64-bit
                // `h.vec`, a 33-bit `h.w33`, a whole 60-bit struct `h.p`)
                // and turned a real RHS into an int32. `lrm_self_width`
                // walks the DECLARED types — no object is read, no method
                // runs — and answers None for every shape it cannot size,
                // so non-class paths keep the leaf fallbacks below.
                if !self.no_class_objects()
                    && let Some(w) = self.lrm_self_width(expr).filter(|w| *w > 0)
                {
                    return w;
                }
                self.widths
                    .get(leaf)
                    .copied()
                    .filter(|w| *w > 0)
                    .unwrap_or(32)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (rs_base, left, right, kind) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right, &bx_range_select.kind);
                // Signed bounds: `x[0:-1]` is TWO bits wide. Read as u64 the
                // -1 became 0xFFFF_FFFF, `l >= r` picked the wrong branch and
                // the width came out 0 — which then resized the RHS to nothing,
                // so a partially out-of-range NBA wrote no bits at all.
                // An indexed select's width is its constant width alone: its
                // start is not evaluated here, so one with a side effect
                // (`v[i++ +: 8]`) runs only where the target is captured.
                let r = self.eval_expr(right).to_i64().unwrap_or(0);
                let count = match kind {
                    RangeKind::IndexedUp | RangeKind::IndexedDown => r.max(0) as u32,
                    RangeKind::Constant => {
                        let l = self.eval_expr(left).to_i64().unwrap_or(0);
                        (l - r).unsigned_abs() as u32 + 1
                    }
                };
                // §7.4.1: an element range on a packed multi-D lvalue is
                // count × elem_w bits wide, not count bits — the RHS was
                // resized to the raw label count and truncated.
                if let ExprKind::Ident(h) = &rs_base.kind {
                    let nm = self.resolve_hier_name(h);
                    if let Some(&ew) = self
                        .module
                        .packed_signal_elem_widths
                        .get(&*nm)
                        .filter(|&&w| w > 1)
                    {
                        return count * ew;
                    }
                }
                // §18.4/§7.2: a part-select of a class aggregate member —
                // the resolved slice's width (an indexed `+:`/`-:` on a
                // multi-dimension member is elem_w bits per element, not
                // the raw label count).
                if !self.no_class_objects() {
                    if let Some(r) = self.class_agg_member(expr) {
                        let w = match r {
                            ClassAggRef::Packed { w, .. }
                            | ClassAggRef::Unpacked { w, .. }
                            | ClassAggRef::UnpackedSlice { w, .. }
                            | ClassAggRef::Flat { w, .. } => w,
                        };
                        if w > 0 {
                            return w;
                        }
                    }
                }
                // §7.4.1: a part-select of a member below an index
                // (`v[1].nx[0+:1]`, `v.m[1].tw[0][1:0]`) counts elements of
                // the member's declared type.
                let mut member: &Expression = rs_base;
                while let ExprKind::Index { expr: inner, .. } = &member.kind {
                    member = inner;
                }
                // A task formal keeps its declaration even when its
                // storage is redirected to an unpacked array element.
                if let ExprKind::MemberAccess(m) = &rs_base.kind
                    && matches!(m.expr.kind, ExprKind::Ident(_))
                    && !self.local_stack.is_empty()
                    && let Some(dt) = self.p_decl_type(&m.expr)
                    && let DataType::Struct(su) = self.resolve_dt_ref(&dt)
                    && su.packed
                    && let Some(field) = su.members.iter().find(|f|
                        f.declarators.iter().any(|d| d.name.name == m.member.name))
                    && let Some((_, dims, width)) = self.declared_packed_type(&field.data_type)
                    && let Some(&(l, r)) = dims.first()
                {
                    return count.saturating_mul(width / (l.abs_diff(r) + 1) as u32);
                }
                if matches!(member.kind, ExprKind::MemberAccess(_))
                    && self.needs_declared_packed_access(rs_base)
                    && let Some(access) = self.declared_packed_access(rs_base)
                    && access.unpacked == 0
                    && let Some(&(l, r)) = access.dimensions.first()
                {
                    let elems = (l.abs_diff(r) + 1) as u32;
                    return count.saturating_mul(access.width / elems);
                }
                // §7.4.3: after an index the labels count ELEMENTS of the
                // next dimension — `a[1][4:2]` on `logic [3:0][5:0][7:0] a`
                // is 24 bits, the context its RHS is evaluated in (§11.6.1).
                if matches!(rs_base.kind, ExprKind::Index { .. })
                    && let Some(ew) = self
                        .class_elem_select_width(rs_base, 1)
                        .or_else(|| self.select_base_elem_stride(rs_base))
                {
                    return count.saturating_mul(ew);
                }
                // §7.4: an element-range slice of a WHOLE fixed-size unpacked
                // array (`d_arr[l:r]` select `count` consecutive elements,
                // each elem_w bits wide). A `bit[7:0] d_arr[3:0]` slice
                // `[2:1]` is 2*8 = 16 bits, not the raw label count 2; the
                // streaming-concat width check below depends on this to ask
                // `{>> {d_arr with [2:1]}}` target width vs a 16-bit RHS.
                if let ExprKind::Ident(h) = &rs_base.kind {
                    let nm = self.resolve_hier_name(h);
                    if let Some((_, _, ew)) = self
                        .array_bounds_opt(&*nm)
                        .filter(|&(_, _, ew)| ew > 1)
                    {
                        return count.saturating_mul(ew);
                    }
                }
                count
            }
            ExprKind::Index { expr: e, index: _ } => {
                // Walk chained Index nodes to the root identifier, counting
                // depth, so a multi-D element lvalue (`a[i][j]`, `a[i][j][k]`)
                // resolves to the ELEMENT width. Falling through to 1 here
                // truncated a mailbox/class handle assigned via
                // `arr[i][j] = new()` to a single bit.
                // §7.4, §8.11: an element of a class collection property, or
                // a packed element of one, by its declaration: the tables
                // below hold design variables, and a property hides a
                // same-named one.
                if let Some(w) = self.class_elem_select_width(expr, 0) {
                    return w;
                }
                let mut depth = 1usize;
                let mut cur: &Expression = e.as_ref();
                while let ExprKind::Index { expr: inner, .. } = &cur.kind {
                    depth += 1;
                    cur = inner.as_ref();
                }
                // §25.8: for `vif.member[i]` the root is a MemberAccess, not an
                // Ident, so the whole block below was skipped and the lvalue
                // fell through to width 1 — an NBA then resized its RHS to ONE
                // BIT before queueing it, and `vif.data[p] <= flit` wrote the
                // flit's LSB. Resolve the binding to the interface signal's
                // flat name and ask the same width questions about it.
                let root_name: Option<std::borrow::Cow<'_, str>> = match &cur.kind {
                    ExprKind::Ident(h) => {
                        let n = self.resolve_hier_name(h);
                        // §8.9, §7.4.5: an element of a static class array
                        // (`S[i][j]` in a method of its class, `C::S[i][j]`)
                        // is sized by the declaring class's store; the
                        // resolver gives the bare leaf, which names no
                        // array, and an NBA kept one bit of its value.
                        match (!self.module.arrays.contains_key(&*n)
                            && !self.module.arrays_2d.contains_key(&*n)
                            && !self.module.arrays_nd.contains_key(&*n))
                        .then(|| self.static_array_store_key(h))
                        .flatten()
                        {
                            Some(k) => Some(std::borrow::Cow::Owned(k)),
                            None => Some(n),
                        }
                    }
                    ExprKind::MemberAccess(_bx_member_access2) => {
                        self.vif_member_flat_name(cur).map(std::borrow::Cow::Owned)
                    }
                    _ => None,
                };
                if let Some(n) = root_name {
                    // §7.4.5, §10.7: all unpacked dimensions consumed,
                    // so the target has the declared leaf width.
                    if depth > 1 {
                        let key = self.dyn_name_lookup(&n).unwrap_or(&n);
                        if self.root_coll_shape(key).is_some_and(|s| s.dims.len() == depth)
                            && let Some((_, _, width)) = self.array_bounds_opt(key)
                        {
                            return width;
                        }
                    }
                    if depth == 1 {
                        if let Some((_, _, w)) = self.array_bounds_opt(&*n) {
                            return w;
                        }
                        // §7.8: an associative element has the declared
                        // element width (`ma[k] = (1 << 69) - 1`).
                        let scoped = self.dyn_name_lookup(&n).map(|s| s.to_string());
                        let an = scoped.as_deref().unwrap_or(&n);
                        if self.is_associative_array(an)
                            && let Some(w) = self.assoc_store_ctx_width(an)
                        {
                            return w;
                        }
                    }
                    if depth == 2 {
                        if let Some((_, _, w)) = self.array_2d_opt(&*n) {
                            return w;
                        }
                    }
                    if let Some((shape, w)) = self.array_nd_opt(&*n) {
                        if depth == shape.len() {
                            return w;
                        }
                    }
                    // Multi-D PACKED vector (`logic [1:0][3:0][7:0] foo`):
                    // `foo[i]`/`foo[i][j]` select a SLICE — its width is the
                    // product of the remaining dims, not 1 bit. §7.4: UNPACKED
                    // dimensions are indexed FIRST, so when the base is an
                    // unpacked array of packed vectors (`logic [1:0][7:0] v
                    // [0:1]`, `v[0][0]`) the leading indices consume the
                    // unpacked dims and only the rest index the packed ones.
                    // Without this subtraction the packed depth ran past the
                    // dim list and the lvalue fell through to width 1 — a
                    // continuous assign then resized its RHS to one bit and
                    // wrote the LSB (0x12 -> 0).
                    // The unpacked element's width comes from the same
                    // lookup, for the packed-select width below.
                    let (num_unpacked, unpacked_elem_w) =
                        if let Some((d, w)) = self.array_nd_opt(&*n) {
                            (d.len(), Some(w))
                        } else if let Some((_, _, w)) = self.array_2d_opt(&*n) {
                            (2, Some(w))
                        } else if let Some((_, _, w)) = self.array_bounds_opt(&*n) {
                            (1, Some(w))
                        } else if self.has_dynamic_array(&*n)
                            || self.is_associative_array(&n)
                        {
                            (1, None)
                        } else {
                            (0, None)
                        };
                    // §7.4.1, §7.4.5: past the unpacked dimensions the
                    // indices select packed elements of the unpacked
                    // element. `packed_full_dims` lists only the packed
                    // array dimensions, so for an array of packed structs
                    // (`le_t [1:0] b [2]`) the product of the remaining
                    // dimensions leaves out the struct's own width and
                    // `b[0][1]` came out one bit wide: a nonblocking store
                    // or continuous assignment kept bit 0. The unpacked
                    // element's width over the packed elements selected so
                    // far is right for any element type.
                    if depth > num_unpacked
                        && let Some(elem_w) = unpacked_elem_w
                        && let Some(w) = self.packed_select_width_in_unpacked_elem(
                            &n,
                            elem_w,
                            depth - num_unpacked,
                        )
                    {
                        return w;
                    }
                    if let Some(dims) = self.module.packed_full_dims.get(&*n) {
                        let pdepth = depth.saturating_sub(num_unpacked);
                        if pdepth < dims.len() {
                            let w: u64 = dims[pdepth..]
                                .iter()
                                .map(|(l, r)| (l - r).unsigned_abs() + 1)
                                .product();
                            if w > 1 {
                                return w as u32;
                            }
                        }
                    } else if depth == 1 {
                        if let Some(&ew) = self.module.packed_signal_elem_widths.get(&*n) {
                            if ew > 1 {
                                return ew;
                            }
                        }
                    }
                }
                // §7.4.1: an element of a multi-dimensional packed member
                // (`sa[i].f0[j][k]`, `s.f0[j][k]` on an array of packed
                // structs): the width of the slice the store resolves to.
                // Effect-free indices only, as they are evaluated here.
                if let ExprKind::Index { expr: b, index: ix } = &expr.kind
                    && matches!(cur.kind, ExprKind::MemberAccess(_))
                    && Self::cond_expr_is_effect_free(expr, false)
                    && let Some((_, _, w)) = self.packed_struct_elem_slice(b, ix)
                {
                    return w;
                }
                // §18.4/§7.2: an element of a class aggregate member —
                // width from the resolved storage (a packed-dimension slot
                // of a struct member fell through to 1 here, resizing an
                // NBA's RHS to one bit before queueing it).
                if !self.no_class_objects() {
                    if let Some(r) = self.class_agg_member(expr) {
                        let w = match r {
                            ClassAggRef::Packed { w, .. }
                            | ClassAggRef::Unpacked { w, .. }
                            | ClassAggRef::UnpackedSlice { w, .. }
                            | ClassAggRef::Flat { w, .. } => w,
                        };
                        if w > 0 {
                            return w;
                        }
                    }
                }
                // §7.2, §7.4.5, §10.4.2 (#1806): NBA to an element of an
                // array member of a class/static struct element (`sarr[1].tail[1]`,
                // `box::sarr[1].tail[1]`, `h.q[0].tail[1]`) takes the member's
                // declared width even when no class instance has been constructed.
                if !self.module.classes.is_empty()
                    && matches!(cur.kind, ExprKind::MemberAccess(_))
                    && self.chain_may_name_struct_prop(expr)
                    && let Some(w) = self.class_struct_elem_leaf_width(expr)
                {
                    return w;
                }
                // §7.2, §7.4.5, §10.4.2 (#1806): NBA to an element of an array
                // member of a module-level struct array (`av[1].tail[0] <= 9`).
                if matches!(cur.kind, ExprKind::MemberAccess(_))
                    && Self::cond_expr_is_effect_free(expr, false)
                    && let Some(flat) = self.flat_member_name(expr)
                {
                    if let Some(&id) = self.signal_name_to_id.get(flat.as_str()) {
                        let w = self.signal_widths[id];
                        if w > 0 {
                            return w;
                        }
                    }
                    if let Some(v) = self.get_signal_value_by_name(&flat) {
                        if v.width > 0 {
                            return v.width;
                        }
                    }
                }
                1
            }
            _ => self.infer_width(expr),
        }
    }

    /// Width of `pdepth` packed selects into an `elem_w`-bit element of the
    /// fixed-size unpacked array `name`: the element's declared width over
    /// the number of packed elements those selects pick from. `None` when
    /// its packed shape is not known, or the selects reach a single bit, so
    /// the caller keeps its other answers.
    fn packed_select_width_in_unpacked_elem(
        &self,
        name: &str,
        elem_w: u32,
        pdepth: usize,
    ) -> Option<u32> {
        let elem_w = u64::from(elem_w);
        let selected: u64 = match self.module.packed_full_dims.get(name) {
            Some(dims) if pdepth <= dims.len() => dims[..pdepth]
                .iter()
                .map(|(l, r)| (l - r).unsigned_abs() + 1)
                .product(),
            Some(_) => return None,
            // A single `[N-1:0]` dimension is not recorded; its element
            // width is.
            None if pdepth == 1 => {
                let ew = *self.module.packed_signal_elem_widths.get(name)? as u64;
                if ew <= 1 {
                    return None;
                }
                elem_w / ew
            }
            None => return None,
        };
        (selected > 0 && elem_w.is_multiple_of(selected) && elem_w > selected)
            .then(|| (elem_w / selected) as u32)
    }
}
