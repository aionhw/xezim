//! Simulator virtual interfaces.

use super::*;

impl Simulator {
    /// §8.5/§23.6: is `head` of `head.leaf` a variable (a class handle, a
    /// struct, `this`/`super`) rather than a scope? Then `head.leaf` selects
    /// a member and never names the interface instance `leaf`.
    pub(super) fn names_data_object(&self, head: &str) -> bool {
        matches!(head, "this" | "super") || self.eval_ident_handle(head).is_some()
    }

    /// The binding slot of a BARE virtual-interface name used inside a class
    /// method, when that name is a STATIC vif member of the executing class
    /// chain. A static property has ONE cell, keyed to the declaring class at
    /// handle 0, so neither the per-object binding table nor the object's own
    /// property map can reach it. `vif_slot` is the single place that knows
    /// which of the two cells a property uses; asking it with handle 0 yields
    /// a slot only for a static, so an instance property keeps taking the
    /// per-object path its caller already implements. The receiver class is
    /// the object's class when a `this` is live, else the class of the
    /// currently executing method, which is what a static method has.
    pub(super) fn static_vif_slot_of_bare(&self, name: &str) -> Option<(usize, String)> {
        // §6.21/§8.4: a LOCAL of the executing frame shadows the class static.
        // `virtual counter_if svif;` declared inside the method reads THAT
        // frame's (unbound) handle, not the class cell the static binding
        // lives in; without this filter a bound static leaked through an
        // uninitialised local and `svif == null` read false. Mirrors the local
        // filter `static_vif_key` applies on the write side.
        if self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(name))
        {
            return None;
        }
        if !self.vif_prop_name_possible(name) {
            return None;
        }
        let class_name = self.static_vif_bare_class()?;
        let (slot, _) = self.vif_slot(&class_name, 0, name)?;
        (slot.0 == 0).then_some(slot)
    }

    /// The class whose STATIC virtual-interface property a bare name reads: the
    /// object's class when a `this` is live, else the class of the currently
    /// executing method, which is all a static method has.
    pub(super) fn static_vif_bare_class(&self) -> Option<String> {
        self.this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&th| th != 0)
            .and_then(|th| {
                self.heap
                    .get(th)
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.to_string())
            })
            .or_else(|| self.class_context_stack.last().cloned().flatten())
    }

    /// §8.26: the interface bound to the STATIC virtual-interface property
    /// `prop` of class scope `obj`, asked with the PARAMETERIZED-CLASS
    /// specialization preserved.
    ///
    /// A parameterized class keeps one static cell PER specialization, and the
    /// write side files it in `static_vif_bindings` under the canonical spec
    /// key (`C#(T)::p`) that `static_prop_key_spec` builds. `vif_slot`
    /// canonicalises through `vif_class_of_scope_name`, which drops the
    /// signature, so the slot it yields asks for `C::p` and misses the
    /// `C#(T)::p` cell the write filled — a bound static then classifies as
    /// null. The member-read path DOES resolve the spec, which is why
    /// `C#(T)::svif.count` reads back correctly while `C#(T)::svif == null`
    /// still reported null (§25.10).
    ///
    /// `None` means "no opinion": a plain class, an unbound property, or an
    /// instance property, all of which the caller resolves its own way.
    pub(super) fn static_vif_binding_of_scope(
        &self,
        obj: &str,
        prop: &str,
        spec_override: Option<&(String, String)>,
    ) -> Option<String> {
        let (base, spec) = self.resolve_class_scope_prefix(obj)?;
        let spec_pair = spec.map(|s| (base.clone(), s));
        let key = self.static_prop_key_spec(&base, prop, spec_pair.as_ref().or(spec_override))?;
        self.static_vif_bindings.get(&key).cloned()
    }

    /// Classify an equality operand as a VIRTUAL-INTERFACE VARIABLE:
    /// `None` — not one; `Some(Some(n))` — bound to instance `n`;
    /// `Some(None)` — a declared vif variable with no binding (null).
    /// Only declared vif storage engages — never `iface.signal` selects.
    pub(super) fn vif_operand(&self, e: &Expression) -> Option<Option<String>> {
        if !self.module.packages.is_empty()
            && let Some(stripped) = self.strip_package_lvalue(e)
        {
            return self.vif_operand(&stripped);
        }
        if let Some(inst) = self.bound_iface_name(e) {
            return Some(Some(inst.to_string()));
        }
        if let Some((bound, _)) = self.vif_member_operand(e) {
            return Some(bound);
        }
        match &e.kind {
            ExprKind::Index { expr, index } => {
                if let ExprKind::Ident(h) = &expr.kind
                    && h.path.len() == 1
                    && self.vif_collection(&h.path[0].name.name)
                {
                    return Some(
                        self.vif_elem_by_value(None, &h.path[0].name.name, index)
                            .map(|v| v.0),
                    );
                }
                let property = match &expr.kind {
                    ExprKind::MemberAccess(bx_member_access) => { let (owner, member) = (&bx_member_access.expr, &bx_member_access.member); self
                        .vif_owner_of_expr(owner)
                        .map(|owner| (owner, member.name.as_str())) },
                    ExprKind::Ident(h) if h.path.len() > 1 => {
                        let (last, owner) = h.path.split_last()?;
                        self.vif_owner_of_path(owner)
                            .map(|owner| (owner, last.name.name.as_str()))
                    }
                    _ => None,
                };
                if let Some((owner, name)) = property {
                    self.class_vif_decl(owner.0, name)?;
                    return Some(
                        self.vif_elem_by_value(Some(owner), name, index)
                            .map(|v| v.0),
                    );
                }
                // §7.4.5: `v2[0][1]` — an element of a multi-dimensional vif
                // array, classified like the member-read receiver.
                if matches!(expr.kind, ExprKind::Index { .. })
                    && let Some((inst, _)) = self.vif_recv_target(e)
                {
                    return Some(Some(inst));
                }
                self.nested_iface_operand(e)
            }
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let raw = &h.path[0].name.name;
                if let Some(bound) = self.vif_frame_alias(raw) {
                    return Some(bound);
                }
                let is_vif_prop = self.vif_prop_name_possible(raw);
                if !is_vif_prop
                    && !self.this_has_prop_vif(raw)
                    && !self.is_interface_instance(raw)
                    && self.static_vif_names.is_empty()
                    && (self.viface_var_aliases.is_empty()
                        || (!self.viface_var_aliases.contains_key(raw)
                            && (self.contested_pkg_vars.is_empty()
                                || !self
                                    .viface_var_aliases
                                    .contains_key(self.vif_variable_name(raw).as_ref()))))
                {
                    return None;
                }
                if self.local_stack.last().is_some_and(|l| l.contains_key(raw))
                    || self
                        .ref_alias_stack
                        .last()
                        .is_some_and(|m| m.contains_key(raw))
                {
                    return None;
                }
                if let Some(th) = self.this_stack.last().copied().flatten() {
                    if is_vif_prop
                        && let Some((b, _)) = self.virtual_iface_binding_get(th, raw)
                    {
                        return Some(Some(b.clone()));
                    }
                    if !self.prop_vif_bindings.is_empty()
                        && let Some(v) = self.prop_vif_bindings.get(&th).and_then(|m| m.get(raw))
                    {
                        return Some(Some(v.clone()));
                    }
                }
                // A STATIC vif member read BARE inside a method. Its cell is
                // the class-scope one, which the per-object table above cannot
                // see, so the bound static missed; the "declared vif property
                // of `this`" fallback below then reported it as null. A static
                // method has no object at all and used to fall out of this arm
                // entirely, so the read went to `class_static_get` and a bound
                // static vif again compared equal to null (§25.10).
                if let Some(cls) = self.static_vif_bare_class() {
                    // §8.26: inside a static method of a PARAMETERIZED class the
                    // executing specialization IS the context, and the write
                    // filed the binding under the spec key. The slot below is
                    // base-canonical and would miss it, reporting a bound
                    // static as null.
                    if let Some(bound) =
                        self.static_vif_binding_of_scope(&cls, raw, self.current_spec.as_ref())
                    {
                        return Some(Some(bound));
                    }
                }
                if self.static_vif_slot_of_bare(raw).is_some()
                    && let Some(cls) = self.static_vif_bare_class()
                {
                    return Some(self.static_vif_binding_of_scope(
                        &cls,
                        raw,
                        self.current_spec.as_ref(),
                    ));
                }
                // A DECLARED vif property of `this` with no binding: unbound
                // (§25.9: must not fall back to a same-named module interface).
                if let Some(th) = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .filter(|_| self.class_member_names().vif_props.contains(raw.as_str()))
                {
                    let mut cur = self
                        .heap
                        .get(th)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.as_str());
                    while let Some(cn) = cur {
                        let Some(cd) = self.module.classes.get(cn) else {
                            break;
                        };
                        if cd.virtual_iface_properties.contains_key(raw) {
                            return Some(None);
                        }
                        if Self::class_declares_member(cd, raw) {
                            break;
                        }
                        cur = cd.extends.as_deref();
                    }
                }
                if let Some(b) = self.iface_alias_for(raw) {
                    if !self.data_name_shadows_iface(raw) {
                        return Some(Some(b));
                    }
                }
                if self.is_interface_instance(raw) && !self.data_name_shadows_iface(raw) {
                    return Some(Some(raw.clone()));
                }
                None
            }
            ExprKind::Ident(h) if h.path.len() == 2 => {
                // §23.6: a scope-qualified interface instance (`top.pif`) —
                // the LEAF names the instance; `vif_operand_obj_prop` would
                // reject it since no class declares `pif` as a vif property.
                // §8.5: a head naming a variable makes this a member select
                // (`t.irq`), never the same-named instance.
                if self.is_interface_instance(&h.path[1].name.name)
                    && !self.names_data_object(&h.path[0].name.name)
                {
                    return Some(Some(h.path[1].name.name.clone()));
                }
                self.vif_operand_obj_prop(&h.path[0].name.name, &h.path[1].name.name)
                    .or_else(|| self.nested_iface_operand(e))
            }
            ExprKind::Ident(h) if h.path.len() > 2 => {
                // `e.d.vif` — a NESTED receiver spelled as one hierarchical
                // path. The last segment is the vif property; the rest must
                // resolve (as a chain of instance-property handle reads) to
                // the owning object.
                let prop = h.path.last()?.name.name.clone();
                if self.class_member_names().vif_props.contains(prop.as_str())
                    && !self.is_interface_instance(&h.path[h.path.len() - 2].name.name)
                {
                    let base = {
                        let mut bh = h.clone();
                        bh.path.pop();
                        Expression::new(ExprKind::Ident(Box::new(*bh)), e.span)
                    };
                    if let Some(oh) = self.chain_handle(&base) {
                        return self.vif_operand_handle_prop(oh, &prop);
                    }
                }
                self.nested_iface_operand(e)
            }
            ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                // §8.26/§25.10: `C#(T)::svif` — a static virtual interface of a
                // SPECIALIZATION. The receiver is a `Specialization` node, so no
                // Ident/This arm below can name it, and the operand classified as
                // unclassifiable: `==`/`!=` fell through to value semantics, where
                // a bound static is an opaque placeholder that never matches null.
                // Ask the static map through the same key builder the write used;
                // `vif_recv_target` already does this for the member-read path,
                // which is why `C#(T)::svif.count` read back correctly while
                // `C#(T)::svif == null` did not.
                if self.vif_prop_name_possible(&member.name)
                    && let Some(key) = self.static_vif_key(e)
                    && let Some((owner, _)) = key.rsplit_once("::")
                    && let Some(decl) = owner.split('#').next()
                    && self.class_vif_decl(decl, &member.name).is_some()
                {
                    // Qualified, object and specialization spellings share
                    // the same identity; absence from this store means null.
                    return Some(self.static_vif_bindings.get(&key).cloned());
                }
                if let ExprKind::Ident(bh) = &expr.kind {
                    if bh.path.len() == 1 && !self.is_interface_instance(&bh.path[0].name.name) {
                        if self.is_interface_instance(&member.name)
                            && !self.names_data_object(&bh.path[0].name.name)
                        {
                            return Some(Some(member.name.clone()));
                        }
                        return self
                            .vif_operand_obj_prop(&bh.path[0].name.name, &member.name)
                            .or_else(|| self.nested_iface_operand(e));
                    }
                }
                // `this.svif` parses as `MemberAccess { expr: This, .. }`, not
                // as a one-segment ident, so neither the arm above nor
                // `chain_handle` (which only walks Ident chains) can name the
                // receiver — the live `this` IS the receiver, and
                // `vif_operand_handle_prop` resolves the property from the
                // object's class chain (§25.10).
                if matches!(expr.kind, ExprKind::This)
                    && self
                        .class_member_names()
                        .vif_props
                        .contains(member.name.as_str())
                    && let Some(th) = self.this_stack.last().copied().flatten()
                    && th != 0
                {
                    return self.vif_operand_handle_prop(th, &member.name);
                }
                // A NESTED receiver (`e.d.vif` — a vif property of a
                // handle-valued member, not of a bare variable): resolve
                // the receiver chain to its object handle and classify from
                // the receiver chain to its object handle and classify from
                // that object's class chain.
                if self
                    .class_member_names()
                    .vif_props
                    .contains(member.name.as_str())
                {
                    if let Some(oh) = self.chain_handle(expr) {
                        return self.vif_operand_handle_prop(oh, &member.name);
                    }
                }
                self.nested_iface_operand(e)
            }
            _ => None,
        }
    }

    /// `vif_operand` for a hierarchical name of a nested interface instance
    /// (`o.leaf`, `o.arr[1]`, #612): unless its head is a data object other
    /// than an interface instance, which makes it a member select.
    fn nested_iface_operand(&self, e: &Expression) -> Option<Option<String>> {
        let rebased = self.vif_rebase_expr(e);
        let e = rebased.as_ref().unwrap_or(e);
        let mut cur = e;
        let head = loop {
            match &cur.kind {
                ExprKind::Ident(h) => break h.path.first()?.name.name.as_str(),
                ExprKind::MemberAccess(bx_member_access2) => { let expr = &bx_member_access2.expr; cur = expr },
            ExprKind::Index { expr, .. } => { cur = expr },
                _ => return None,
            }
        };
        if !self.is_interface_instance(head) && self.names_data_object(head) {
            return None;
        }
        self.nested_iface_instance(e).map(Some)
    }

    /// §23.8: inside a subroutine of an interface or module instance,
    /// `parent_if.children[0]` names by its DEFINITION name the instance the
    /// subroutine runs in. Spell it the way the instance's own `children[0]`
    /// reaches the resolver (`parent.children`, under the same select); read as
    /// written it named no interface instance and bound nothing.
    pub(super) fn strip_own_definition_name(&self, e: &Expression) -> Option<Expression> {
        fn base(e: &Expression) -> Option<&HierarchicalIdentifier> {
            match &e.kind {
                ExprKind::Ident(h) => Some(h),
                ExprKind::MemberAccess(bx_member_access3) => { let expr = &bx_member_access3.expr; base(expr) },
            ExprKind::Index { expr, .. } => { base(expr) },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; base(expr) },
                ExprKind::Call(bx_call) => { let func = &bx_call.func; base(func) },
                _ => None,
            }
        }
        let h = base(e)?;
        // Only `defname.member...` names the instance: a bare `defname` is a
        // local, port or variable that happens to share the definition's name
        // (`int sub;` inside `module sub`).
        if h.root.is_some() || h.path.len() < 2 || !h.path[0].selects.is_empty() {
            return None;
        }
        let head = h.path[0].name.name.as_str();
        if self.local_stack.last().is_some_and(|l| l.contains_key(head)) {
            return None;
        }
        let scope_hint = self.name_resolve_hint.borrow();
        let mut scope = scope_hint.as_deref()?;
        if self.is_interface_instance(head) {
            return None;
        }
        // A selected child can already be the active scope during a
        // write. Resolve the qualifier at the nearest enclosing instance
        // of that definition (§23.8).
        while !self.instance_by_path(scope).is_some_and(|i| i.def_name == head) {
            scope = scope.rsplit_once('.')?.0;
        }
        let mut path = Self::iface_path_segs(scope, e.span);
        path.extend(h.path[1..].iter().cloned());
        let replacement = Self::resolved_iface_expr(path, e.span);
        fn replace_base(e: &mut Expression, replacement: Expression) {
            match &mut e.kind {
                ExprKind::MemberAccess(bx_member_access4) => { let expr = &mut bx_member_access4.expr; replace_base(expr, replacement) },
            ExprKind::Index { expr, .. } => { replace_base(expr, replacement) },
            ExprKind::RangeSelect(bx_range_select1) => { let expr = &mut bx_range_select1.expr; replace_base(expr, replacement) },
                ExprKind::Call(bx_call1) => { let func = &mut bx_call1.func; replace_base(func, replacement) },
                _ => *e = replacement,
            }
        }
        let mut rewritten = e.clone();
        replace_base(&mut rewritten, replacement);
        Some(rewritten)
    }

    /// `vif_operand`, then a receiver with an element select
    /// (`cfg.kids[0].vif`, `arr[i].vif`), which the `&self` chain walk cannot
    /// index: those classified as nothing, so a bound vif compared equal to
    /// null by value (§25.9). Evaluate the receiver to its object handle and
    /// classify the property there. A receiver with a call is left alone so
    /// it is not evaluated twice.
    pub(super) fn vif_operand_eval(&mut self, e: &Expression) -> Option<Option<String>> {
        if let Some(c) = self.vif_operand(e) {
            return Some(c);
        }
        fn has_select(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Index { .. } => true,
                ExprKind::Ident(h) => h.path.iter().any(|s| !s.selects.is_empty()),
                ExprKind::MemberAccess(bx_member_access5) => { let expr = &bx_member_access5.expr; has_select(expr) },
                _ => false,
            }
        }
        let prop = match &e.kind {
            ExprKind::MemberAccess(bx_member_access6) => { let member = &bx_member_access6.member; member.name.as_str() },
            ExprKind::Ident(h) if h.path.len() >= 2 && h.path.last()?.selects.is_empty() => {
                h.path.last()?.name.name.as_str()
            }
            _ => return None,
        };
        if !self.class_member_names().vif_props.contains(prop) {
            return None;
        }
        let prop = prop.to_string();
        let recv = match &e.kind {
            ExprKind::MemberAccess(bx_member_access7) => { let expr = &bx_member_access7.expr; (**expr).clone() },
            ExprKind::Ident(h) => {
                let mut bh = h.clone();
                bh.path.pop();
                Expression::new(ExprKind::Ident(Box::new(*bh)), e.span)
            }
            _ => return None,
        };
        if !has_select(&recv) || Self::expr_contains_call(&recv) {
            return None;
        }
        let oh = self.eval_expr(&recv).to_u64()? as usize;
        if oh == 0 {
            return None;
        }
        self.vif_operand_handle_prop(oh, &prop)
    }

    /// Fast zero-allocation classification for `e == null` / `e != null`:
    /// `Some(true)` = bound vif, `Some(false)` = unbound vif (`null`),
    /// `None` = not a vif operand.
    pub(super) fn vif_operand_is_bound(&mut self, e: &Expression) -> Option<bool> {
        if let ExprKind::Ident(h) = &e.kind
            && h.path.len() == 1
            && (self.module.packages.is_empty() || self.strip_package_lvalue(e).is_none())
        {
            let raw = h.path[0].name.name.as_str();
            if let Some(frame) = self.local_vif_frame()
                && let Some(bound) = frame.bindings.get(raw)
            {
                if frame.is_task_frame
                    && self.ref_alias_stack.last().is_some_and(|m| m.contains_key(raw))
                {
                    return self.vif_frame_alias(raw).map(|o| o.is_some());
                }
                if bound.is_empty() {
                    return Some(false);
                }
                return self.is_interface_instance(bound).then_some(true);
            }
            let is_vif_prop = self.vif_prop_name_possible(raw);
            if !is_vif_prop
                && !self.this_has_prop_vif(raw)
                && !self.is_interface_instance(raw)
                && self.static_vif_names.is_empty()
                && self.viface_var_aliases.is_empty()
            {
                return None;
            }
            if self.local_stack.last().is_some_and(|l| l.contains_key(raw))
                || self.ref_alias_stack.last().is_some_and(|m| m.contains_key(raw))
            {
                return None;
            }
            if let Some(th) = self.this_stack.last().copied().flatten() {
                if is_vif_prop && self.virtual_iface_binding_get(th, raw).is_some() {
                    return Some(true);
                }
                if !self.prop_vif_bindings.is_empty()
                    && self
                        .prop_vif_bindings
                        .get(&th)
                        .is_some_and(|m| m.contains_key(raw))
                {
                    return Some(true);
                }
            }
        }
        self.vif_operand_eval(e).map(|o| o.is_some())
    }

    /// `obj.prop` classification for `vif_operand` — engages only when the
    /// receiver's class DECLARES `prop` as a virtual interface.
    pub(super) fn vif_operand_obj_prop(&self, obj: &str, prop: &str) -> Option<Option<String>> {
        if !self.class_member_names().vif_props.contains(prop) {
            return None;
        }
        // A CLASS NAME on the left — `Holder::sa`, and equally its typedef
        // alias `HolderT::sa`, both reaching the simulator as
        // `Ident([Holder]).sa` — reads a STATIC virtual interface. Its binding
        // lives at the class scope (handle 0), never on an object, and
        // `eval_ident_handle` cannot resolve a class name at all. Without this
        // arm the operand classified as unclassifiable and `==`/`!=` fell
        // through to value semantics, where every bound static vif is the same
        // nonzero placeholder: two statics bound to two DIFFERENT interfaces
        // compared equal, and a static never matched the handle it holds
        // (§25.10). `vif_slot` yields None for a non-static prop at handle 0,
        // so instance properties still fall through to the object path.
        if let Some(cls) = self.vif_class_of_scope_name(obj) {
            self.vif_slot(&cls, 0, prop)?;
            return Some(self.vif_prop_target(obj, 0, prop).map(|(bound, _)| bound));
        }
        let oh = if obj == "this" {
            self.this_stack.last().copied().flatten().unwrap_or(0)
        } else {
            self.eval_ident_handle(obj).unwrap_or(0)
        };
        if oh == 0 {
            return None;
        }
        self.vif_operand_handle_prop(oh, prop)
    }

    /// The `vif_operand` tail for object `oh`: `Some(Some(instance))` when
    /// `oh`'s class chain declares `prop` as a virtual interface and a
    /// binding exists, `Some(None)` when declared but unbound (null).
    pub(super) fn vif_operand_handle_prop(&self, oh: usize, prop: &str) -> Option<Option<String>> {
        let class = self.heap.get(oh)?.as_ref()?.class_name.as_str();
        self.class_vif_decl(class, prop)?;
        Some(
            self.vif_prop_target(class, oh, prop)
                .map(|(bound, _)| bound),
        )
    }

    /// Resolve an expression to a class-object HANDLE without the eval
    /// machinery: a bare identifier, or a member chain whose links are all
    /// instance-property handle reads. Enough for vif classification of a
    /// nested receiver (`e.d.vif`); anything else yields None and the
    /// caller falls back to its non-vif path.
    pub(super) fn chain_handle(&self, expr: &Expression) -> Option<usize> {
        self.member_chain_handle(expr).or_else(|| self.instance_handle(expr))
    }

    fn member_chain_handle(&self, expr: &Expression) -> Option<usize> {
        match &expr.kind {
            // §8.11: `this.cfg.vif` roots the chain at the live object; with
            // no handle the operand was unclassifiable and a bound vif
            // compared equal to null.
            ExprKind::This => self
                .this_stack
                .last()
                .copied()
                .flatten()
                .filter(|&h| h != 0),
            ExprKind::Ident(h) if h.path.len() == 1 => self.eval_ident_handle(&h.path[0].name.name),
            ExprKind::Ident(h) if h.path.len() > 1 => {
                // A packed multi-segment path (`e.d`): the head names the
                // object, each following segment an instance-property read.
                let mut oh = self.eval_ident_handle(&h.path[0].name.name)?;
                for seg in &h.path[1..] {
                    oh = self
                        .heap
                        .get(oh)?
                        .as_ref()?
                        .read_prop(&seg.name.name)?
                        .to_u64()? as usize;
                }
                Some(oh)
            }
            ExprKind::MemberAccess(bx_member_access8) => {let (expr, member) = (&bx_member_access8.expr, &bx_member_access8.member);
                let base = self.member_chain_handle(expr)?;
                self.heap
                    .get(base)?
                    .as_ref()?
                    .read_prop(&member.name)
                    .and_then(|v| v.to_u64().map(|h| h as usize))
            }
            _ => None,
        }
    }

    /// Like `resolve_vif_rhs_name`, but the result must demonstrably NAME a
    /// live interface instance — bound names always bottom out at one, so
    /// anything else (an ordinary variable, an indexed storage name) is
    /// rejected. Keeps the propagation hooks from polluting bindings.
    /// Can a formal of this declared type be bound to a virtual interface?
    /// `virtual x_if` / bare interface types and typedef references (which
    /// may resolve to one) can; integral, real, string, struct, enum and
    /// class-less simple types cannot.
    #[inline]
    pub(super) fn formal_may_carry_vif(dt: &crate::ast::types::DataType) -> bool {
        matches!(
            dt,
            crate::ast::types::DataType::Interface { .. }
                | crate::ast::types::DataType::TypeReference { .. }
                | crate::ast::types::DataType::Implicit { .. }
        )
    }

    /// Borrow the active subroutine's per-frame vif-alias table, if any.
    #[inline]
    pub(super) fn local_vif_frame(&self) -> Option<&VifAliasFrame> {
        self.local_iface_aliases.last().and_then(Option::as_deref)
    }

    /// Borrow or lazily allocate the active subroutine's per-frame vif-alias table.
    #[inline]
    pub(super) fn local_vif_frame_mut(&mut self) -> Option<&mut VifAliasFrame> {
        self.local_iface_aliases
            .last_mut()
            .map(|slot| slot.get_or_insert_with(|| Box::new(VifAliasFrame::default())).as_mut())
    }

    /// Whether the active `this` object has a type-parameterized vif binding for `raw`.
    #[inline]
    pub(super) fn this_has_prop_vif(&self, raw: &str) -> bool {
        !self.prop_vif_bindings.is_empty()
            && self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|th| self.prop_vif_bindings.get(&th))
                .is_some_and(|m| m.contains_key(raw))
    }

    #[inline]
    pub(super) fn virtual_iface_binding_get(
        &self,
        th: usize,
        prop: &str,
    ) -> Option<&(String, Option<String>)> {
        if self.virtual_iface_bindings.is_empty() {
            return None;
        }
        if self.virtual_iface_bindings.capacity() <= 16 {
            return self
                .virtual_iface_bindings
                .iter()
                .find(|((h, p), _)| *h == th && p == prop)
                .map(|(_, v)| v);
        }
        self.virtual_iface_bindings.get(&(th, prop.to_string()))
    }

    /// Whether a concrete type-parameter binding string names a virtual interface.
    pub(super) fn bound_type_is_vif(&self, bound: &str) -> bool {
        let explicit = bound.trim_start().starts_with("virtual");
        let base = bound
            .trim_start_matches("virtual")
            .trim()
            .split(['#', '.'])
            .next()
            .unwrap_or("")
            .trim();
        (self.module.interfaces.contains(base)
            && (explicit
                || !(self.module.classes.contains_key(base)
                    || self.module.covergroups.contains_key(base))))
            || self
                .module
                .typedef_types
                .get(bound)
                .is_some_and(|dt| self.is_virtual_iface_type(dt))
            || bound.split_once("::").is_some_and(|(cls, leaf)| {
                self.class_local_typedef(cls, leaf)
                    .is_some_and(|dt| self.is_virtual_iface_type(dt))
            })
    }

    /// Classify a formal type `dt` of a method of `(handle, cname)` as:
    /// `Some(true)` = definitely a virtual interface in that specialization,
    /// `Some(false)` = definitely not a virtual interface,
    /// `None` = unresolved type reference / type parameter.
    pub(super) fn method_formal_vif_kind(
        &mut self,
        handle: usize,
        cname: &str,
        dt: &DataType,
    ) -> Option<bool> {
        let mut cur = self.typedef_chain_scoped(dt);
        if let DataType::TypeReference { name, .. } = cur
            && !name.has_scope()
            && let Some(lt) = self.class_local_typedef(cname, &name.name.name)
        {
            cur = self.typedef_chain_scoped(lt);
        }
        match cur {
            DataType::Interface { .. } => Some(true),
            DataType::TypeReference { name, .. } => {
                let tn = name.name.name.as_str();
                if self.module.interfaces.contains(tn) {
                    return Some(
                        !(self.module.classes.contains_key(tn)
                            || self.module.covergroups.contains_key(tn)),
                    );
                }
                if self.module.classes.contains_key(tn)
                    || self.module.covergroups.contains_key(tn)
                    || self.module.enum_members.contains_key(tn)
                    || self.module.typedefs.contains_key(tn)
                {
                    return Some(false);
                }
                if !self.class_member_names().params.contains(tn) {
                    return None;
                }
                let tn = name.name.name.clone();
                let cur_owned = cur.clone();
                let bound = if handle == 0 {
                    self.type_param_concrete_in(&cur_owned, cname)
                        .or_else(|| self.resolve_type_param_with(&tn, &self.current_spec))
                } else {
                    self.this_stack.push(Some(handle));
                    let saved_spec = self.current_spec.take();
                    let b = self.type_param_concrete_in(&cur_owned, cname).or_else(|| {
                        let sp = self
                            .heap
                            .get(handle)
                            .and_then(|o| o.as_ref())
                            .and_then(|i| i.spec().cloned());
                        self.resolve_type_param_with(&tn, &sp)
                    });
                    self.current_spec = saved_spec;
                    self.this_stack.pop();
                    b
                };
                bound.and_then(|b| self.bound_type_is_vif(&b).then_some(true))
            }
            _ => Some(false),
        }
    }

    /// Bind an out/inout actual to interface instance `inst`.
    pub(super) fn vif_bind_actual(&mut self, caller: &Expression, inst: &str) {
        let synth = Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: inst.to_string(),
                        span: crate::ast::Span::dummy(),
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span: crate::ast::Span::dummy(),
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            crate::ast::Span::dummy(),
        );
        self.bind_static_vif(caller, &synth);
        let _ = self.try_bind_virtual_iface(caller, &synth);
    }

    /// §13.5.2 / §25.9 (#1848): output/inout writeback binds the caller actual
    /// (including a class property `c.vif`) using either the callee's tracked
    /// alias or a non-zero virtual-interface token stored in `value`, and
    /// replaces an old binding with null when explicitly cleared. A zero-valued
    /// non-vif actual retains ordinary value semantics.
    pub(super) fn vif_writeback(
        &mut self,
        caller: &Expression,
        value: &Value,
        bound: Option<&str>,
    ) {
        let eff_bound: Option<String> = bound
            .filter(|b| !b.is_empty())
            .map(str::to_string)
            .or_else(|| {
                value
                    .to_u64()
                    .filter(|&t| t != 0)
                    .and_then(|t| self.iface_by_token(t))
                    .map(str::to_string)
            });
        if let Some(inst) = eff_bound {
            self.vif_bind_actual(caller, &inst);
        } else if bound == Some("")
            || (bound.is_none() && value.to_u64() == Some(0) && self.vif_operand(caller).is_some())
        {
            let null = Expression::new(ExprKind::Null, caller.span);
            self.bind_static_vif(caller, &null);
            self.try_bind_virtual_iface(caller, &null);
        }
        self.assign_value(caller, value);
    }

    /// Every static property some class declares as a virtual interface or
    /// through a type parameter, collections excluded (built on first use).
    pub(super) fn vif_capable_static_set(&self) -> &HashSet<String> {
        self.vif_capable_statics.get_or_init(|| {
            let mut out: HashSet<String> = HashSet::default();
            for cd in self.module.classes.values() {
                for sp in cd.static_properties.iter() {
                    if Self::static_is_vif_capable(cd, sp) {
                        out.insert(sp.clone());
                    }
                }
            }
            out
        })
    }

    /// Whether static property `sp` of `cd` can hold a virtual interface:
    /// declared one, or typed by a type parameter (not a collection of it).
    pub(super) fn static_is_vif_capable(cd: &super::elaborate::ElaboratedClass, sp: &str) -> bool {
        if cd.static_collections.iter().any(|(n, ..)| n == sp)
            || cd.static_fixed_arrays.iter().any(|(n, ..)| n == sp)
        {
            return false;
        }
        cd.virtual_iface_properties.contains_key(sp)
            || matches!(cd.property_types.get(sp),
                Some(DataType::TypeReference { name, dimensions, .. })
                    if dimensions.is_empty() && cd.type_param_names.contains(&name.name.name))
    }

    /// Every static fixed array of virtual interfaces some class declares.
    pub(super) fn static_vif_array_name_set(&self) -> HashSet<String> {
        self.module
            .classes
            .values()
            .flat_map(|cd| {
                cd.static_fixed_arrays
                    .iter()
                    .filter(|(n, ..)| cd.virtual_iface_properties.contains_key(n))
                    .map(|(n, ..)| n.clone())
            })
            .collect()
    }

    /// The name an element select `a[i]` / `C::a[i]` / `o.a[i]` selects from.
    pub(super) fn selected_leaf(lv: &Expression) -> Option<&str> {
        match &lv.kind {
            ExprKind::Ident(h) => h
                .path
                .last()
                .filter(|s| s.selects.len() == 1)
                .map(|s| s.name.name.as_str()),
            ExprKind::Index { expr, .. } => match &expr.kind {
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                ExprKind::MemberAccess(bx_member_access9) => { let member = &bx_member_access9.member; Some(member.name.as_str()) },
                _ => None,
            },
            _ => None,
        }
    }

    /// Is `lv` one element of a static fixed array of virtual interfaces —
    /// `Cls::pa[i]`, or `pa[i]` in a method of its class?
    pub(super) fn static_vif_array_elem(&self, lv: &Expression) -> bool {
        // (class scope or None for a bare name, member, select count)
        let (scope, member, nsel): (Option<&str>, &str, usize) = match &lv.kind {
            ExprKind::Ident(h) => match h.path.as_slice() {
                [c, seg] if c.selects.is_empty() => (
                    Some(c.name.name.as_str()),
                    seg.name.name.as_str(),
                    seg.selects.len(),
                ),
                [seg] => (None, seg.name.name.as_str(), seg.selects.len()),
                _ => return false,
            },
            ExprKind::Index { expr, .. } => match &expr.kind {
                ExprKind::Ident(h) => match h.path.as_slice() {
                    [c, seg] if c.selects.is_empty() && seg.selects.is_empty() => {
                        (Some(c.name.name.as_str()), seg.name.name.as_str(), 1)
                    }
                    [seg] if seg.selects.is_empty() => (None, seg.name.name.as_str(), 1),
                    _ => return false,
                },
                ExprKind::MemberAccess(bx_member_access10) => { let (o, member) = (&bx_member_access10.expr, &bx_member_access10.member); match &o.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                        (Some(h.path[0].name.name.as_str()), member.name.as_str(), 1)
                    }
                    _ => return false,
                } },
                _ => return false,
            },
            _ => return false,
        };
        if nsel != 1 {
            return false;
        }
        let cls = match scope {
            Some(c) if self.module.classes.contains_key(c) => c.to_string(),
            Some(_) => return false,
            None => {
                if self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(member))
                {
                    return false;
                }
                match self.class_context_stack.last() {
                    Some(Some(c)) => c.clone(),
                    _ => return false,
                }
            }
        };
        let Some((decl, _)) = self.class_vif_decl(&cls, member) else {
            return false;
        };
        self.module
            .classes
            .get(decl)
            .is_some_and(|cd| cd.static_fixed_arrays.iter().any(|(n, ..)| n == member))
    }

    /// Could the assignment target `lv` be a static property holding a
    /// virtual interface (see `bind_static_vif`)? A name test only.
    pub(super) fn static_vif_target_possible(&self, lv: &Expression) -> bool {
        let leaf = match &lv.kind {
            // `C::p` and `pkg::C::p` (§8.3.6-1, §26.3) both name a static
            // property; the leaf is the property either way.
            ExprKind::Ident(h) if h.path.len() <= 3 => h.path.last().map(|s| s.name.name.as_str()),
            ExprKind::MemberAccess(bx_member_access11) => { let member = &bx_member_access11.member; Some(member.name.as_str()) },
            _ => None,
        };
        leaf.is_some_and(|l| self.vif_capable_static_set().contains(l))
    }

    /// §25.9/§8.9: `S::spv = pi`, `spv = x` in a method, `one = v` in
    /// `G#(virtual pif)`: a STATIC property holding a virtual interface binds
    /// per class / specialization (`static_vif_bindings`). The value
    /// assignment still runs.
    #[inline(always)]
    pub(super) fn bind_static_vif(&mut self, lvalue: &Expression, rvalue: &Expression) {
        // One byte on the per-assignment path: start-up clears it when no
        // class declares a static that can hold a virtual interface.
        if self.may_bind_static_vif {
            self.bind_static_vif_slow(lvalue, rvalue);
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn bind_static_vif_slow(&mut self, lvalue: &Expression, rvalue: &Expression) {
        // §25.10/§8.9: an element of a STATIC fixed array of virtual
        // interfaces (`S::pa[1] = bus`, `pa[i] = bus` in a static method)
        // binds in its class cell; the value paths that store the element
        // run first and never reach the binding.
        if !self.static_vif_array_names.is_empty()
            && Self::selected_leaf(lvalue).is_some_and(|n| self.static_vif_array_names.contains(n))
            && self.static_vif_array_elem(lvalue)
        {
            let _ = self.try_bind_virtual_iface(lvalue, rvalue);
            return;
        }
        if self.vif_capable_static_set().is_empty() {
            return;
        }
        if !matches!(
            &rvalue.kind,
            ExprKind::Null
                | ExprKind::Ident(_)
                | ExprKind::MemberAccess(_)
                | ExprKind::Index { .. }
        ) || !self.static_vif_target_possible(lvalue)
        {
            return;
        }
        let Some(key) = self.static_vif_key(lvalue) else {
            return;
        };
        if matches!(&rvalue.kind, ExprKind::Null) {
            self.static_vif_bindings.remove(&key);
        } else if let Some(nm) = self.resolve_vif_rhs_name_strict(rvalue) {
            // A bound formal may still have an opaque zero value. Its
            // interface identity takes priority over that representation.
            if let Some(leaf) = key.rsplit("::").next() {
                self.static_vif_names.insert(leaf.to_string());
            }
            self.static_vif_bindings.insert(key, nm);
        } else {
            let null_variable = match &rvalue.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    let raw = h.path[0].name.name.as_str();
                    !self.is_interface_instance(raw)
                        && self
                            .module
                            .var_decl_types
                            .get(self.vif_variable_name(raw).as_ref())
                            .is_some_and(|dt| self.is_virtual_iface_type(dt))
                        && self.eval_scalar_self(rvalue) == Some(0)
                }
                _ => false,
            };
            if null_variable || self.vif_operand(rvalue) == Some(None) {
                self.static_vif_bindings.remove(&key);
            }
        }
    }

    /// §8.9: the static storage key of the static class property `e` names
    /// — bare inside a method of its class (no local, no instance property
    /// shadowing it), `C::p`, `C#(args)::p`, `alias_t::p`, or `obj.p` — or
    /// None. Gated on the property name: only a name some class declares
    /// static gets past the first check.
    pub(super) fn static_vif_key(&self, e: &Expression) -> Option<String> {
        let names = self.class_member_names();
        let static_name = |n: &str| names.static_or_param.contains(n);
        let class_head = |c: &str| -> Option<(String, Option<(String, String)>)> {
            if self.local_stack.last().is_some_and(|l| l.contains_key(c))
                || self.signal_name_to_id.contains_key(c)
            {
                return None;
            }
            if self.module.classes.contains_key(c) {
                return Some((c.to_string(), None));
            }
            // A type parameter or a typedef (§8.25.1, §6.18).
            if self.class_member_names().scope_prefixes.contains(c) {
                let (b, sig) = self.resolve_class_scope_prefix(c)?;
                return Some((b.clone(), sig.map(|s| (b, s))));
            }
            None
        };
        let keyed = |cls: &str, spec: Option<(String, String)>, p: &str| -> Option<String> {
            // §8.13: a nearer instance declaration hides an ancestor's static.
            let mut owner = Some(cls);
            while let Some(name) = owner {
                let cd = self.module.classes.get(name)?;
                if cd.properties.contains_key(p) || cd.virtual_iface_properties.contains_key(p) {
                    if !cd.static_properties.contains(p) {
                        return None;
                    }
                    break;
                }
                owner = cd.extends.as_deref();
            }
            let k = self.static_prop_key_spec(cls, p, spec.as_ref())?;
            // A class constant is no variable.
            let decl = k.rsplit_once("::")?.0.split('#').next()?;
            self.module
                .classes
                .get(decl)
                .is_some_and(|cd| cd.static_properties.contains(p))
                .then_some(k)
        };
        match &e.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                match h.path.as_slice() {
                    [seg] => {
                        let n = seg.name.name.as_str();
                        if !static_name(n)
                            || self.local_stack.last().is_some_and(|l| l.contains_key(n))
                        {
                            return None;
                        }
                        let ctx = match self
                            .this_stack
                            .last()
                            .copied()
                            .flatten()
                            .filter(|&h| h != 0)
                        {
                            Some(th) => {
                                let inst = self.heap.get(th)?.as_ref()?;
                                if inst.contains_prop(n) {
                                    return None;
                                }
                                inst.class_name.to_string()
                            }
                            None => self.class_context_stack.last().cloned().flatten()?,
                        };
                        keyed(&ctx, None, n)
                    }
                    [head, prop] => {
                        let p = prop.name.name.as_str();
                        if !static_name(p) {
                            return None;
                        }
                        if let Some((cls, spec)) = class_head(&head.name.name) {
                            return keyed(&cls, spec, p);
                        }
                        let oh = self.eval_ident_handle(&head.name.name)?;
                        let inst = self.heap.get(oh)?.as_ref()?;
                        keyed(&inst.class_name, inst.spec().cloned(), p)
                    }
                    [_pkg, cls_seg, prop] => {
                        // §26.3: `pkg::C::p` — the parser keeps the package as
                        // a leading path segment, so the class is the MIDDLE
                        // segment and the property the last.
                        let p = prop.name.name.as_str();
                        if !static_name(p) {
                            return None;
                        }
                        let (cls, spec) = class_head(&cls_seg.name.name)?;
                        keyed(&cls, spec, p)
                    }
                    _ => None,
                }
            }
            ExprKind::MemberAccess(bx_member_access12) => {let (expr, member) = (&bx_member_access12.expr, &bx_member_access12.member);
                let p = member.name.as_str();
                if !static_name(p) {
                    return None;
                }
                match &expr.kind {
                    ExprKind::Specialization(_bx_specialization) => {
                        let spec = self.resolve_call_spec_params(
                            Self::extract_call_spec(expr),
                            &self.current_spec,
                        )?;
                        keyed(&spec.0.clone(), Some(spec), p)
                    }
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                        if let Some((cls, spec)) = class_head(&h.path[0].name.name) {
                            return keyed(&cls, spec, p);
                        }
                        let oh = self.eval_ident_handle(&h.path[0].name.name)?;
                        let inst = self.heap.get(oh)?.as_ref()?;
                        keyed(&inst.class_name, inst.spec().cloned(), p)
                    }
                    ExprKind::This => {
                        let th = self.this_stack.last().copied().flatten()?;
                        let inst = self.heap.get(th)?.as_ref()?;
                        keyed(&inst.class_name, inst.spec().cloned(), p)
                    }
                    // §26.3: `pkg::C::p` — the class head is itself a member
                    // access whose OUTERMOST member names the class, the same
                    // head `extract_call_spec` reads for `pkg::C#(args)::p`.
                    // The READ side parses this way; the write side keeps the
                    // package as a leading Ident path segment (arm above).
                    ExprKind::MemberAccess(bx_member_access13) => { let head = &bx_member_access13.member; match class_head(&head.name) {
                        Some((cls, spec)) => keyed(&cls, spec, p),
                        None => None,
                    } },
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The interface instance a static virtual-interface property `e` names
    /// is bound to (see `static_vif_bindings`).
    pub(super) fn static_vif_binding(&self, e: &Expression) -> Option<String> {
        if self.static_vif_bindings.is_empty() {
            return None;
        }
        let k = self.static_vif_key(e)?;
        self.static_vif_bindings.get(&k).cloned()
    }

    pub(super) fn resolve_vif_rhs_name_strict(&self, rvalue: &Expression) -> Option<String> {
        if self.vif_tokens_stored
            && let Some((bound, _)) = self.vif_member_operand(rvalue)
        {
            return bound;
        }
        if !self.vif_rhs_possible(rvalue) {
            return None;
        }
        // `iface.member` where the dotted name is a real SIGNAL is a value
        // read, not a modport view — `dd1 = u.d` must not classify dd1 as a
        // vif (a modport view is never a signal).
        let dotted: Option<String> = match &rvalue.kind {
            ExprKind::Ident(h) if h.path.len() == 2 => {
                Some(format!("{}.{}", h.path[0].name.name, h.path[1].name.name))
            }
            ExprKind::MemberAccess(bx_member_access14) => {let (expr, member) = (&bx_member_access14.expr, &bx_member_access14.member);
                if let ExprKind::Ident(bh) = &expr.kind {
                    if bh.path.len() == 1 {
                        Some(format!("{}.{}", bh.path[0].name.name, member.name))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(d) = dotted {
            if self.signal_name_to_id.contains_key(d.as_str())
                || self.sig_contains_key(&d)
                || self.has_array_entry(&d)
                || self.module.arrays_2d.contains_key(&d)
                || self.module.arrays_nd.contains_key(&d)
                || self.has_dynamic_array(&d)
                || self.has_queue_var(&d)
                || self.has_assoc_entry(&d)
                || self
                    .module
                    .var_decl_types
                    .get(&d)
                    .is_some_and(|dt| !self.is_virtual_iface_type(dt))
            {
                return None;
            }
        }
        self.resolve_vif_rhs_name(rvalue)
            .filter(|n| self.is_interface_instance(n))
    }

    /// Object owning a virtual-interface property written as `obj.vif`: a
    /// local, else (inside a method) a property of `this` — a config_db
    /// output actual `cfg.vif` names one — else a module variable or a static.
    pub(super) fn vif_owner_handle(&self, obj: &str) -> usize {
        let v = self
            .local_stack
            .last()
            .and_then(|l| l.get(obj).cloned())
            .or_else(|| {
                let h = self.this_stack.last().copied().flatten()?;
                self.heap.get(h)?.as_ref()?.read_prop(obj).cloned()
            })
            .or_else(|| self.get_signal_value_by_name(obj));
        match v.and_then(|x| x.to_u64()) {
            Some(h) => h as usize,
            None => self.eval_ident_handle(obj).unwrap_or(0),
        }
    }

    fn vif_member_leaf(&self, name: &str) -> bool {
        !self.module.interfaces.is_empty()
            && self
                .vif_member_leaves
                .get_or_init(|| {
                    let mut leaves = HashSet::default();
                    let types = self.module.var_decl_types.as_map();
                    for (name, dt) in types.iter() {
                        if let Some((_, leaf)) = name.rsplit_once('.')
                            && Self::dt_is_virtual_iface(dt, &self.module)
                        {
                            leaves.insert(leaf.to_string());
                        }
                        self.collect_vif_member_leaves(dt, &mut leaves);
                    }
                    // The members of an element of an array of structures
                    // have no declaration of their own.
                    for (_, dt) in self.module.typedef_types.iter() {
                        self.collect_vif_member_leaves(dt, &mut leaves);
                    }
                    leaves
                })
                .contains(name)
    }

    fn collect_vif_member_leaves(&self, dt: &DataType, leaves: &mut HashSet<String>) {
        let DataType::Struct(su) = dt else {
            return;
        };
        for member in &su.members {
            if Self::dt_is_virtual_iface(&member.data_type, &self.module) {
                leaves.extend(member.declarators.iter().map(|d| d.name.name.clone()));
            }
            self.collect_vif_member_leaves(&member.data_type, leaves);
        }
    }

    // §25.9, §7.2: unpacked struct members are individual signals. Store
    // the interface token there so a whole-struct copy also copies the handle.
    fn vif_member_store(&self, e: &Expression) -> Option<(String, Option<String>)> {
        let (name, cell) = self.vif_member_cell(e)?;
        let types = &self.module.var_decl_types;
        let dt = (types.get(&cell).or_else(|| types.get(&name)))
            .or_else(|| self.flat_path_type_ref(&cell))?;
        if self.has_array_entry(&cell)
            || self.module.arrays_2d.contains_key(&cell)
            || self.module.arrays_nd.contains_key(&cell)
            || self.vif_collection_sized_at_run_time(&cell)
            || cell != name && self.get_signal_value_by_name(&cell).is_none()
        {
            return None;
        }
        match self.typedef_chain_scoped(dt) {
            DataType::Interface { modport, .. } => {
                Some((cell, modport.as_ref().map(|mp| mp.name.clone())))
            }
            _ if self.is_virtual_iface_type(dt) => Some((cell, None)),
            _ => None,
        }
    }

    /// The member of an unpacked structure that `e` names, if a virtual
    /// interface may be one of that name: its own name, and that of what `e`
    /// selects (`s.x` and `s[1].x[0]` of `struct {virtual ifc x[2];} s[2]`).
    fn vif_member_cell(&self, e: &Expression) -> Option<(String, String)> {
        let mut member = e;
        while let ExprKind::Index { expr, .. } = &member.kind {
            member = expr;
        }
        let leaf = match &member.kind {
            ExprKind::Ident(h) if h.path.len() > 1 => h.path.last()?.name.name.as_str(),
            ExprKind::MemberAccess(bx_member_access15) => { let member = &bx_member_access15.member; member.name.as_str() },
            _ => return None,
        };
        if !self.vif_member_leaf(leaf) {
            return None;
        }
        let mut root = member;
        let root = loop {
            match &root.kind {
                ExprKind::Index { expr, .. } | ExprKind::Paren(expr) => root = expr,
                ExprKind::MemberAccess(m) => root = &m.expr,
                ExprKind::Ident(h) => break &h.path.first()?.name.name,
                _ => return None,
            }
        };
        if self.frame_get(root).is_some() {
            return None;
        }
        let (mut path, mut cell) = (Vec::new(), String::new());
        self.vif_member_path(e, &mut path, &mut cell)?;
        let flat = Self::hier_ident_expr(path, e.span);
        let ExprKind::Ident(h) = &flat.kind else {
            return None;
        };
        let name = self.resolve_hier_name(h).into_owned();
        let written = h
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let cell = if cell == written {
            name.clone()
        } else if let Some(scope) = name.strip_suffix(written.as_str()) {
            format!("{scope}{cell}")
        } else {
            // A member of an element of an array of structures is known by
            // its full name only.
            let flat = Self::flat_name_ident(cell, e.span);
            let ExprKind::Ident(h) = &flat.kind else {
                return None;
            };
            self.resolve_hier_name(h).into_owned()
        };
        self.frame_get(&cell).is_none().then_some((name, cell))
    }

    /// The members that `e` names, without the indices, and the same with
    /// each index's value.
    fn vif_member_path(
        &self,
        e: &Expression,
        path: &mut Vec<crate::ast::expr::HierPathSegment>,
        cell: &mut String,
    ) -> Option<()> {
        use std::fmt::Write;
        match &e.kind {
            ExprKind::Paren(inner) => self.vif_member_path(inner, path, cell)?,
            ExprKind::Ident(h) if h.root.is_none() => {
                for seg in &h.path {
                    if !cell.is_empty() {
                        cell.push('.');
                    }
                    cell.push_str(&seg.name.name);
                    for select in &seg.selects {
                        write!(cell, "[{}]", self.eval_scalar_self(select)?).ok()?;
                    }
                    path.push(crate::ast::expr::HierPathSegment {
                        selects: Vec::new(),
                        ..seg.clone()
                    });
                }
            }
            ExprKind::MemberAccess(m) => {
                self.vif_member_path(&m.expr, path, cell)?;
                write!(cell, ".{}", m.member.name).ok()?;
                path.push(crate::ast::expr::HierPathSegment {
                    name: m.member.clone(),
                    selects: Vec::new(),
                    scoped: false,
                });
            }
            ExprKind::Index { expr, index } => {
                self.vif_member_path(expr, path, cell)?;
                write!(cell, "[{}]", self.eval_scalar_self(index)?).ok()?;
            }
            _ => return None,
        }
        Some(())
    }

    fn vif_member_operand(&self, e: &Expression) -> Option<(Option<String>, Option<String>)> {
        let (name, modport) = self.vif_member_store(e)?;
        let bound = self.get_signal_value_by_name(&name)
            .and_then(|v| v.to_u64())
            .and_then(|token| self.iface_by_token(token))
            .map(str::to_string);
        Some((bound, modport))
    }

    /// §25.9: whether this design can hold a virtual-interface object at all.
    ///
    /// Every virtual-interface form — a `virtual <iface>` variable, a class
    /// property, a task formal — names a declared interface, so with none
    /// elaborated no assignment can be a binding and the probes below are
    /// pure overhead. `elab.interfaces` is the complete registry of interface
    /// definitions (core registers each `Definition::Interface` there), which
    /// is what makes the emptiness test a sound gate; `vif_nd_elem_lvalue`
    /// already relies on it.
    #[inline]
    pub(super) fn any_vif_possible(&self) -> bool {
        !self.module.interfaces.is_empty()
    }

    /// §23.6, §25.9: the storage name of the module-scope variable that the
    /// hierarchical name `segs` (`top.vif`, `$root.top.vif`, `hb.v`,
    /// `top.hb.v`) names, when that variable is a virtual interface. The
    /// design's variables are stored under their instance-relative dotted
    /// names (`hb.v`), and a hierarchical name reaches any of them. A frame
    /// local named like the head keeps the name its own, and a member of a
    /// structure variable (`b.link`) is not such a name.
    pub(super) fn hier_vif_var_name(&self, segs: &[&str]) -> Option<String> {
        let mut segs = segs;
        if segs.first() == Some(&"$root") {
            segs = &segs[1..];
        }
        if segs.len() >= 2 && segs[0] == self.module.name.as_str() {
            segs = &segs[1..];
        }
        let head = *segs.first()?;
        if self.local_stack.last().is_some_and(|f| f.contains_key(head)) {
            return None;
        }
        // A prefix that is itself a variable makes this a member select of
        // that variable (`b.link` of a structure `b`), not a hierarchical
        // name; those keep their own handling.
        if (1..segs.len()).any(|i| {
            self.module
                .var_decl_types
                .contains_key(&segs[..i].join("."))
        }) {
            return None;
        }
        let flat = segs.join(".");
        self.module
            .var_decl_types
            .get(&flat)
            .filter(|dt| self.is_virtual_iface_type(dt))?;
        Some(flat)
    }

    /// §23.6, §25.9: a member reached through a virtual-interface variable
    /// that is named hierarchically (`hb.v.d`, `top.vif.d`,
    /// `$root.top.vif.d`): the longest prefix that names a bound variable is
    /// replaced by its interface instance (`x.d`).
    pub(super) fn hier_vif_member_name(&self, hier: &HierarchicalIdentifier) -> Option<String> {
        if self.viface_var_aliases.is_empty()
            || hier.root.is_some()
            || hier.path.len() < 3
            || hier.path.iter().any(|s| !s.selects.is_empty())
        {
            return None;
        }
        let segs: Vec<&str> = hier.path.iter().map(|s| s.name.name.as_str()).collect();
        (2..segs.len()).rev().find_map(|k| {
            let bound = self
                .hier_vif_var_name(&segs[..k])
                .and_then(|v| self.viface_var_aliases.get(&v))?;
            Some(format!("{}.{}", bound, segs[k..].join(".")))
        })
    }

    /// §23.6, §25.9: `top.vif = a;` (from any instance) and `hb.v = a;` name
    /// a virtual-interface variable hierarchically; the assignment binds it
    /// exactly as the bare `vif = a;` in its own module does. Returns the
    /// lvalue with the hierarchical name replaced by the variable's storage
    /// name (an element select on it is kept), or `None` when the lvalue is
    /// not such a name. Before this, the plain value store wrote the
    /// interface's bits into the variable: `top.vif == null` read x and
    /// `vif.d` reached nothing.
    pub(super) fn hier_vif_lvalue(&self, lvalue: &Expression) -> Option<Expression> {
        match &lvalue.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() >= 2
                    && h.path[..h.path.len() - 1].iter().all(|s| s.selects.is_empty()) =>
            {
                let segs: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                let flat = self.hier_vif_var_name(&segs)?;
                let mut bare = h.clone();
                let last = bare.path.pop()?;
                bare.path.clear();
                bare.path.push(last);
                bare.path[0].name.name = flat;
                bare.cached_resolved_name = crate::ast::cache::NameCache::new();
                bare.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                Some(Expression::new(ExprKind::Ident(bare), lvalue.span))
            }
            ExprKind::Index { expr, index } => {
                let inner = self.hier_vif_lvalue(expr)?;
                Some(Expression::new(
                    ExprKind::Index {
                        expr: Box::new(inner),
                        index: index.clone(),
                    },
                    lvalue.span,
                ))
            }
            _ => None,
        }
    }

    pub(super) fn bind_vif_member(&mut self, lvalue: &Expression, rvalue: &Expression) -> bool {
        if !self.any_vif_possible() {
            return false;
        }
        let Some((name, _)) = self.vif_member_store(lvalue) else {
            return false;
        };
        let bound = if let ExprKind::Call(_bx_call2) = &rvalue.kind {
            let value = self.eval_expr(rvalue);
            value
                .to_u64()
                .and_then(|token| self.iface_by_token(token))
                .map(str::to_string)
        } else if let Some(bound) = self.vif_operand(rvalue) {
            bound
        } else {
            self.resolve_vif_rhs_name_strict(rvalue)
        };
        let token = bound.as_deref().map_or(0, Self::iface_handle_token);
        self.vif_tokens_stored |= bound.is_some();
        self.set_signal_value_by_name(&name, Value::from_u64(token, 32));
        true
    }

    pub(super) fn try_bind_virtual_iface_inner(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        // LRM §25.9: a PLAIN variable declared `virtual <iface>` (a
        // block-local `virtual bus_if vif;` or a module-scope one — not
        // a class property, which the (handle, prop) binding below
        // owns) assigned an interface instance is a name alias, not a
        // value copy: record `vif -> bus` in `viface_var_aliases` so
        // subsequent `vif.member` reads/writes and `vif.f()` calls
        // dispatch to the bound instance. `vif = null` clears it.
        if let ExprKind::Ident(h) = &lvalue.kind {
            if h.path.len() == 1 && h.path[0].selects.is_empty() {
                let storage = self.vif_variable_name(&h.path[0].name.name);
                let name = storage.as_ref();
                let is_viface_var = self
                    .module
                    .var_decl_types
                    .get(name)
                    .is_some_and(|dt| self.is_virtual_iface_type(dt))
                    || self.vif_frame_alias(name).is_some();
                // A same-named class vif PROPERTY written bare inside a
                // method takes the binding path below, not the var alias.
                let shadows_class_prop = is_viface_var
                    && !self
                        .local_stack
                        .last()
                        .is_some_and(|f| f.contains_key(name))
                    && self
                        .this_stack
                        .last()
                        .copied()
                        .flatten()
                        .and_then(|hd| self.heap.get(hd).and_then(|o| o.as_ref()))
                        .is_some_and(|i| self.class_vif_decl(&i.class_name, name).is_some());
                if is_viface_var && !shadows_class_prop {
                    // §25.10: whole-array binding (`vifs = interfaces`). Each
                    // virtual-interface element is an independent alias to the
                    // corresponding structural interface instance.
                    if !self.has_dynamic_array(name)
                        && !self.has_queue_var(name)
                        && let Some((lo, hi, _)) = self.array_bounds_opt(name)
                        && lo <= hi
                    {
                        let lhs_dims = self.module.unpacked_decl_dims.get(name)
                            .and_then(|dims| dims.first()).copied()
                            .unwrap_or_else(|| if self.module.descending_arrays.contains(name) {
                                (hi, lo)
                            } else { (lo, hi) });
                        let rhs = match &rvalue.kind {
                            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                                let base = &h.path[0].name.name;
                                let bounds = self.module.unpacked_decl_dims.get(base)
                                    .and_then(|dims| dims.first()).copied().unwrap_or(lhs_dims);
                                Some((base, bounds))
                            }
                            ExprKind::RangeSelect(__z)
                                if matches!(&**__z, RangeSelectData { kind: RangeKind::Constant, .. }) =>
                            {
                                let (expr, left, right) = (&__z.expr, &__z.left, &__z.right);
                                if let ExprKind::Ident(h) = &expr.kind
                                    && h.path.len() == 1 && h.path[0].selects.is_empty()
                                {
                                    let l = self.eval_expr(left).to_i64();
                                    let r = self.eval_expr(right).to_i64();
                                    l.zip(r).map(|dims| (&h.path[0].name.name, dims))
                                } else { None }
                            }
                            _ => None,
                        };
                        if let Some((base, (left, right))) = rhs
                            && left.abs_diff(right) == lo.abs_diff(hi)
                        {
                            let targets: Vec<_> = (lo..=hi).map(|idx| {
                                let offset = idx.abs_diff(lhs_dims.0) as i64;
                                let actual = if left <= right { left + offset } else { left - offset };
                                format!("{base}[{actual}]")
                            }).collect();
                            if !targets.is_empty()
                                && targets.iter().all(|target| self.is_interface_instance(target))
                            {
                                for (idx, target) in (lo..=hi).zip(targets) {
                                    self.vif_tokens_stored = true;
                                    self.set_signal_value_by_name(
                                        &format!("{name}[{idx}]"),
                                        Value::from_u64(Self::iface_handle_token(&target), 32),
                                    );
                                }
                                return true;
                            }
                        }
                    }
                    // §7.6/§25.10: aggregate assignment copies the element
                    // stores; it must not take the scalar-null fallback.
                    // A collection FORMAL or subroutine local lives under
                    // its per-call store (`@f#7`): `f = new[2]` on a vif
                    // array formal took the scalar path and the array
                    // never grew (#925).
                    let store = self.dyn_name_lookup(name).unwrap_or(name);
                    if self.has_array_entry(store)
                        || self.has_dynamic_array(store)
                        || self.has_assoc_entry(store)
                        || self.has_queue_var(store)
                    {
                        return false;
                    }
                    // A subroutine LOCAL `virtual ifc lv;` (the top frame owns
                    // the name) binds in the frame's alias map, which travels
                    // with the process context across a park. The global map
                    // is keyed by the bare name only: two class tasks each
                    // holding a local `lv` bound to different interfaces and
                    // interleaved on delays saw each other's binding (a1's
                    // `lv.id` read a2's interface after a2's task had run).
                    let frame_local = self
                        .local_stack
                        .last()
                        .is_some_and(|f| f.contains_key(name))
                        && !self.local_iface_aliases.is_empty();
                    if matches!(&rvalue.kind, ExprKind::Null) {
                        // Clear the alias, then FALL THROUGH so the normal
                        // value path stores the null handle — keeping a
                        // later `vif == null` true.
                        if frame_local {
                            if let Some(f) = self.local_vif_frame_mut() {
                                f.bindings.insert(name.to_string(), String::new());
                            }
                        } else {
                            self.viface_var_aliases.remove(name);
                        }
                    } else if matches!(&rvalue.kind, ExprKind::Call(_)) {
                        // `vd = mgr.get_vif();` — run the call; the callee's
                        // return recorded the bound instance (see the Return
                        // arm). Without this, accessor-style getters returned
                        // only the sentinel and the alias was lost.
                        self.last_vif_return = None;
                        self.pending_vif_return = None;
                        let v = self.eval_expr(rvalue);
                        let pending = self.pending_vif_return.take();
                        let returned = self.last_vif_return.take().or(pending).or_else(|| {
                            v.to_u64()
                                .and_then(|token| self.iface_by_token(token))
                                .map(str::to_string)
                        });
                        if let Some(bound) = returned {
                            if frame_local {
                                if let Some(f) = self.local_vif_frame_mut() {
                                    f.bindings.insert(name.to_string(), bound);
                                }
                            } else {
                                self.viface_var_aliases.insert(name.to_string(), bound);
                            }
                        } else if frame_local {
                            if let Some(f) = self.local_vif_frame_mut() {
                                f.bindings.insert(name.to_string(), String::new());
                            }
                        } else {
                            self.viface_var_aliases.remove(name);
                        }
                        self.assign_value(lvalue, &v);
                        return true;
                    } else if let Some(bound) = self.resolve_vif_rhs_name(rvalue) {
                        // Only a resolved interface INSTANCE (directly, or
                        // through another vif's current binding) may bind.
                        if self.is_interface_instance(&bound) {
                            let name = name.to_string();
                            // Store the instance's handle token as the
                            // variable's VALUE too, so `vif != null`
                            // existence checks pass.
                            let token = Self::iface_handle_token(&bound);
                            if frame_local {
                                if let Some(f) = self.local_vif_frame_mut() {
                                    f.bindings.insert(name, bound);
                                }
                            } else {
                                self.viface_var_aliases.insert(name, bound);
                            }
                            self.assign_value(lvalue, &Value::from_u64(token, 32));
                            return true;
                        }
                    }
                    // §25.9: copying an unbound handle replaces the previous
                    // binding with null, rather than leaving a stale alias.
                    if !matches!(rvalue.kind, ExprKind::Null) {
                        let value = if self.vif_operand(rvalue) == Some(None) {
                            Value::zero(32)
                        } else {
                            self.eval_expr(rvalue)
                        };
                        if frame_local {
                            if let Some(f) = self.local_vif_frame_mut() {
                                f.bindings.insert(name.to_string(), String::new());
                            }
                        } else {
                            self.viface_var_aliases.remove(name);
                        }
                        self.assign_value(lvalue, &value);
                        return true;
                    }
                }
            }
        }
        // §8.25, §25.10: a specialized static collection carries the
        // interface token in its element just like a queue of interfaces.
        if let ExprKind::Index { expr, .. } = &lvalue.kind
            && let ExprKind::MemberAccess(m) = &expr.kind
            && m.scoped
            && let Some((class, _)) = Self::extract_call_spec(&m.expr)
            && self.member_is_static_coll(&class, &m.member.name)
            && let Some(bound) = self.resolve_vif_rhs_name_strict(rvalue)
        {
            self.vif_tokens_stored = true;
            self.assign_value(lvalue, &Value::from_u64(Self::iface_handle_token(&bound), 32));
            return true;
        }
        // §25.10: ELEMENT-wise binding of a module/block-scope vif ARRAY —
        // `varr[0] = b0;`. Only the whole-array form was recorded, so the
        // per-element alias `indexed_iface_alias_for` looks up never existed:
        // the bind silently became a value copy and every later
        // `varr[0].data` access read x.
        // An element of an array of several dimensions (`varr[1][0]`) has the
        // same store.
        if let ExprKind::Index { expr: base, .. } = &lvalue.kind {
            let mut base = base;
            while let ExprKind::Index { expr, .. } = &base.kind {
                base = expr;
            }
            if let ExprKind::Ident(h) = &base.kind {
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    let name = h.path[0].name.name.as_str();
                    if self
                        .module
                        .var_decl_types
                        .get(name)
                        .is_some_and(|dt| self.is_virtual_iface_type(dt))
                    {
                        // §25.10: the assignment evaluator owns the selector,
                        // so an index such as i++ runs exactly once.
                        if let Some(bound) = self.resolve_vif_rhs_name_strict(rvalue) {
                            self.vif_tokens_stored = true;
                            self.assign_value(
                                lvalue,
                                &Value::from_u64(Self::iface_handle_token(&bound), 32),
                            );
                            return true;
                        }
                        return false;
                    }
                }
            }
        }
        // Only a declared vif property takes a (handle, prop) binding; the
        // owner lookups of a name or member target are reads.
        let target_prop: Option<&str> = match &lvalue.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            ExprKind::MemberAccess(bx_member_access16) => { let member = &bx_member_access16.member; Some(member.name.as_str()) },
            _ => None,
        };
        if target_prop.is_some_and(|p| !self.class_member_names().vif_props.contains(p)) {
            return false;
        }
        // (handle, prop) for the target. `prop` for arrays encodes the
        // index as `"vif_arr[<idx>]"` so existing single-key storage
        // can stash per-index bindings (LRM §25.10).
        // A STATIC vif property (§8.9) is reached through its class scope —
        // `Cls::svif = bus`, or `svif = bus` in a static method — with no
        // object; `static_scope` names that class.
        let mut static_scope: Option<String> = None;
        let (handle, prop) = match &lvalue.kind {
            // Bare `v = ...` inside a method — `v` is `this.<v>` (a class vif
            // property). The prop_info check below filters non-vif locals.
            ExprKind::Ident(h) if h.path.len() == 1 => {
                // §6.21/§8.4: a LOCAL of the executing frame shadows the class
                // static, and it must shadow the WRITE as well as the read.
                // A static method has no `this`, so `handle` is 0 and the name
                // below resolves to the CLASS cell; without this filter the
                // initializer of a frame-local declaration — `virtual
                // counter_if svif = null;`, whose assignment the declaration
                // statement synthesises — cleared the static binding for every
                // later reader, not just for its own frame. Mirrors the local
                // filters `static_vif_key` and `static_vif_slot_of_bare` apply.
                if self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(h.path[0].name.name.as_str()))
                {
                    return false;
                }
                let handle = self.this_stack.last().copied().flatten().unwrap_or(0);
                if handle == 0 {
                    static_scope = self.class_context_stack.last().cloned().flatten();
                }
                let Some(k) = self.vif_elem_key(&h.path[0], handle) else {
                    return false;
                };
                (handle, k)
            }
            // `c.vif = bus;` — `c` may be a local, a property of `this` (a
            // method writing `cfg.vif`, e.g. a config_db output actual) or a
            // module variable. `C::va[i] = bus` / `c.va[i] = bus` bind one
            // element of a vif array (§25.10).
            ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty() => {
                let obj = h.path[0].name.name.as_str();
                let oh = self.vif_owner_handle(obj);
                let Some(prop) = self.vif_elem_key(&h.path[1], oh) else {
                    return false;
                };
                if oh == 0 && self.vif_class_of_scope_name(obj).is_some() {
                    static_scope = Some(obj.to_string());
                }
                (oh, prop)
            }
            // `p.cfg.vif = bus;` — the vif property's OWNER is itself reached
            // through a handle chain. Walk the chain to the owning object;
            // without this arm the binding was silently dropped (handle 0).
            ExprKind::Ident(h) if h.path.len() >= 3 => {
                let n = h.path.len();
                let mut owner = h.clone();
                owner.path.truncate(n - 1);
                let owner_expr = Expression::new(ExprKind::Ident(Box::new(*owner)), lvalue.span);
                let handle = self.eval_handle_expr(&owner_expr).or_else(|| self.record_handle(&owner_expr)).unwrap_or(0);
                (handle, h.path[n - 1].name.name.clone())
            }
            ExprKind::MemberAccess(bx_member_access17) => {let (expr, member) = (&bx_member_access17.expr, &bx_member_access17.member);
                let obj_handle = match &expr.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 => {
                        let obj = h.path[0].name.name.as_str();
                        let oh = self.vif_owner_handle(obj);
                        if oh == 0 && self.vif_class_of_scope_name(obj).is_some() {
                            static_scope = Some(obj.to_string());
                        }
                        oh
                    }
                    // `this.vif = bus;` — the explicit-`this` spelling of the
                    // bare `vif = bus;` handled above. Resolving only an Ident
                    // object left the handle 0, so the binding was silently
                    // dropped: every later `vif.<member>` access (bare ones
                    // too) then missed the redirect and read x. This is the
                    // usual shape in a constructor that takes the interface as
                    // an argument.
                    ExprKind::This => self.this_stack.last().copied().flatten().unwrap_or(0),
                    // Nested receiver (`p.cfg.vif = bus` in MemberAccess
                    // form) — resolve the owner chain to its handle.
                    _ => self.eval_handle_expr(expr).unwrap_or(0),
                };
                (obj_handle, member.name.clone())
            }
            // LRM §25.10 virtual-interface array: `d.vif_arr[i] = bus`.
            // Parses as Index { expr: <obj.prop>, index: <idx_expr> }.
            // Encode the index into the binding's prop key.
            ExprKind::Index { expr: base, index } => {
                // §7.4.5/§25.10: `v2[0][1] = bus` — one element of a
                // multi-dimensional vif array arrives as nested selects down
                // to the array; every index goes into the key (#925).
                let mut idx_exprs: Vec<&Expression> = vec![index];
                let mut base: &Expression = base;
                while let ExprKind::Index { expr, index } = &base.kind {
                    idx_exprs.push(index);
                    base = expr;
                }
                idx_exprs.reverse();
                let index_values: Vec<Value> =
                    idx_exprs.iter().map(|ix| self.eval_expr(ix)).collect();
                let (obj_handle, prop_base) = match &base.kind {
                    // d.vif_arr  (MemberAccess on a class handle)
                    ExprKind::MemberAccess(bx_member_access18) => {let (outer, member) = (&bx_member_access18.expr, &bx_member_access18.member);
                        let h = match &outer.kind {
                            ExprKind::Ident(h) if h.path.len() == 1 => {
                                let obj = h.path[0].name.name.as_str();
                                let oh = self.vif_owner_handle(obj);
                                // §8.9: `Cls::va[i]` — a static vif array.
                                if oh == 0 && self.vif_class_of_scope_name(obj).is_some() {
                                    static_scope = Some(obj.to_string());
                                }
                                oh
                            }
                            // A nested owner (`a.cfg.vifs[i] = bus`).
                            _ => self.eval_handle_expr(outer).unwrap_or(0),
                        };
                        (h, member.name.clone())
                    }
                    // Bare `va[i] = bus;` inside a method — `va` is a class
                    // vif-array property of the implicit `this` (or, in a
                    // static method, a static one of the class). The bare
                    // spelling had no arm at all, so a driver binding its own
                    // array never recorded anything.
                    ExprKind::Ident(h) if h.path.len() == 1 => {
                        let hh = self.this_stack.last().copied().flatten().unwrap_or(0);
                        if hh == 0 {
                            static_scope = self.class_context_stack.last().cloned().flatten();
                        }
                        (hh, h.path[0].name.name.clone())
                    }
                    // d.vif_arr in hier-Ident form: Ident([d, vif_arr])
                    ExprKind::Ident(h) if h.path.len() == 2 => {
                        let obj = h.path[0].name.name.as_str();
                        let prop = h.path[1].name.name.clone();
                        let oh = self.vif_owner_handle(obj);
                        if oh == 0 && self.vif_class_of_scope_name(obj).is_some() {
                            static_scope = Some(obj.to_string());
                        }
                        (oh, prop)
                    }
                    // A nested owner in hier-Ident form: `d.cfg.vifs[i]`.
                    ExprKind::Ident(h) if h.path.len() >= 3 => {
                        let n = h.path.len();
                        let oh = self
                            .vif_owner_of_path(&h.path[..n - 1])
                            .map_or(0, |(_, oh)| oh);
                        (oh, h.path[n - 1].name.name.clone())
                    }
                    _ => return false,
                };
                // The index is evaluated (as it always was); only a declared
                // vif property can take the element binding.
                if !self
                    .class_member_names()
                    .vif_props
                    .contains(prop_base.as_str())
                {
                    return false;
                }
                let storage = if obj_handle == 0 {
                    static_scope
                        .as_deref()
                        .map(|sc| self.spec_static_coll_key_in_class(&prop_base, sc))
                        .unwrap_or_else(|| prop_base.clone())
                } else {
                    format!("{}#{}", obj_handle, prop_base)
                };
                let string_keyed = self.is_string_keyed_array(&storage);
                let mut key = prop_base.clone();
                for (n, iv) in index_values.iter().enumerate() {
                    let idx = if n == 0 && string_keyed {
                        encode_name_key(&iv.to_sv_string()).into_owned()
                    } else {
                        iv.to_i64().unwrap_or(0).to_string()
                    };
                    key.push('[');
                    key.push_str(&idx);
                    key.push(']');
                }
                (obj_handle, key)
            }
            _ => return false,
        };
        // The owner's class: the object's, else the class scope of a static.
        let class_name: String = match self.heap.get(handle).and_then(|o| o.as_ref()) {
            Some(inst) if handle != 0 => inst.class_name.to_string(),
            _ => match static_scope {
                Some(c) => c,
                None => return false,
            },
        };
        // §7.5/§7.6: a whole collection takes allocation/copy semantics,
        // including class properties; only individual elements bind here.
        if !prop.contains('[')
            && (self.class_assoc_member(&class_name, &prop)
                || self.static_vif_collection(&format!("{}::{}", class_name, prop))
                || self.static_fixed_key_in(&class_name, &prop).is_some())
        {
            return false;
        }
        // The binding slot of a vif property the owner's class declares or
        // INHERITS (§8.13) — a static one keys by its class cell (§8.9).
        let Some((slot, modport)) = self.vif_slot(&class_name, handle, &prop) else {
            return false;
        };
        // §25.10: selected class properties store movable identity tokens
        // just like plain collections. Reuse the already evaluated index.
        let element_store = prop.split_once('[').map(|(base, suffix)| {
            let store = if slot.0 == 0 {
                self.static_fixed_key_in(&class_name, base)
                    .unwrap_or_else(|| self.spec_static_coll_key_in_class(base, &class_name))
            } else {
                format!("{}#{}", handle, base)
            };
            (store, base, suffix.strip_suffix(']').unwrap_or(suffix))
        });
        if let Some((collection, base, index)) = element_store {
            let value = if let Some(bound) = self.resolve_vif_rhs_name_strict(rvalue) {
                Value::from_u64(Self::iface_handle_token(&bound), 32)
            } else if self.vif_operand(rvalue) == Some(None) {
                Value::zero(32)
            } else {
                self.eval_expr(rvalue)
            };
            // §7.4.6/§7.10.1: evaluate the RHS even when a write is ignored;
            // only a queue's next index may append a new element. An element
            // of a multi-dimensional array (`v2[0][1]`, suffix `0][1`) has
            // its slot already (#925): the single-index parse below took it
            // for an out-of-range write and dropped it.
            if !self.is_associative_array(&collection) && !index.contains("][") {
                let Ok(index) = index.parse::<i64>() else {
                    return true;
                };
                if !self.vif_index_in_bounds(&collection, index) {
                    let Some((decl, _)) = self.class_vif_decl(&class_name, base) else {
                        return false;
                    };
                    let queue = self
                        .module
                        .classes
                        .get(decl)
                        .is_some_and(|cd| cd.queue_property_names.contains(base));
                    let size = self.get_queue_size(&collection);
                    let capacity = self
                        .module
                        .queue_max_sizes
                        .get(&collection)
                        .is_none_or(|&max| size < u64::from(max));
                    if !queue || index < 0 || index as u64 != size || !capacity {
                        return true;
                    }
                    self.set_queue_size(&collection, size + 1);
                }
            }
            self.virtual_iface_bindings.remove(&slot);
            self.vif_tokens_stored = true;
            self.set_signal_value_by_name(&format!("{}[{}]", collection, index), value);
            return true;
        }
        // §9.4.3: a `wait (h.vif.a)` reads the handle too, so binding it again
        // makes the condition due for another look.
        note_store_write(name_key(slot.1.split('[').next().unwrap_or(&slot.1)));
        // RHS resolution (LRM §25.9):
        //   - `null` clears the binding so `vif == null` reads true again
        //     (a stale binding otherwise kept it non-null after re-assignment).
        //   - a direct interface-instance ident binds to that instance.
        //   - another virtual interface (`v2 = v` / `v2 = obj.v`) copies that
        //     vif's CURRENT bound interface, not the variable name (without
        //     this the copy bound to a name that resolves to nothing -> X).
        if matches!(&rvalue.kind, ExprKind::Null) {
            self.virtual_iface_bindings.remove(&slot);
            return true;
        }
        let rhs_name = self
            .resolve_vif_rhs_name(rvalue)
            .filter(|name| self.is_interface_instance(name));
        let rhs_name = match rhs_name {
            Some(name) => name,
            None => {
                let value = self.eval_expr(rvalue);
                if let Some(name) = value.to_u64().and_then(|v| self.iface_by_token(v)) {
                    name.to_string()
                } else {
                    self.virtual_iface_bindings.remove(&slot);
                    return true;
                }
            }
        };
        // Record the binding. Subsequent `obj.<prop>.<member>` accesses
        // will follow it; the modport (if any) is consulted at write
        // time to emit a direction warning.
        self.virtual_iface_bindings
            .insert(slot, (rhs_name, modport));
        true
    }

    /// The binding key of vif property segment `seg`: its name, or
    /// `name[i]` for one element of a vif array (§25.10). `None` for a
    /// multi-dimensional select.
    pub(super) fn vif_elem_key(
        &mut self,
        seg: &crate::ast::expr::HierPathSegment,
        owner: usize,
    ) -> Option<String> {
        match seg.selects.as_slice() {
            [] => Some(seg.name.name.clone()),
            [ix] => {
                let value = self.eval_expr(ix);
                let storage = if owner == 0 {
                    seg.name.name.clone()
                } else {
                    format!("{}#{}", owner, seg.name.name)
                };
                let i = if self.is_string_keyed_array(&storage) {
                    encode_name_key(&value.to_sv_string()).into_owned()
                } else {
                    value.to_i64()?.to_string()
                };
                Some(format!("{}[{}]", seg.name.name, i))
            }
            // §7.4.5/§25.10: one element of a multi-dimensional vif array
            // (`v2[0][1] = bus`) binds under `name[i][j]`; the single-index
            // key left `v2[0][1].clk` unbound (#925).
            sels => {
                let mut key = seg.name.name.clone();
                for ix in sels {
                    let i = self.eval_expr(ix).to_index()?;
                    key.push('[');
                    key.push_str(&i.to_string());
                    key.push(']');
                }
                Some(key)
            }
        }
    }

    /// Resolve a virtual-interface RHS expression to the bound interface
    /// instance name (LRM §25.9). A bare/member ident that is itself a bound
    /// virtual interface yields its current target (vif-to-vif copy); a plain
    /// interface-instance ident yields its own name. Returns None when the RHS
    /// is neither (so the caller falls back to a normal value assignment).

    pub(super) fn resolve_vif_rhs_name(&self, rvalue: &Expression) -> Option<String> {
        if !self.module.packages.is_empty()
            && let Some(stripped) = self.strip_package_lvalue(rvalue)
        {
            return self.resolve_vif_rhs_name(&stripped);
        }
        if let Some(inst) = self.bound_iface_name(rvalue) {
            return Some(inst.to_string());
        }
        if let Some(local) = self.strip_own_definition_name(rvalue) {
            return self.resolve_vif_rhs_name(&local);
        }
        if self.vif_tokens_stored
            && let Some((bound, _)) = self.vif_member_operand(rvalue)
        {
            return bound;
        }
        if let Some(b) = self.static_vif_binding(rvalue) {
            return Some(b);
        }
        if let Some(rebased) = self.vif_rebase_expr(rvalue) {
            return self.resolve_vif_rhs_name(&rebased);
        }
        // §25.9/§25.10: an ELEMENT of a vif array or collection held by an
        // object, a class scope or a frame (`o.vq[0]`, `S::pa[1]`, `vq[i]`)
        // names the instance that element is bound to. The arms below read
        // such a name with its select dropped, so the element bound nothing
        // and the target kept its previous interface.
        if Self::member_chain_has_index(rvalue)
            && let Some((b, _)) = self.vif_recv_target(rvalue)
        {
            return Some(b);
        }
        match &rvalue.kind {
            // `v` — a bound vif of the current `this`, else a vif
            // formal/local alias (LRM §25.9), else a direct instance.
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let raw = h.path[0].name.name.as_str();
                if let Some(bound) = self.vif_frame_alias(raw) {
                    return bound;
                }
                if self.local_stack.last().is_some_and(|l| l.contains_key(raw))
                    || self
                        .ref_alias_stack
                        .last()
                        .is_some_and(|m| m.contains_key(raw))
                {
                    return None;
                }
                if let Some(th) = self.this_stack.last().copied().flatten() {
                    if !self.virtual_iface_bindings.is_empty()
                        && self.vif_prop_name_possible(raw)
                        && let Some((b, _)) = self.virtual_iface_binding_get(th, raw)
                    {
                        return Some(b.clone());
                    }
                    if !self.prop_vif_bindings.is_empty()
                        && let Some(s) = self.prop_vif_bindings.get(&th).and_then(|m| m.get(raw))
                    {
                        return Some(s.clone());
                    }
                }
                // §23.9: a local or a property of `this` hides a same-named
                // interface instance (or vif alias) of an enclosing scope.
                if self.data_name_shadows_iface(raw) {
                    return None;
                }
                if let Some(b) = self.iface_alias_for(raw) {
                    return Some(b);
                }
                Some(raw.to_string())
            }
            // `obj.v` — a bound vif of another object.
            ExprKind::Ident(h) if h.path.len() == 2 => {
                // §25.9: `bus.modport` — a MODPORT VIEW of a structural
                // interface instance binds to the instance itself (a modport
                // restricts directions; it does not create new storage).
                // Without this, `rv = rb.driver;` bound nothing and every
                // write through `rv` landed on a phantom copy.
                let head = &h.path[0].name.name;
                // §23.6 / §25.9 (#570): `outer.leaf` names the interface
                // instance `leaf` nested in `outer`; an interface cannot
                // declare a modport and an instance of one name, so the
                // instance list decides before the modport-view reading.
                let nested = format!("{}.{}", head, h.path[1].name.name);
                if self.is_interface_instance(&nested) {
                    return Some(nested);
                }
                if self.is_interface_instance(head) {
                    return Some(head.clone());
                }
                // §25.9: `t.v` where `v` is a module-scope virtual-interface
                // VARIABLE (a name alias, not a class property) — e.g. an
                // omitted formal's default `x = t.v`. Resolve through the
                // module's variable aliases. Narrow to the current module's
                // own name so a same-named class property still wins.
                if head == &self.module.name
                    && let Some(b) = self
                        .viface_var_aliases
                        .get(&h.path[1].name.name)
                        .filter(|b| !b.is_empty())
                {
                    return Some(b.clone());
                }
                if let Some(p) = self.iface_instance_by_path(rvalue) {
                    return Some(p);
                }
                let oh = self.eval_ident_handle(head).unwrap_or(0);
                let member = &h.path[1].name.name;
                self.virtual_iface_bindings
                    .get(&(oh, member.clone()))
                    .map(|(b, _)| b.clone())
                    .or_else(|| {
                        self.prop_vif_bindings
                            .get(&oh)
                            .and_then(|m| m.get(member))
                            .cloned()
                    })
                    .or_else(|| {
                        self.heap
                            .get(oh)
                            .and_then(|o| o.as_ref())
                            .and_then(|inst| inst.read_prop(member))
                            .and_then(|v| v.to_u64())
                            .filter(|&t| t != 0)
                            .and_then(|t| self.iface_by_token(t))
                            .map(str::to_string)
                    })
            }
            ExprKind::MemberAccess(bx_member_access19) => {let (expr, member) = (&bx_member_access19.expr, &bx_member_access19.member);
                if let ExprKind::Ident(h) = &expr.kind {
                    if h.path.len() == 1 {
                        let head = &h.path[0].name.name;
                        // A nested interface instance first (#570), then the
                        // same §25.9 modport-view case in MemberAccess shape.
                        let nested = format!("{}.{}", head, member.name);
                        if self.is_interface_instance(&nested) {
                            return Some(nested);
                        }
                        if self.is_interface_instance(head) {
                            return Some(head.clone());
                        }
                        // §25.9: `t.v` where `v` is a module-scope
                        // virtual-interface VARIABLE alias (an omitted
                        // formal's default, e.g. `x = t.v`).
                        if head == &self.module.name
                            && let Some(b) = self
                                .viface_var_aliases
                                .get(&member.name)
                                .filter(|b| !b.is_empty())
                        {
                            return Some(b.clone());
                        }
                    }
                }
                if let Some(p) = self
                    .iface_instance_by_path(rvalue)
                    .or_else(|| self.nested_iface_instance(rvalue))
                {
                    return Some(p);
                }
                let oh = self.eval_handle_expr(expr).unwrap_or(0);
                self.virtual_iface_bindings
                    .get(&(oh, member.name.clone()))
                    .map(|(b, _)| b.clone())
                    .or_else(|| {
                        self.prop_vif_bindings
                            .get(&oh)
                            .and_then(|m| m.get(&member.name))
                            .cloned()
                    })
                    .or_else(|| {
                        self.heap
                            .get(oh)
                            .and_then(|o| o.as_ref())
                            .and_then(|inst| inst.read_prop(&member.name))
                            .and_then(|v| v.to_u64())
                            .filter(|&t| t != 0)
                            .and_then(|t| self.iface_by_token(t))
                            .map(str::to_string)
                    })
            }
            // `a.b.d` / `g[0].a.d` — a nested interface instance.
            // `u.cfg.v` — a virtual interface of an object that an instance
            // holds.
            ExprKind::Ident(_) => self
                .iface_instance_by_path(rvalue)
                .or_else(|| self.nested_iface_instance(rvalue))
                .or_else(|| self.vif_recv_target(rvalue).map(|(bound, _)| bound)),
            // `INT[i]` — an element of an interface-instance array
            // (`interrupt_if INT[N]()`). Bind to the element's name so
            // `vif.member` resolves to `INT[<i>].member` (interrupt examples set
            // the vif this way: `config_db#(virtual X)::set(..., INT[ii])`).
            ExprKind::Index { expr: base, index } => {
                if let ExprKind::Ident(h) = &base.kind {
                    if h.path.len() == 1 {
                        let idx = self.eval_scalar_self(index).unwrap_or(0);
                        return Some(format!("{}[{}]", h.path[0].name.name, idx));
                    }
                }
                // `o.arr[1]`: an element of an array nested in an instance.
                self.nested_iface_instance(rvalue)
            }
            _ => None,
        }
    }

    /// §23.6/§25.9: the instance path of an interface instance named by a
    /// HIERARCHICAL reference (`a.d`, `g[0].a.d`, `top.a.d`), searched upward
    /// from the executing instance scope; `None` when it names no interface
    /// instance. Only the head of a two-segment name was ever tried (as a
    /// modport view), so `px.vif = a.d` bound nothing and every call through
    /// the handle returned at once.
    pub(super) fn iface_instance_by_path(&self, e: &Expression) -> Option<String> {
        let segs = self.hier_segments(e)?;
        self.iface_instance_by_segments(segs)
    }

    /// §23.6/§25.9/§25.5 (#612): the interface instance a hierarchical name
    /// in a virtual-interface position names: an instance nested in another
    /// (`o.leaf`, `o.arr[1]`), or a modport view of one (`o.leaf.mp`), which
    /// binds the instance itself. Asked only when the name's last segment
    /// (or, for a modport view, the one before it) can end the path of an
    /// interface instance, so an ordinary hierarchical operand costs a set
    /// lookup.
    pub(super) fn nested_iface_instance(&self, e: &Expression) -> Option<String> {
        let (last_is, view_is) = self.nested_iface_gate(e);
        if !last_is && !view_is {
            return None;
        }
        let mut segs = self.hier_segments(e)?;
        if segs.len() < 2 {
            return None;
        }
        if last_is && let Some(p) = self.iface_instance_by_segments(segs.clone()) {
            return Some(p);
        }
        let mp = segs.pop()?;
        let inst = self.iface_instance_by_segments(segs.clone()).or_else(|| {
            (segs.len() == 1 && self.is_interface_instance(&segs[0])).then(|| segs[0].clone())
        })?;
        let def = &self
            .module
            .instances
            .iter()
            .find(|i| i.path == inst)?
            .def_name;
        self.module
            .modport_member_dirs
            .contains_key(&(def.to_string(), mp))
            .then_some(inst)
    }

    /// Whether a multi-segment name's last segment, and the one before it,
    /// can end the path of an interface instance (`nested_iface_instance`).
    fn nested_iface_gate(&self, e: &Expression) -> (bool, bool) {
        let (tails, heads) = self.iface_path_parts();
        if tails.is_empty() {
            return (false, false);
        }
        // The last two names, without allocating: this runs for every
        // virtual-interface-capable operand and right-hand side.
        let mut names: [&str; 2] = [""; 2];
        let mut n = 0;
        let mut cur = e;
        let mut multi = false;
        while n < 2 {
            match &cur.kind {
                ExprKind::Ident(h) => {
                    multi |= h.path.len() > 1;
                    for s in h.path.iter().rev().take(2 - n) {
                        names[n] = s.name.name.as_str();
                        n += 1;
                    }
                    break;
                }
                ExprKind::MemberAccess(bx_member_access20) => {let (expr, member) = (&bx_member_access20.expr, &bx_member_access20.member);
                    multi = true;
                    names[n] = member.name.as_str();
                    n += 1;
                    cur = expr;
                }
                ExprKind::Index { expr, .. } => cur = expr,
                _ => return (false, false),
            }
        }
        if !multi {
            return (false, false);
        }
        let ends = |s: &str| tails.contains(s) || heads.contains(s);
        let last_is = n > 0 && ends(names[0]);
        // A modport view (`o.leaf.mp`) only when the last name is a modport,
        // so `intf.sig` costs no instance search.
        let view_is = n > 1
            && ends(names[1])
            && self
                .module
                .modport_member_dirs
                .keys()
                .any(|(_, mp)| mp == names[0]);
        (last_is, view_is)
    }

    fn iface_instance_by_segments(&self, mut segs: Vec<String>) -> Option<String> {
        if segs.len() < 2 {
            return None;
        }
        if segs[0] == "$root" {
            segs.remove(0);
        }
        let path = segs.join(".");
        if segs.len() >= 2 && segs[0] == self.module.name {
            let rest = segs[1..].join(".");
            if self.is_interface_instance(&rest) {
                return Some(rest);
            }
        }
        // §23.8 upward name resolution from the executing instance.
        let scope = self.name_resolve_hint.borrow().clone();
        if let Some(scope) = scope {
            let mut sc = scope.as_str();
            loop {
                let cand = format!("{}.{}", sc, path);
                if self.is_interface_instance(&cand) {
                    return Some(cand);
                }
                match sc.rfind('.') {
                    Some(p) => sc = &sc[..p],
                    None => break,
                }
            }
        }
        self.is_interface_instance(&path).then_some(path)
    }

    /// Does a `a[i].b.c` receiver chain (MemberAccess/Index/Ident) select
    /// through an index anywhere?
    pub(super) fn member_chain_has_index(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Index { .. } => true,
            ExprKind::Ident(h) => h.path.iter().any(|s| !s.selects.is_empty()),
            ExprKind::MemberAccess(bx_member_access21) => { let expr = &bx_member_access21.expr; Self::member_chain_has_index(expr) },
            _ => false,
        }
    }

    /// The `module.functions`/`module.tasks` key a dotted subroutine path
    /// names: the path itself (rooted at the top), else the path under the
    /// executing scope or one of its ancestors (§23.8 upward resolution).
    pub(super) fn scoped_subroutine_key(&self, path: &str) -> Option<String> {
        let explicit_root = path.starts_with("$root.");
        let path = path.strip_prefix("$root.").unwrap_or(path);
        let known =
            |k: &str| self.module.functions.contains_key(k) || self.module.tasks.contains_key(k);
        if known(path) {
            return Some(path.to_string());
        }
        if let Some(rest) = path
            .strip_prefix(self.module.name.as_str())
            .and_then(|r| r.strip_prefix('.'))
            .filter(|r| known(r))
            // A same-named local/object receiver shadows the implicit top
            // name, even when null. Only explicit $root bypasses that binding.
            .filter(|_| {
                explicit_root
                    || (self.dyn_name_lookup(&self.module.name).is_none()
                        && self.eval_ident_handle(&self.module.name).is_none())
            })
        {
            return Some(rest.to_string());
        }
        // §25.3: the formal interface-port path is an alias, so it need
        // not be a suffix of any physical subroutine key in the table.
        let top_shadowed = !explicit_root
            && path
                .strip_prefix(self.module.name.as_str())
                .is_some_and(|s| s.starts_with('.'))
            && (self.dyn_name_lookup(&self.module.name).is_some()
                || self.eval_ident_handle(&self.module.name).is_some());
        if !self.module.interface_port_aliases.is_empty() && !top_shadowed {
            let lookup = |candidate: &str| {
                let bound = xezim_core::elaborate::interface_ports::resolve(
                    candidate,
                    &self.module.interface_port_aliases,
                    &self.module.name,
                );
                (bound != candidate
                    && (self.module.functions.contains_key(bound.as_ref())
                        || self.module.tasks.contains_key(bound.as_ref())))
                .then(|| bound.into_owned())
            };
            if let Some(bound) = lookup(path) {
                return Some(bound);
            }
            if !explicit_root {
                let hint = self.name_resolve_hint.borrow();
                let mut scope = hint.as_deref();
                while let Some(current) = scope {
                    if let Some(bound) = lookup(&format!("{current}.{path}")) {
                        return Some(bound);
                    }
                    scope = current.rsplit_once('.').map(|(p, _)| p);
                }
            }
        }
        // Only a path that ends some subroutine key can resolve below.
        if !self.class_member_names().subroutine_suffixes.contains(path) {
            return None;
        }
        let hint = self.name_resolve_hint.borrow().clone();
        // §8.3, §23.8: a method of a class declared inside a (non-top)
        // module resolves an upward reference from the instance that holds
        // its object, whichever process called it — `b.get()` in a class of
        // `wrap` names `w.b.get` even when `top`'s initial block runs the
        // method. A hint inside that instance is the more specific scope.
        let inst = self
            .module_class_method_active()
            .then(|| {
                let h = self.this_stack.last().copied().flatten()?;
                self.modclass_instance(h)
            })
            .flatten()
            .filter(|i| {
                !hint
                    .as_deref()
                    .is_some_and(|s| s == i || s.strip_prefix(i.as_str()).is_some_and(|r| r.starts_with('.')))
            });
        let mut scope = inst.as_deref().or(hint.as_deref())?;
        loop {
            let cand = format!("{}.{}", scope, path);
            if known(&cand) {
                return Some(cand);
            }
            scope = scope.rsplit_once('.')?.0;
        }
    }

    /// Is any class declared inside a module other than the top (computed
    /// once)?
    #[inline]
    pub(super) fn any_modclass(&self) -> bool {
        match self.has_modclass.get() {
            Some(b) => b,
            None => {
                let top = self.module.name.as_str();
                let b = self
                    .module
                    .classes
                    .values()
                    .any(|c| c.declaring_module.as_deref().is_some_and(|m| m != top));
                self.has_modclass.set(Some(b));
                b
            }
        }
    }

    /// Is a method of a class declared inside a non-top module running? Its
    /// bare names resolve per instance (§23.8).
    pub(super) fn module_class_method_active(&self) -> bool {
        if !self.any_modclass() {
            return false;
        }
        let Some(Some(ctx)) = self.class_context_stack.last() else {
            return false;
        };
        self.module
            .classes
            .get(ctx)
            .and_then(|cd| cd.declaring_module.as_deref())
            .is_some_and(|m| m != self.module.name)
    }

    /// The instance subroutine key a BARE `name` called from a method of a
    /// class declared inside a (non-top) module names: `name` under the
    /// object's instance or its nearest
    /// ancestor scope that declares it (§23.8). None outside such a method,
    /// so other bare calls are unchanged.
    pub(super) fn class_module_subroutine_key(&self, name: &str) -> Option<String> {
        if !self.module_class_method_active()
            || !self.class_member_names().subroutine_suffixes.contains(name)
        {
            return None;
        }
        // §8 / §23.8: the method body lives in the instance holding its
        // object, whichever process called it. The resolve hint is the
        // CALLING process's scope once an inlined method body runs (each
        // `run_process_stmts` activation reinstalls it), so a call reached
        // through a handle passed to a sibling instance found no subroutine
        // there and the module task was dropped.
        let hint = self.name_resolve_hint.borrow().clone();
        let inst = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|h| self.modclass_instance(h));
        // A descendant caller still belongs to another lexical module scope.
        // Its same-named task cannot override the object's declaring module.
        let start = inst.or(hint)?;
        let mut scope = start.as_str();
        loop {
            let cand = format!("{}.{}", scope, name);
            if self.module.functions.contains_key(&cand) || self.module.tasks.contains_key(&cand) {
                return Some(cand);
            }
            scope = scope.rsplit_once('.')?.0;
        }
    }

    /// Run the instance subroutine registered as `full` (a function's value,
    /// or 0 after a task) with its instance as the resolution scope.
    pub(super) fn call_scoped_subroutine(&mut self, full: &str, args: &[Expression]) -> Value {
        let scope = full.rsplit_once('.').map(|(s, _)| s.to_string());
        let saved = self.name_resolve_hint.borrow().clone();
        *self.name_resolve_hint.borrow_mut() = scope.clone();
        // §20.3: `$time`/`%m` inside the body belong to the defining instance.
        let saved_ts = self.timescale_scope_override.take();
        self.timescale_scope_override = scope;
        let r = if let Some(fd) = self.fn_decl_rc(full) {
            self.exec_function_call(&fd, args)
        } else if let Some(td) = self.task_decl_rc(full) {
            self.exec_task_call(&td, args);
            Value::zero(32)
        } else {
            Value::zero(32)
        };
        self.timescale_scope_override = saved_ts;
        *self.name_resolve_hint.borrow_mut() = saved;
        r
    }

    /// The segments of a hierarchical reference with every select evaluated
    /// (`g[1].a.d` -> `["g[1]", "a", "d"]`); `None` for any other shape.
    /// Selector probing is read-only: `eval_scalar_self` rejects calls and
    /// increments so a class receiver fallback performs their effects once.
    pub(super) fn hier_segments(&self, e: &Expression) -> Option<Vec<String>> {
        fn segs_of(sim: &Simulator, e: &Expression, out: &mut Vec<String>) -> Option<()> {
            match &e.kind {
                ExprKind::Ident(h) => {
                    for seg in &h.path {
                        let mut s = seg.name.name.clone();
                        for sel in &seg.selects {
                            s.push_str(&format!("[{}]", sim.eval_scalar_self(sel)?));
                        }
                        out.push(s);
                    }
                }
                ExprKind::MemberAccess(bx_member_access22) => {let (expr, member) = (&bx_member_access22.expr, &bx_member_access22.member);
                    segs_of(sim, expr, out)?;
                    out.push(member.name.clone());
                }
                ExprKind::Index { expr, index } => {
                    segs_of(sim, expr, out)?;
                    let i = sim.eval_scalar_self(index)?;
                    out.last_mut()?.push_str(&format!("[{}]", i));
                }
                _ => return None,
            }
            Some(())
        }
        let mut segs = Vec::new();
        segs_of(self, e, &mut segs)?;
        Some(segs)
    }

    /// §13.5.3 / §25.9: materialize a formal's interface identity while
    /// its actual/default expression is still in the correct lexical scope.
    pub(super) fn vif_argument_value(
        &self,
        port: &crate::ast::decl::FunctionPort,
        expr: &Expression,
        value: Value,
    ) -> Value {
        let is_vif = Self::formal_may_carry_vif(&port.data_type)
            && self.is_virtual_iface_type(&port.data_type)
            && !self.vif_collection_formal(port);
        self.vif_argument_value_resolved(
            is_vif,
            matches!(port.direction, crate::ast::types::PortDirection::Output),
            expr,
            value,
        )
    }

    pub(super) fn vif_argument_value_resolved(
        &self,
        is_vif: bool,
        is_output: bool,
        expr: &Expression,
        value: Value,
    ) -> Value {
        if !is_vif {
            return value;
        }
        if is_output {
            return Value::zero(32);
        }
        if value
            .to_u64()
            .and_then(|token| self.iface_by_token(token))
            .is_some()
        {
            return value;
        }
        self.resolve_vif_rhs_name_strict(expr)
            .map(|bound| Value::from_u64(Self::iface_handle_token(&bound), 32))
            .unwrap_or(value)
    }

    /// §13.5.1/§25.9: is `port` a COLLECTION of virtual interfaces (`virtual
    /// X f[]`, `f[$]`, `f[2]`, a typedef'd `vif_arr_t f`)? Its elements hold
    /// the handle tokens, bound by the collection binders; the scalar alias
    /// machinery (`local_iface_aliases`, the output writeback) must leave it alone —
    /// treating it as one scalar vif aliased the whole array to null (#925).
    pub(super) fn vif_collection_formal(&self, port: &crate::ast::decl::FunctionPort) -> bool {
        if !port.dimensions.is_empty() {
            return true;
        }
        match &port.data_type {
            crate::ast::types::DataType::TypeReference { name, .. } => self
                .module
                .typedef_unpacked_dims
                .contains_key(&name.name.name),
            _ => false,
        }
    }

    /// §25.9: dispatch through the identity captured while binding the formal.
    /// Only a supplied actual may fall back to its caller-scope name.
    pub(super) fn vif_formal_alias(
        &self,
        port: &crate::ast::decl::FunctionPort,
        arg: Option<&Expression>,
        locals: &HashMap<String, Value>,
    ) -> Option<(String, String)> {
        if !self.is_virtual_iface_type(&port.data_type) || self.vif_collection_formal(port) {
            return None;
        }
        let formal = port.name.name.as_str();
        // §13.5.2: an output starts at its type's default, with no copy-in.
        if matches!(port.direction, crate::ast::types::PortDirection::Output) {
            return Some((formal.to_string(), String::new()));
        }
        // §13.5.3: omitted defaults were already evaluated in the declaration
        // scope. Reuse their value rather than resolving them in the caller.
        let bound = locals
            .get(formal)
            .and_then(|value| value.to_u64())
            .filter(|&token| token != 0)
            .and_then(|token| self.iface_by_token(token))
            .map(str::to_string)
            .or_else(|| arg.and_then(|arg| self.resolve_vif_rhs_name_strict(arg)));
        Some((formal.to_string(), bound.unwrap_or_default()))
    }

    /// A getter used as an argument has already delivered its token to the
    /// formal. Its return marker must not bind the callee's scalar result.
    pub(super) fn consume_vif_argument_return(&mut self) {
        self.pending_vif_return = None;
        self.last_vif_return = None;
    }

    /// LRM §25.9: resolve a leading identifier through the active
    /// virtual-interface alias scope. The innermost task/function call
    /// frame (vif FORMALS) wins; a plain `virtual <iface>` VARIABLE
    /// alias (`vif = bus;` — see `viface_var_aliases`) is the
    /// fallback. Returns the bound interface instance name.
    /// Resolve a dotted clocking-block reference (`cb`, `iface.cb`, or
    /// `vif.cb` through a virtual-interface alias) to its `clocking_meta`
    /// key. `segs` is the dotted path WITHOUT the trailing signal segment
    /// (for `cb.sig` forms) or the full path (for `@(cb)` forms).
    /// §14.13/§25.9: a plain dotted MemberAccess chain (`vif.cb`,
    /// `vif.cb.data`) as the FLAT Ident the module-scope paths expect. Inside
    /// a subroutine body the parser emits the chain form, and both the
    /// event-sensitivity collector and the clocking-drive arm matched only the
    /// flat spelling — so `@(vif.cb)` armed on nothing (returned immediately)
    /// and `vif.cb.data <= v` missed the clocking check and drove a phantom.
    /// `None` for any shape with indexing or calls.
    pub(super) fn member_chain_as_flat_ident(e: &Expression) -> Option<Expression> {
        Self::member_chain_as_flat_ident_impl(e, false)
    }

    /// Sensitivity-list variant: also flattens chains rooted at a literal
    /// `this` (`@(posedge this.drv.bus.clk_i)`). Such a chain collected
    /// NOTHING, so the wait armed on an empty sensitivity and the event
    /// control became a no-op: a `forever … @(posedge this.drv.bus.clk_i)`
    /// monitor spun at time 0 forever (the snitch driver-class stall). The
    /// literal "this" segment is resolved by the waiter's handle-chain late
    /// binding. Lvalue call sites must NOT take this arm — an assignment
    /// through `this.vif.member` has to keep its MemberAccess shape so the
    /// handle walk applies the §25.8 virtual-interface redirect.
    pub(super) fn member_chain_as_flat_ident_for_sens(e: &Expression) -> Option<Expression> {
        Self::member_chain_as_flat_ident_impl(e, true)
    }

    pub(super) fn member_chain_as_flat_ident_impl(
        e: &Expression,
        allow_this: bool,
    ) -> Option<Expression> {
        fn collect(
            e: &Expression,
            out: &mut Vec<(crate::ast::Identifier, bool)>,
            allow_this: bool,
        ) -> bool {
            match &e.kind {
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    out.extend(h.path.iter().map(|s| (s.name.clone(), s.scoped)));
                    true
                }
                ExprKind::This if allow_this => {
                    out.push((
                        crate::ast::Identifier {
                            name: "this".to_string(),
                            span: e.span,
                        },
                        false,
                    ));
                    true
                }
                ExprKind::MemberAccess(bx_member_access23) => {let (expr, member) = (&bx_member_access23.expr, &bx_member_access23.member);
                    if !collect(expr, out, allow_this) {
                        return false;
                    }
                    out.push((member.clone(), bx_member_access23.scoped));
                    true
                }
                _ => false,
            }
        }
        if !matches!(e.kind, ExprKind::MemberAccess(_)) {
            return None;
        }
        let mut names = Vec::new();
        if !collect(e, &mut names, allow_this) || names.len() < 2 {
            return None;
        }
        let span = e.span;
        Some(Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: names
                    .into_iter()
                    .map(|(name, scoped)| crate::ast::expr::HierPathSegment {
                        name,
                        selects: Vec::new(),
                        scoped,
                    })
                    .collect(),
                span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        ))
    }

    /// §14.3, §27.6: the segments of `h` as a clocking key spells them. A
    /// constant select of a segment before the last names a generate copy or
    /// an instance-array element, so it is part of the scope's name
    /// (`gen[1].cb`), as it is in signal keys. `None` when no such segment
    /// has a select, or one is not constant (no scope is named then).
    pub(super) fn clocking_scoped_segs(h: &HierarchicalIdentifier) -> Option<Vec<String>> {
        let n = h.path.len();
        if n < 2 || h.path[..n - 1].iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        for (i, s) in h.path.iter().enumerate() {
            let mut name = s.name.name.clone();
            if i + 1 < n {
                for sel in &s.selects {
                    use std::fmt::Write as _;
                    let _ = write!(name, "[{}]", Self::try_const_u64(sel)?);
                }
            }
            out.push(name);
        }
        Some(out)
    }

    /// `clocking_scoped_segs` of a path in any of its shapes: the parser
    /// writes `gen[1].cb` as a member access of an element select.
    pub(super) fn clocking_term_segs(e: &Expression) -> Option<Vec<String>> {
        // Only a chain that selects before its last segment names an indexed
        // scope; any other chain is left before a segment is copied.
        fn selects_a_scope(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::MemberAccess(bx_member_access24) => { let expr = &bx_member_access24.expr; match &expr.kind {
                    ExprKind::Index { .. } => true,
                    _ => selects_a_scope(expr),
                } },
                ExprKind::Index { expr, .. } => selects_a_scope(expr),
                ExprKind::Ident(h) => {
                    h.path.len() > 1
                        && h.path[..h.path.len() - 1]
                            .iter()
                            .any(|s| !s.selects.is_empty())
                }
                _ => false,
            }
        }
        if !matches!(e.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_))
            || !selects_a_scope(e)
        {
            return None;
        }
        let mut path = Vec::new();
        if !Self::fold_hier_path_segments(e, &mut path) {
            return None;
        }
        Self::clocking_scoped_segs(&HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path,
            span: e.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })
    }

    /// Whether `s` is the name of a clocking block (the last segment of a
    /// key in `clocking_meta`). A key whose last byte differs is passed over
    /// before any comparison: this runs for every member read of an element
    /// in a design that has a clocking block.
    pub(super) fn names_clocking_block(&self, s: &str) -> bool {
        let s = s.as_bytes();
        let Some(&end) = s.last() else {
            return false;
        };
        self.clocking_meta.keys().any(|k| {
            let k = k.as_bytes();
            k.last() == Some(&end)
                && (k.len() == s.len() || (k.len() > s.len() && k[k.len() - s.len() - 1] == b'.'))
                && k.ends_with(s)
        })
    }

    /// The clocking-key segments of a hierarchical name read as a clockvar
    /// (`gen[1].cb.a`, `cb.a`): `clocking_scoped_segs` when a select names a
    /// scope and the last or the second-last segment names a clocking
    /// block, else `None` (the plain names). The names are checked before
    /// the path is copied: a read of a member of an element (`s[0].i.x`)
    /// comes here on every evaluation.
    pub(super) fn clocking_scoped_read_segs(
        &self,
        h: &HierarchicalIdentifier,
    ) -> Option<Vec<String>> {
        let n = h.path.len();
        if n < 2
            || !self.clocking_in_indexed_scope
            || h.path[..n - 1].iter().all(|s| s.selects.is_empty())
            || !h.path[n - 2..]
                .iter()
                .any(|s| self.names_clocking_block(&s.name.name))
        {
            return None;
        }
        Self::clocking_scoped_segs(h)
    }

    /// §14.3, §27.6: a clocking block, or a clockvar of one, named through
    /// an indexed scope (`@(gen[2].cb)`, `gen[1].cb.a`, `u[0].cb`), as the
    /// flat identifier the clocking arms resolve: its segments spell the
    /// index (`gen[2]`). `None` for any other expression.
    pub(super) fn clocking_indexed_term_as_ident(&self, e: &Expression) -> Option<Expression> {
        if !self.clocking_in_indexed_scope {
            return None;
        }
        // The block is the last segment, or the one before a clockvar. This
        // is checked on the names as written, before the path is copied: it
        // runs for every member read of an element (`s[0].i.x`).
        fn tail_name(e: &Expression) -> Option<&str> {
            match &e.kind {
                ExprKind::MemberAccess(bx_member_access25) => { let member = &bx_member_access25.member; Some(member.name.as_str()) },
                ExprKind::Index { expr, .. } => tail_name(expr),
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                _ => None,
            }
        }
        let (last, prev) = match &e.kind {
            ExprKind::MemberAccess(bx_member_access26) => {let (expr, member) = (&bx_member_access26.expr, &bx_member_access26.member);
                (Some(member.name.as_str()), tail_name(expr))
            }
            ExprKind::Ident(h) if h.path.len() > 1 => (
                h.path.last().map(|s| s.name.name.as_str()),
                Some(h.path[h.path.len() - 2].name.name.as_str()),
            ),
            _ => return None,
        };
        let block = |s: &str| self.names_clocking_block(s);
        if !last.is_some_and(block) && !prev.is_some_and(block) {
            return None;
        }
        let segs = Self::clocking_term_segs(e)?;
        let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
        if self.resolve_clocking_key(&refs).is_none()
            && self.resolve_clocking_key(&refs[..refs.len() - 1]).is_none()
        {
            return None;
        }
        Some(Expression::new(
            ExprKind::Ident(Box::new(HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: segs
                    .into_iter()
                    .map(|name| crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier { name, span: e.span },
                        selects: Vec::new(),
                        scoped: false,
                    })
                    .collect(),
                span: e.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            e.span,
        ))
    }

    /// `h`'s path as clocking-key segments: `scoped` (from
    /// `clocking_scoped_segs`) when it has one, else the plain names.
    pub(super) fn clocking_segs<'h>(
        h: &'h HierarchicalIdentifier,
        scoped: &'h Option<Vec<String>>,
    ) -> Vec<&'h str> {
        match scoped {
            Some(v) => v.iter().map(String::as_str).collect(),
            None => h.path.iter().map(|s| s.name.name.as_str()).collect(),
        }
    }

    pub(super) fn resolve_clocking_key(&self, segs: &[&str]) -> Option<String> {
        if segs.is_empty() || self.clocking_meta.is_empty() {
            return None;
        }
        let raw = segs.join(".");
        if self.clocking_meta.contains_key(&raw) {
            return Some(raw);
        }
        // §14.11/§14.12: elaboration stamps a cycle-delay marker with the
        // scope it was written in (`g.__xz_default_clocking` for a `##N`
        // inside a named block `g`), so each scope resolves against its own
        // default clocking. Only the marker suffixes are recognised here;
        // the enclosing block's prefix is arbitrary (`g`, `top.u.m.g`, a
        // generate label). A scope that declares its own `default clocking`
        // gets a `{scope}.__xz_default_clocking` alias in `clocking_meta`,
        // so match the marker's scope (walking up through enclosing scopes)
        // to the innermost such alias first; otherwise sync to THIS module's
        // default clocking block (`default_clocking_cb`). Resolving the
        // scoped marker to a signal literally named `g.__xz_default_clocking`
        // (nonexistent) left the wait rejecting at t=0 — an `##N` in a named
        // block never advanced. Markers are never combined with other
        // segments, so the suffix test on the joined path is exact.
        if raw.ends_with(".__xz_default_clocking")
            || raw.ends_with(".__xz_default_clocking0")
        {
            let marker = if raw.ends_with(".__xz_default_clocking0") {
                "__xz_default_clocking0"
            } else {
                "__xz_default_clocking"
            };
            // §14.12: scan the marker's own scope outward for a scope-scoped
            // default alias (`g.__xz_default_clocking`), matching how a bare
            // `g.cb` resolves through its instance; if none, use the module's
            // default clocking block.
            let scope = raw.strip_suffix(&format!(".{marker}")).unwrap_or("");
            let mut cur = scope;
            loop {
                let cand = format!("{cur}.{marker}");
                if self.clocking_meta.contains_key(&cand) {
                    return Some(cand);
                }
                cur = match cur.rsplit_once('.') {
                    Some((parent, _)) => parent,
                    None => break,
                };
            }
            return self.default_clocking_cb.clone();
        }
        // §14.3: a clocking block declared in a module or interface INSTANCE
        // is registered under its instance path (`m.cb`). A bare `@(cb)` in
        // that instance's own task or process resolves through the executing
        // scope — unresolved, it waited on a signal literally named `cb`,
        // which in an interface task returned at once and spun the caller's
        // sampling loop. An inlined instance-task body runs under its frame's
        // scope, which process re-entry does not keep in the transient hint.
        {
            let hint = self.name_resolve_hint.borrow();
            let scopes = [
                hint.as_deref(),
                self.task_cleanup
                    .last()
                    .and_then(|c| c.frame_scope_hint.as_deref()),
                self.process_scope_hint
                    .get(&self.current_pid)
                    .map(String::as_str),
            ];
            for sc in scopes.into_iter().flatten().filter(|s| !s.is_empty()) {
                // §14.3: found in the block itself, or in an enclosing scope
                // of the same instance.
                for outer in self.scopes_to_instance(sc) {
                    let scoped = format!("{}.{}", outer, raw);
                    if self.clocking_meta.contains_key(&scoped) {
                        return Some(scoped);
                    }
                }
            }
        }
        // §25.9 virtual interface: rewrite the head through the vif alias
        // (`vif.cb_main` → `master_if.cb_main`). The CENTRAL binding, so a
        // class-property vif (`@(vif.cb)` in a driver's run task) resolves
        // too — `iface_alias_for` alone never saw those.
        if let Some(bound) = self.vif_bound_for_root(segs[0]) {
            let mut aliased = bound;
            for seg in &segs[1..] {
                aliased.push('.');
                aliased.push_str(seg);
            }
            if self.clocking_meta.contains_key(&aliased) {
                return Some(aliased);
            }
        }
        // §23.6: `top.i.cb` and `$root.top.i.cb` are `i.cb`, whose key does
        // not carry the top module's name.
        Self::rooted_clocking_key(&self.module, segs)
            .filter(|key| self.clocking_meta.contains_key(key))
    }

    /// §14.3, §7.2: a dotted path that names a clockvar followed by members
    /// of its packed struct (`cb.s.v`, `vif.cb.h2d.a_valid`): the block's
    /// key and the index of the clockvar segment. The longest block path is
    /// tried first. `None` when no prefix of at least one segment before the
    /// last two names a block that declares the clockvar, so a plain
    /// `cb.sig` path never takes this.
    pub(super) fn clocking_member_split(&self, segs: &[&str]) -> Option<(String, usize)> {
        let n = segs.len();
        if n < 3 || self.clocking_meta.is_empty() {
            return None;
        }
        for k in (1..n - 1).rev() {
            // Every key `resolve_clocking_key` returns ends in the block's
            // own name, the last segment of the block path: test that before
            // the scope walk.
            let leaf = segs[k - 1];
            if !self
                .clocking_meta
                .keys()
                .any(|key| key == leaf || key.strip_suffix(leaf).is_some_and(|p| p.ends_with('.')))
            {
                continue;
            }
            let Some(cb) = self.resolve_clocking_key(&segs[..k]) else {
                continue;
            };
            let raw = segs[k];
            let sig = self
                .clocking_sig_alias
                .get(&cb)
                .and_then(|m| m.get(raw))
                .map(String::as_str)
                .unwrap_or(raw);
            let declares = self.clocking_meta.get(&cb).is_some_and(|(_, sigs)| {
                sigs.iter()
                    .any(|(n, _)| n == sig || n.rsplit('.').next() == Some(sig))
            });
            if declares {
                return Some((cb, k));
            }
        }
        None
    }

    /// §14.3 clocking-block input read for a dotted path whose LAST segment is
    /// the signal: `cb.sig`, `iface.cb.sig`, `vif.cb.sig`. Returns the value
    /// sampled at the block's most recent clock edge (`#1step` input skew), or
    /// the live net before the first edge. `None` when the path doesn't name a
    /// clocking block, so callers fall through to generic resolution.
    ///
    /// Shared by the flat-hier-Ident and the MemberAccess shapes — inside a
    /// task/function body the parser emits `MemberAccess`, so without the
    /// second call site `cb.sig` read 0 in every subroutine (and in `wait()`
    /// conditions), while the same read worked at module scope.
    /// Flatten a plain dotted MemberAccess/Ident chain to its segments.
    /// `None` for any shape with indexing/calls (not a simple hierarchical
    /// name), so callers don't misread `a[i].b` as a clocking path.
    pub(super) fn flatten_member_path(expr: &Expression) -> Option<Vec<String>> {
        match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                Some(h.path.iter().map(|s| s.name.name.clone()).collect())
            }
            ExprKind::MemberAccess(bx_member_access27) => {let (base, member) = (&bx_member_access27.expr, &bx_member_access27.member);
                let mut v = Self::flatten_member_path(base)?;
                v.push(member.name.clone());
                Some(v)
            }
            _ => None,
        }
    }

    /// The expression under a chain of bit, part and element selects
    /// (`bus[3:0]`, `mem[i][7:4]`): the net a select-bound clockvar names.
    pub(super) fn select_chain_base(expr: &Expression) -> Option<&Expression> {
        match &expr.kind {
            ExprKind::Index { expr: base, .. } => {
                Some(Self::select_chain_base(base).unwrap_or(base))
             },
            ExprKind::RangeSelect(bx_range_select2) => {let base = &bx_range_select2.expr;
                Some(Self::select_chain_base(base).unwrap_or(base))
             }
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| !s.selects.is_empty()) => None,
            _ => None,
        }
    }

    /// First segment of a `flatten_member_path` chain, without building it.
    pub(super) fn member_path_head(expr: &Expression) -> Option<&str> {
        match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                h.path.first().map(|s| s.name.name.as_str())
            }
            ExprKind::MemberAccess(bx_member_access28) => { let base = &bx_member_access28.expr; Self::member_path_head(base) },
            _ => None,
        }
    }

    /// `flatten_member_path` joined with `.` into `out`, without the per-
    /// segment copies: the number of segments written, or `None` for a shape
    /// it does not flatten.
    pub(super) fn push_member_path(expr: &Expression, out: &mut String) -> Option<usize> {
        match &expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                for (i, s) in h.path.iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    out.push_str(&s.name.name);
                }
                Some(h.path.len())
            }
            ExprKind::MemberAccess(bx_member_access29) => {let (base, member) = (&bx_member_access29.expr, &bx_member_access29.member);
                let n = Self::push_member_path(base, out)?;
                if n > 0 {
                    out.push('.');
                }
                out.push_str(&member.name);
                Some(n + 1)
            }
            _ => None,
        }
    }

    /// Can `<recv>.<member>` read a clocking-block signal? Every key
    /// `resolve_clocking_key` tries for a block path ends in the path's last
    /// segment, except the vif alias of its first segment, which needs a
    /// vif-capable name. The block path is the whole receiver of a clockvar
    /// (`cb.sig`), or a prefix of it for a member of a packed-struct clockvar
    /// (`cb.s.v`, §7.2), so any segment of the receiver may end it.
    pub(super) fn clocking_read_possible(&self, recv: &Expression) -> bool {
        if self.clocking_meta.is_empty() {
            return false;
        }
        let names_block = |seg: &str| {
            self.clocking_meta
                .keys()
                .any(|k| k == seg || k.strip_suffix(seg).is_some_and(|p| p.ends_with('.')))
        };
        let mut cur = recv;
        let first = loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access30) => {let (base, member) = (&bx_member_access30.expr, &bx_member_access30.member);
                    if names_block(&member.name) {
                        return true;
                    }
                    cur = base;
                }
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    let Some(f) = h.path.first() else {
                        return false;
                    };
                    if h.path.iter().any(|s| names_block(&s.name.name)) {
                        return true;
                    }
                    break f.name.name.as_str();
                }
                _ => return false,
            }
        };
        self.vif_name_possible(first)
    }

    /// §14.3: `cb.sig[i]` where `sig` is an unpacked-array clockvar — the
    /// sample of element `i` taken at the block's last clocking event.
    /// `None` for any other indexed read, before the index is evaluated.
    pub(super) fn clocking_array_elem_read(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<Value> {
        if self.clocking_array_leaves.is_empty() {
            return None;
        }
        let mut inner = base;
        while let ExprKind::Index { expr, .. } | ExprKind::Paren(expr) = &inner.kind {
            inner = expr;
        }
        let leaf = match &inner.kind {
            ExprKind::MemberAccess(m) => m.member.name.as_str(),
            ExprKind::Ident(h) => h.path.last()?.name.name.as_str(),
            _ => return None,
        };
        if !self.clocking_array_leaves.contains(leaf) {
            return None;
        }
        let (array, mut indices, exact) = self.clocking_array_chain(base)?;
        indices.push(index);
        // `cb.v[1][2]` on a one-dimensional array is a bit of element 1: the
        // caller takes it from that element's sample.
        if exact
            && indices.len() == array.dims + 1
            && let ExprKind::Index { expr: elem, index: last } = &base.kind
            && self.module.packed_struct_fields.contains_key(array.net.as_str())
        {
            // A bit of a packed structure, numbered down to 0 (§7.2.1).
            let sampled = self.clocking_array_elem_read(elem, last)?;
            let bit = self.eval_expr(index);
            return Some(match bit.to_i64().filter(|_| !bit.has_xz()) {
                Some(i) if (0..i64::from(sampled.width)).contains(&i) => {
                    sampled.range_select(i as usize, i as usize)
                }
                _ => Value::all_x(1),
            });
        }
        if !exact || indices.len() != array.dims {
            return None;
        }
        let mut select = String::new();
        for index in indices {
            use std::fmt::Write as _;
            let iv = self.eval_expr(index);
            let i = iv.to_i64().filter(|_| !iv.has_xz())?;
            let _ = write!(select, "[{i}]");
        }
        if let Some(v) = self
            .clocking_snapshots
            .get(&array.cb)
            .and_then(|snap| snap.get(&format!("{}{select}", array.vis)))
        {
            return Some(v.clone());
        }
        // Before the first clocking event the element holds its type's
        // default, as the hidden sample does.
        let hidden = array.sample() + &select;
        let &id = self.signal_name_to_id.get(hidden.as_str())?;
        Some(self.signal_table[id].clone())
    }

    /// §14.3, §7.2: a member of a packed-structure element of an array
    /// clocking input (`cb.v[1].x`), taken from the element's sample.
    pub(super) fn clocking_array_member_read(&mut self, e: &Expression) -> Option<Value> {
        if self.clocking_array_leaves.is_empty() {
            return None;
        }
        // The path split at the array element: the element, and the member
        // names after it.
        let mut members: Vec<&str> = Vec::new();
        let mut cur = e;
        while let ExprKind::MemberAccess(m) = &cur.kind {
            members.push(&m.member.name);
            cur = &m.expr;
        }
        let elem = match &cur.kind {
            ExprKind::Index { .. } => cur.clone(),
            ExprKind::Ident(h) if members.is_empty() => {
                let at = h.path.iter().rposition(|s| !s.selects.is_empty())?;
                members.extend(h.path[at + 1..].iter().rev().map(|s| s.name.name.as_str()));
                let mut base = (**h).clone();
                base.path.truncate(at + 1);
                let selects = std::mem::take(&mut base.path[at].selects);
                base.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                base.cached_resolved_name = crate::ast::cache::NameCache::new();
                let base = Expression::new(ExprKind::Ident(Box::new(base)), e.span);
                selects.into_iter().fold(base, |expr, index| {
                    Expression::new(
                        ExprKind::Index {
                            expr: Box::new(expr),
                            index: Box::new(index),
                        },
                        e.span,
                    )
                })
            }
            _ => return None,
        };
        if members.is_empty() {
            return None;
        }
        let ExprKind::Index { expr: base, index } = &elem.kind else {
            return None;
        };
        let (array, _, _) = self.clocking_array_chain(base)?;
        let sampled = self.clocking_array_elem_read(base, index)?;
        members.reverse();
        let member = members.join(".");
        let &(_, off, w) = self
            .module
            .packed_struct_fields
            .get(array.net.as_str())?
            .iter()
            .find(|(m, _, _)| *m == member)?;
        if w == 0 || off + w > sampled.width {
            return None;
        }
        let mut v = sampled.range_select((off + w - 1) as usize, off as usize);
        v.is_signed = self.struct_member_signed(&array.net, &member);
        Some(v)
    }

    pub(super) fn try_clocking_signal_read(&self, segs: &[&str]) -> Option<Value> {
        self.try_clocking_signal_read_with_net(segs)
            .map(|(v, _)| v)
            .or_else(|| self.try_clocking_member_read(segs))
    }

    /// §14.13, §7.2: a member of a packed-struct clocking input (`cb.s.v`,
    /// `vif.cb.h2d.a_valid`, `cb.s.n.hi`) reads the member's bits of the
    /// clockvar's sample, at the member's place in the backing net's layout.
    /// The clockvar followed by member names is no clocking path of its own,
    /// so the read fell through to a name that exists nowhere and gave x.
    fn try_clocking_member_read(&self, segs: &[&str]) -> Option<Value> {
        let (_, k) = self.clocking_member_split(segs)?;
        let (sampled, net) = self.try_clocking_signal_read_with_net(&segs[..=k])?;
        let member = segs[k + 1..].join(".");
        let &(_, off, w) = self
            .module
            .packed_struct_fields
            .get(net.as_str())?
            .iter()
            .find(|(m, _, _)| *m == member)?;
        if w == 0 || (off + w) as usize > sampled.width as usize {
            return None;
        }
        let mut v = sampled.range_select((off + w - 1) as usize, off as usize);
        // §7.2.1: the member keeps its own declared signedness.
        v.is_signed = self.struct_member_signed(&net, &member);
        Some(v)
    }

    /// §14.13 (#1850): like `try_clocking_signal_read`, also returning the
    /// backing net name in `clocking_meta` so packed bit/element/part selects
    /// slice the sampled value using the backing net's declared packed dims.
    pub(super) fn try_clocking_signal_read_with_net(
        &self,
        segs: &[&str],
    ) -> Option<(Value, String)> {
        if segs.len() < 2 {
            return None;
        }
        let cb = self.resolve_clocking_key(&segs[..segs.len() - 1])?;
        let raw_sig = segs[segs.len() - 1];
        // §14.3 renaming: `cb.alias` samples the bound net.
        let sig: &str = self
            .clocking_sig_alias
            .get(&cb)
            .and_then(|m| m.get(raw_sig))
            .map(|s| s.as_str())
            .unwrap_or(raw_sig);
        let matches_sig = |k: &str| k == sig || k.rsplit('.').next() == Some(sig);
        let backing_net = self
            .clocking_meta
            .get(&cb)
            .and_then(|(_, sigs)| sigs.iter().find(|(n, _)| matches_sig(n)))
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| sig.to_string());
        let snap = self.clocking_snapshots.get(&cb)?;
        // Samples are keyed by the clocking-visible name (`clocking_vis`).
        if let Some(v) = snap.get(raw_sig) {
            return Some((v.clone(), backing_net));
        }
        if let Some((_, v)) = snap
            .iter()
            .find(|(k, _)| k.rsplit('.').next() == Some(raw_sig))
        {
            return Some((v.clone(), backing_net));
        }
        if let Some(v) = snap.get(sig) {
            return Some((v.clone(), backing_net));
        }
        if let Some((_, v)) = snap.iter().find(|(k, _)| matches_sig(k)) {
            return Some((v.clone(), backing_net));
        }
        // §14.13: a clockvar read before the block's first clocking event
        // has not been sampled yet and holds its type's default (x for a
        // 4-state net), not the live net value.
        let (_, sigs) = self.clocking_meta.get(&cb)?;
        let Some((net, _)) = sigs.iter().find(|(n, is_in)| *is_in && matches_sig(n)) else {
            let (net, _) = sigs.iter().find(|(n, _)| matches_sig(n))?;
            return self
                .get_signal_value_by_name(net)
                .map(|v| (v, net.clone()));
        };
        let v = match self.signal_name_to_id.get(net.as_str()).copied() {
            Some(id) if id < self.signal_widths.len() => {
                let w = self.signal_widths[id];
                if self.signal_two_state.get(id).copied().unwrap_or(false) {
                    Some(Value::zero(w))
                } else {
                    Some(Value::all_x(w))
                }
            }
            _ => self.get_signal_value_by_name(net),
        }?;
        Some((v, net.clone()))
    }

    /// Resolve a clockvar expression (`cb.pc`, `u.cb.pc`, `gen[1].cb.pc`,
    /// `vif.cb.pc`) in either `Ident` (module scope) or `MemberAccess`
    /// (task/function body) form to `(sampled_value, backing_net_name)`.
    fn resolve_clocking_expr_read(&self, expr: &Expression) -> Option<(Value, String)> {
        if self.clocking_meta.is_empty() {
            return None;
        }
        match &expr.kind {
            ExprKind::Ident(hier)
                if hier.path.len() >= 2
                    && hier.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let scoped = self.clocking_scoped_read_segs(hier);
                let segs = Self::clocking_segs(hier, &scoped);
                self.try_clocking_signal_read_with_net(&segs)
            }
            ExprKind::MemberAccess(bx_member_access32) => {let (recv, member) = (&bx_member_access32.expr, &bx_member_access32.member);
                if self.clocking_read_possible(recv)
                    && let Some(mut segs) = Self::flatten_member_path(recv)
                {
                    segs.push(member.name.clone());
                    let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
                    if let Some(res) = self.try_clocking_signal_read_with_net(&refs) {
                        return Some(res);
                    }
                }
                if let Some(flat) = self.clocking_indexed_term_as_ident(recv)
                    && let ExprKind::Ident(h) = &flat.kind
                {
                    let mut segs: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                    segs.push(member.name.as_str());
                    return self.try_clocking_signal_read_with_net(&segs);
                }
                None
            }
            _ => None,
        }
    }

    /// §14.13 (#1850): packed element or bit select of a clocking-block input
    /// (`cb.pc[1]`, `cb.pc[1][12]`, `cb.asc[1]`, `cb.nz[5]`) inside either a
    /// module process or a task/function body. Always slices the sampled
    /// clockvar snapshot using the backing net's declared packed dimensions.
    pub(super) fn clocking_packed_index_read(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<Value> {
        if self.clocking_meta.is_empty() {
            return None;
        }
        let mut idx_exprs: Vec<&Expression> = vec![index];
        let mut cur = base;
        while let ExprKind::Index { expr, index: ix } = &cur.kind {
            idx_exprs.push(ix);
            cur = expr;
        }
        let (sampled, net) = self.resolve_clocking_expr_read(cur)?;
        if self.has_array_entry(&net) {
            return None;
        }
        idx_exprs.reverse();
        let two_state = self.packed_array_two_state(&net);
        let default_of = |w: u32| {
            if two_state {
                Value::zero(w)
            } else {
                Value::new(w)
            }
        };
        if let Some(dims) = self.module.packed_full_dims.get(&net).cloned()
            && !dims.is_empty()
            && idx_exprs.len() <= dims.len()
        {
            // Compute final slice width across all applied dimensions so X/OOB
            // returns an element of the exact declared width.
            let mut cur_w = sampled.width as usize;
            let mut dim_elem_ws = Vec::with_capacity(idx_exprs.len());
            for &(dl, dr) in dims.iter().take(idx_exprs.len()) {
                let dim_len = (dl - dr).unsigned_abs() as usize + 1;
                if dim_len == 0 || cur_w < dim_len || !cur_w.is_multiple_of(dim_len) {
                    return None;
                }
                cur_w /= dim_len;
                dim_elem_ws.push(cur_w);
            }
            let final_w = cur_w as u32;
            let mut lo_bit: usize = 0;
            for ((idx_e, &(dl, dr)), elem_w) in idx_exprs
                .iter()
                .zip(dims.iter())
                .zip(dim_elem_ws.into_iter())
            {
                let Some(idx) = self.eval_expr(idx_e).to_index() else {
                    return Some(default_of(final_w));
                };
                let (lo_b, hi_b) = (dl.min(dr), dl.max(dr));
                if idx < lo_b || idx > hi_b {
                    return Some(default_of(final_w));
                }
                let slot = if dl >= dr {
                    (idx - lo_b) as usize
                } else {
                    (hi_b - idx) as usize
                };
                lo_bit += slot * elem_w;
            }
            if lo_bit + cur_w <= sampled.width as usize {
                return Some(sampled.range_select(lo_bit + cur_w - 1, lo_bit));
            }
            return Some(default_of(final_w));
        }
        if idx_exprs.len() == 1 {
            let Some(idx) = self.eval_expr(idx_exprs[0]).to_index() else {
                return Some(default_of(1));
            };
            if let Some((_, hi_l)) = self.module.ascending_packed.get(&net).copied() {
                let phys = hi_l - idx;
                if phys >= 0 && (phys as u32) < sampled.width {
                    return Some(sampled.bit_select(phys as usize));
                }
                return Some(default_of(1));
            }
            if idx >= 0 && (idx as u32) < sampled.width {
                return Some(sampled.bit_select(idx as usize));
            }
            return Some(default_of(1));
        }
        None
    }

    /// §14.13 (#1850): packed part-select of a clocking-block input
    /// (`cb.pc[1:0]`, `cb.pc[1][7:0]`, `cb.asc[0:3]`, `cb.nz[7:5]`, `+:` / `-:`)
    /// inside a module process or a task/function body.
    pub(super) fn clocking_packed_range_read(
        &mut self,
        base: &Expression,
        kind: crate::ast::expr::RangeKind,
        left: &Expression,
        right: &Expression,
    ) -> Option<Value> {
        if self.clocking_meta.is_empty() {
            return None;
        }
        let mut idx_exprs: Vec<&Expression> = Vec::new();
        let mut cur = base;
        while let ExprKind::Index { expr, index: ix } = &cur.kind {
            idx_exprs.push(ix);
            cur = expr;
        }
        let (sampled, net) = self.resolve_clocking_expr_read(cur)?;
        if self.has_array_entry(&net) {
            return None;
        }
        idx_exprs.reverse();
        let dims = self.module.packed_full_dims.get(&net).cloned();
        let two_state = self.packed_array_two_state(&net);
        let default_of = |w: u32| {
            if two_state {
                Value::zero(w)
            } else {
                Value::new(w)
            }
        };

        // Narrow `sampled` through any leading element indices (`cb.pc[1][7:0]`).
        let mut slice_lo: usize = 0;
        let mut slice_w: usize = sampled.width as usize;
        let mut outer_invalid = false;
        let rem_dim: Option<(i64, i64)>;
        if let Some(ref dlist) = dims
            && !dlist.is_empty()
            && idx_exprs.len() < dlist.len()
        {
            for (idx_e, &(dl, dr)) in idx_exprs.iter().zip(dlist.iter()) {
                let dim_len = (dl - dr).unsigned_abs() as usize + 1;
                if dim_len == 0 || slice_w < dim_len || !slice_w.is_multiple_of(dim_len) {
                    return None;
                }
                slice_w /= dim_len;
                if !outer_invalid {
                    match self.eval_expr(idx_e).to_index() {
                        Some(idx) if idx >= dl.min(dr) && idx <= dl.max(dr) => {
                            let slot = if dl >= dr {
                                (idx - dl.min(dr)) as usize
                            } else {
                                (dl.max(dr) - idx) as usize
                            };
                            slice_lo += slot * slice_w;
                        }
                        _ => outer_invalid = true,
                    }
                }
            }
            rem_dim = dlist.get(idx_exprs.len()).copied();
        } else if !idx_exprs.is_empty() {
            return None;
        } else {
            rem_dim = dims.as_ref().and_then(|d| d.first()).copied();
        }

        let lv = self.eval_expr(left);
        let rv = self.eval_expr(right);
        let elem_w: i64 = match rem_dim {
            Some((dl, dr)) => {
                let dim_len = (dl - dr).unsigned_abs() as usize + 1;
                if dim_len > 0 && slice_w.is_multiple_of(dim_len) {
                    (slice_w / dim_len) as i64
                } else {
                    1
                }
            }
            None => 1,
        };
        if lv.has_xz() || rv.has_xz() || outer_invalid {
            let count = match kind {
                crate::ast::expr::RangeKind::Constant => {
                    if let (Some(li), Some(ri)) = (lv.to_i64(), rv.to_i64()) {
                        (li - ri).unsigned_abs() as u32 + 1
                    } else {
                        1
                    }
                }
                crate::ast::expr::RangeKind::IndexedUp
                | crate::ast::expr::RangeKind::IndexedDown => {
                    rv.to_i64().unwrap_or(1).max(1) as u32
                }
            };
            return Some(default_of(count * elem_w as u32));
        }
        let li = lv.to_i64().unwrap_or(0);
        let ri = rv.to_i64().unwrap_or(0);
        let slice_val = if slice_lo == 0 && slice_w == sampled.width as usize {
            sampled
        } else {
            sampled.range_select(slice_lo + slice_w - 1, slice_lo)
        };
        if let Some((dl, dr)) = rem_dim {
            let asc = dl < dr;
            let (l, r) = match kind {
                crate::ast::expr::RangeKind::Constant => (li, ri),
                crate::ast::expr::RangeKind::IndexedUp => {
                    if asc {
                        (li, li - (ri - 1))
                    } else {
                        (li, li + ri - 1)
                    }
                }
                crate::ast::expr::RangeKind::IndexedDown => {
                    if asc {
                        (li, li + ri - 1)
                    } else {
                        (li, li - (ri - 1))
                    }
                }
            };
            let (lo_b, hi_b) = (dl.min(dr), dl.max(dr));
            let lsb_of = |idx: i64| -> i64 {
                let slot = if dl >= dr { idx - lo_b } else { hi_b - idx };
                slot * elem_w
            };
            let lsb_l = lsb_of(l);
            let lsb_r = lsb_of(r);
            let lo = lsb_l.min(lsb_r);
            let hi = lsb_l.max(lsb_r) + elem_w - 1;
            return Some(word_ops::oob_range_select(&slice_val, hi, lo));
        }
        if let Some((_, hi_l)) = self.module.ascending_packed.get(&net).copied() {
            let (lo, hi) = match kind {
                crate::ast::expr::RangeKind::Constant => {
                    let p1 = hi_l - li;
                    let p2 = hi_l - ri;
                    (p1.min(p2), p1.max(p2))
                }
                crate::ast::expr::RangeKind::IndexedUp => {
                    let p = hi_l - li;
                    (p, p + ri - 1)
                }
                crate::ast::expr::RangeKind::IndexedDown => {
                    let p = hi_l - li;
                    (p - ri + 1, p)
                }
            };
            return Some(word_ops::oob_range_select(&slice_val, hi, lo));
        }
        let (hi, lo) = match kind {
            crate::ast::expr::RangeKind::Constant => (li.max(ri), li.min(ri)),
            crate::ast::expr::RangeKind::IndexedUp => (li + ri - 1, li),
            crate::ast::expr::RangeKind::IndexedDown => (li, li - ri + 1),
        };
        Some(word_ops::oob_range_select(&slice_val, hi, lo))
    }

    /// §8.13/§25.9: the virtual-interface declaration of property `prop` as
    /// an object of class `class_name` sees it — the class's own, else the
    /// nearest ancestor's (a derived class inherits its base's vif
    /// properties). Returns the DECLARING class and `(interface type,
    /// modport)`; `None` when the nearest declaration of `prop` on the chain
    /// is not a virtual interface. Every vif consumer asks this one question:
    /// keyed on the object's leaf class alone, a vif declared in a base class
    /// was invisible to binding, reads, writes and event controls alike.
    pub(super) fn class_vif_decl<'a>(
        &'a self,
        class_name: &'a str,
        prop: &str,
    ) -> Option<(&'a str, &'a (String, Option<String>))> {
        let mut cur: Option<&'a str> = Some(class_name);
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            if let Some(d) = cd.virtual_iface_properties.get(prop) {
                return Some((cn, d));
            }
            if cd.properties.contains_key(prop)
                || cd.param_defaults.iter().any(|(name, _)| name == prop)
            {
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §6.18: the class a class-scope virtual-interface receiver NAMES, once
    /// typedef aliases are unwound. `typedef box_c box_t;` makes `box_t::svif`
    /// the very same member as `box_c::svif`, because a static property
    /// belongs to the class rather than to the spelling used to reach it.
    /// `None` means the name resolves to no class at all, so callers keep
    /// whatever they were about to do. The common case — a real class name —
    /// costs one hash lookup.
    pub(super) fn vif_class_of_scope_name(&self, name: &str) -> Option<String> {
        if self.module.classes.contains_key(name) {
            return Some(name.to_string());
        }
        self.resolve_class_scope_prefix(name)
            .map(|(base, _)| base)
            .filter(|base| self.module.classes.contains_key(base))
    }

    /// §25.8/§25.10/§8.9: the `virtual_iface_bindings` slot of the vif
    /// property named by `key` (`prop`, or `prop[i]` for an element of a vif
    /// array) on object `handle` of class `class_name`, with the property's
    /// declared modport. A STATIC property has one cell per declaring class,
    /// keyed under the null handle; an instance property needs a live object.
    pub(super) fn vif_slot(
        &self,
        class_name: &str,
        handle: usize,
        key: &str,
    ) -> Option<((usize, String), Option<String>)> {
        let base = key.split('[').next().unwrap_or(key);
        // §6.18: a TYPEDEF ALIAS names the same class, so `box_t::svif` and
        // `box_c::svif` are ONE cell — a static property belongs to the class,
        // not to the spelling used to reach it. Canonicalising here, the single
        // choke point every vif read, write and comparison passes through,
        // keeps the alias from forking a second cell keyed by its own name.
        let canon = self.vif_class_of_scope_name(class_name);
        let class_name = canon.as_deref().unwrap_or(class_name);
        let (decl, (_, modport)) = self.class_vif_decl(class_name, base)?;
        if self
            .module
            .classes
            .get(decl)
            .is_some_and(|cd| cd.static_properties.contains(base))
        {
            return Some(((0, format!("{}::{}", decl, key)), modport.clone()));
        }
        (handle != 0).then(|| ((handle, key.to_string()), modport.clone()))
    }

    /// The interface instance (and declared modport) bound to vif property
    /// `key` of object `handle` / class `class_name` (see [`vif_slot`]).
    pub(super) fn vif_prop_target(
        &self,
        class_name: &str,
        handle: usize,
        key: &str,
    ) -> Option<(String, Option<String>)> {
        let (slot, modport) = self.vif_slot(class_name, handle, key)?;
        if slot.0 == 0 && !key.contains('[') {
            // §8.26: object and typedef spellings retain the specialization
            // of the declaring class, including an inherited static.
            let spec = self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .and_then(|o| o.spec());
            return self
                .static_vif_binding_of_scope(class_name, key, spec)
                .map(|bound| (bound, modport));
        }
        let (bound, _) = self.virtual_iface_bindings.get(&slot)?;
        Some((bound.clone(), modport))
    }

    /// Can `name` be a virtual-interface PROPERTY of some class? Every
    /// binding is keyed by such a name, so a receiver whose trailing name
    /// fails this never resolves through one. A borrowed lookup behind a
    /// first-byte filter: this runs on member chains of every class design.
    #[inline]
    pub(super) fn vif_prop_name_possible(&self, name: &str) -> bool {
        let n = self.class_member_names();
        name.as_bytes()
            .first()
            .is_some_and(|&b| n.vif_first[b as usize])
            && n.vif_props.contains(name)
    }

    /// The object (or, for a class name, the class scope, handle 0) owning a
    /// vif property reached through the select-free path `segs` — `d`,
    /// `d.a.cfg`, `this.cfg`, `Cls` — walked through the heap without side
    /// effects.
    pub(super) fn vif_owner_of_path<'a>(
        &'a self,
        segs: &'a [crate::ast::expr::HierPathSegment],
    ) -> Option<(&'a str, usize)> {
        let (first, mut rest) = segs.split_first()?;
        let head = first.name.name.as_str();
        let mut h = match first.selects.as_slice() {
            [] if head == "this" => self.this_stack.last().copied().flatten()?,
            [] => match self.eval_ident_handle(head) {
                Some(h) if h != 0 => h,
                // `Cls::svif` — a class scope owns only its statics.
                _ if rest.is_empty() && self.vif_class_of_scope_name(head).is_some() => {
                    return Some((head, 0));
                }
                // §26.3: `pkg::Cls::p` — a PACKAGE-qualified class scope. The
                // class is the LAST segment of the owner path, the same head
                // `extract_call_spec` reads for `pkg::Cls#(args)::p`.
                _ if rest.len() == 1
                    && rest.iter().all(|s| s.selects.is_empty())
                    && self.module.classes.contains_key(rest[0].name.name.as_str()) =>
                {
                    return Some((rest[0].name.name.as_str(), 0));
                }
                // §23.6: `u.cfg` — a handle that an instance holds.
                _ => {
                    let owner = Self::hier_ident_expr(segs.to_vec(), first.name.span);
                    rest = &[];
                    self.instance_handle(&owner).or_else(|| self.record_handle(&owner))?
                }
            },
            // An element of a handle collection (`ag[0].cfg`).
            [sel] => {
                let coll = self
                    .instance_assoc_member(head)
                    .unwrap_or_else(|| head.to_string());
                self.coll_elem_handle(&coll, head, sel)?
            }
            _ => return None,
        };
        for s in rest {
            if h == 0 {
                return None;
            }
            h = match s.selects.as_slice() {
                [] => self.member_handle(h, &s.name.name)?,
                [sel] => {
                    let coll = self.handle_collection_name(h, &s.name.name)?;
                    self.coll_elem_handle(&coll, &s.name.name, sel)?
                }
                _ => return None,
            };
        }
        if h == 0 {
            return None;
        }
        Some((self.heap.get(h)?.as_ref()?.class_name.as_str(), h))
    }

    // §7.2, §25.9: a handle in an unpacked record occupies a flattened
    // cell, including when the record is a queue element.
    fn record_handle(&self, owner: &Expression) -> Option<usize> {
        let mut path = Vec::new();
        let mut cell = String::new();
        self.vif_member_path(owner, &mut path, &mut cell)?;
        if path.len() < 2 {
            return None;
        }
        let v = self.get_local_or_signal(&cell)?;
        let h = v.to_u64()? as usize;
        self.heap.get(h)?.as_ref()?;
        Some(h)
    }

    /// The owner of `owner.prop`: `this`, a class scope, or any handle chain
    /// `eval_handle_expr` resolves side-effect-free (a local or formal
    /// handle, `a.cfg`, `arr[i].cfg`).
    pub(super) fn vif_owner_of_expr<'a>(
        &'a self,
        owner: &'a Expression,
    ) -> Option<(&'a str, usize)> {
        let h = match &owner.kind {
            ExprKind::This => self.this_stack.last().copied().flatten()?,
            ExprKind::Ident(h) if h.root.is_none() => return self.vif_owner_of_path(&h.path),
            ExprKind::Paren(inner) => return self.vif_owner_of_expr(inner),
            _ => self.eval_handle_expr(owner).or_else(|| self.record_handle(owner))?,
        };
        if h == 0 {
            return None;
        }
        Some((self.heap.get(h)?.as_ref()?.class_name.as_str(), h))
    }

    /// A BARE vif name (`key` is `name`, or `name[i]` for an array element):
    /// a vif formal or plain `virtual` variable (the alias frames), else a vif
    /// property of `this` — own or inherited, instance or static — or, in a
    /// static method, a static one of the lexical class. A frame local of
    /// that name shadows the property.
    pub(super) fn vif_bare_target(
        &self,
        name: &str,
        key: &str,
    ) -> Option<(String, Option<String>)> {
        if let Some(b) = self.iface_alias_for(key) {
            return Some((b, None));
        }
        if self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(name))
        {
            return None;
        }
        // §8.26: a static virtual interface of a PARAMETERIZED class has one
        // cell PER SPECIALIZATION, and the write files the binding in
        // `static_vif_bindings` under the canonical spec key `C#(T)::p`. Inside
        // a static method the executing specialization IS the context, so ask
        // with it BEFORE the per-object table below — a design whose only bound
        // virtual interfaces are class statics never fills
        // `virtual_iface_bindings` at all, and the emptiness gate that lookup
        // used to sit behind declined the read outright. `vif_prop_target`
        // canonicalises the class and asks for `C::p`, missing the spec cell:
        // that is why the same static read back fine through the qualified
        // spelling but not bare. A miss is no opinion, and the paths below run
        // exactly as before.
        if key == name
            && self.vif_prop_name_possible(name)
            && let Some(ctx) = self.class_context_stack.last().cloned().flatten()
            && let Some(b) =
                self.static_vif_binding_of_scope(&ctx, name, self.current_spec.as_ref())
        {
            let modport = self.vif_slot(&ctx, 0, key).and_then(|(_, mp)| mp);
            return Some((b, modport));
        }
        if self.virtual_iface_bindings.is_empty() || !self.vif_prop_name_possible(name) {
            return None;
        }
        match self.this_stack.last().copied().flatten() {
            Some(th) if th != 0 => {
                let cn = self.heap.get(th)?.as_ref()?.class_name.as_str();
                self.vif_prop_target(cn, th, key)
            }
            _ => {
                let ctx = self.class_context_stack.last()?.as_deref()?;
                self.vif_prop_target(ctx, 0, key)
            }
        }
    }

    /// [`vif_recv_target`] for a flattened path whose LAST segment names the
    /// vif (optionally with one element select).
    pub(super) fn vif_recv_path(
        &self,
        segs: &[crate::ast::expr::HierPathSegment],
    ) -> Option<(String, Option<String>)> {
        let (last, owner) = segs.split_last()?;
        let name = last.name.name.as_str();
        if self.vif_tokens_stored && !owner.is_empty() && self.vif_member_leaf(name) {
            let e = Self::hier_ident_expr(segs.to_vec(), last.name.span);
            if let Some((bound, modport)) = self.vif_member_operand(&e) {
                return bound.map(|bound| (bound, modport));
            }
        }
        let elem = match last.selects.as_slice() {
            [] => None,
            [sel] => Some(sel),
            // §7.4.5: an element of a multi-dimensional vif array.
            sels => {
                let sels: Vec<&Expression> = sels.iter().collect();
                if owner.is_empty() {
                    return self.vif_nd_elem_target(None, name, &sels);
                }
                if !self.vif_prop_name_possible(name) {
                    return None;
                }
                let owner = self.vif_owner_of_path(owner)?;
                return self.vif_nd_elem_target(Some(owner), name, &sels);
            }
        };
        if owner.is_empty() {
            return self.vif_named_target(None, name, elem);
        }
        if !self.vif_prop_name_possible(name) {
            return None;
        }
        let owner = self.vif_owner_of_path(owner)?;
        self.vif_named_target(Some(owner), name, elem)
    }

    /// §7.4.5/§25.10: the vif held by an element of a MULTI-DIMENSIONAL vif
    /// array — `v2[0][1]`, `this.v2[i][j]`, `cfg.v2[0][1]`, a formal or
    /// task-local `f[1][0]` — `name` on `owner` (none: a bare name, a frame
    /// collection, a plain `virtual` variable or a property of `this`). The
    /// element store keeps the handle token under `<store>[i][j]`, as the
    /// one-dimensional collections do (`vif_elem_by_value`); a single-index
    /// path never reached these, so `v2[0][1].clk` read null and
    /// `@(posedge v2[0][1].clk)` never armed (#925).
    pub(super) fn vif_nd_elem_target(
        &self,
        owner: Option<(&str, usize)>,
        name: &str,
        selects: &[&Expression],
    ) -> Option<(String, Option<String>)> {
        let mut suffix = String::new();
        for ix in selects {
            let i = self.eval_scalar_self(ix)?;
            suffix.push('[');
            suffix.push_str(&i.to_string());
            suffix.push(']');
        }
        // A property element bound by name (`vif_elem_key`) first.
        let bound = |me: &Self, cn: &str, oh: usize| {
            me.vif_prop_target(cn, oh, &format!("{}{}", name, suffix))
        };
        let (store, modport): (String, Option<String>) = match owner {
            Some((cn, 0)) => {
                if let Some(hit) = bound(self, cn, 0) {
                    return Some(hit);
                }
                let (_, (_, mp)) = self.class_vif_decl(cn, name)?;
                (
                    self.static_fixed_key_in(cn, name)
                        .unwrap_or_else(|| self.spec_static_coll_key_in_class(name, cn)),
                    mp.clone(),
                )
            }
            Some((cn, oh)) => {
                if let Some(hit) = bound(self, cn, oh) {
                    return Some(hit);
                }
                let (_, (_, mp)) = self.class_vif_decl(cn, name)?;
                (format!("{}#{}", oh, name), mp.clone())
            }
            None => {
                if let Some(store) = self.vif_frame_collection(name) {
                    (store.to_string(), None)
                } else if self.vif_collection(name)
                    // A fixed-size multi-dimensional formal (`virtual X f[2][2]`,
                    // `bind_array_arg`) copies its elements under its own name.
                    || (self
                        .local_stack
                        .last()
                        .is_some_and(|l| l.contains_key(&format!("\u{1}array_formal:{}", name)))
                        && (self.module.arrays_nd.contains_key(name)
                            || self.module.arrays_2d.contains_key(name)))
                {
                    (name.to_string(), None)
                } else {
                    let th = self
                        .this_stack
                        .last()
                        .copied()
                        .flatten()
                        .filter(|&h| h != 0)?;
                    let cn = self.heap.get(th)?.as_ref()?.class_name.as_str();
                    if let Some(hit) = bound(self, cn, th) {
                        return Some(hit);
                    }
                    let (_, (_, mp)) = self.class_vif_decl(cn, name)?;
                    (format!("{}#{}", th, name), mp.clone())
                }
            }
        };
        if !self.vif_tokens_stored {
            return None;
        }
        let key = format!("{}{}", store, suffix);
        let token = self.get_signal_value_by_name(&key)?.to_u64()?;
        self.iface_by_token(token)
            .map(|inst| (inst.to_string(), modport))
    }

    /// The vif named `name` — element `elem` of it for a §25.10 vif array or a
    /// vif collection — on `owner` (object class and handle; handle 0 for a
    /// class scope), or, with no owner, a BARE name (see [`vif_bare_target`]).
    pub(super) fn vif_named_target(
        &self,
        owner: Option<(&str, usize)>,
        name: &str,
        elem: Option<&Expression>,
    ) -> Option<(String, Option<String>)> {
        if owner.is_some() || !self.iface_alias_possible() {
            // Nothing but a vif property, or (bare) a `virtual` collection
            // variable holding handle tokens, can resolve.
            if !self.vif_prop_name_possible(name)
                && !(owner.is_none() && elem.is_some() && self.vif_tokens_stored)
            {
                return None;
            }
        }
        // §7.9/§7.10/§25.10: the current element store is authoritative
        // after copying, deletion, shifting or reallocation.
        if let Some(index) = elem
            && (owner.is_some()
                || self.vif_collection(name)
                || self.vif_frame_collection(name).is_some()
                || self
                    .class_context_stack
                    .last()
                    .and_then(|c| c.as_deref())
                    .is_some_and(|c| self.static_fixed_key_in(c, name).is_some()))
        {
            return self.vif_elem_by_value(owner, name, index);
        }
        let key: std::borrow::Cow<str> = match elem {
            None => std::borrow::Cow::Borrowed(name),
            Some(ix) => {
                let storage = match owner {
                    Some((cn, 0)) => self.spec_static_coll_key_in_class(name, cn),
                    Some((_, handle)) => format!("{}#{}", handle, name),
                    None => self
                        .instance_assoc_member(name)
                        .unwrap_or_else(|| name.to_string()),
                };
                let index = if self.is_string_keyed_array(&storage) {
                    encode_name_key(&self.eval_index_value_self(ix)?.to_sv_string()).into_owned()
                } else {
                    self.eval_scalar_self(ix)?.to_string()
                };
                std::borrow::Cow::Owned(format!("{}[{}]", name, index))
            }
        };
        let hit = match owner {
            None => self.vif_bare_target(name, &key),
            Some((cn, oh)) => self.vif_prop_target(cn, oh, &key),
        };
        if hit.is_some() || !self.vif_tokens_stored {
            return hit;
        }
        self.vif_elem_by_value(owner, name, elem?)
    }

    /// §25.9/§7.10: a vif held as an ELEMENT of a collection — a queue,
    /// dynamic or associative array of virtual interfaces — has no binding
    /// slot (none would survive `push_front`/`insert`/`delete`): the element
    /// holds the handle token itself (see `queue_eval_arg`), which names the
    /// instance. `owner` owns the collection property `name`; with none,
    /// `name` is a property of `this` or a plain `virtual` variable.
    pub(super) fn vif_elem_by_value(
        &self,
        owner: Option<(&str, usize)>,
        name: &str,
        index: &Expression,
    ) -> Option<(String, Option<String>)> {
        // §13.5.1/§23.9/§25.9: a vif collection FORMAL or local of the
        // running subroutine (`virtual X f[]`, `f[$]`, a task-local `lv[]`)
        // holds its tokens under the frame's per-call store, and hides a
        // same-named property of `this` (a constructor's `inputIntf[i]`
        // formal copied into `this.inputIntf[i]`). Resolving the bare name
        // against the property, or against the lexical name with no store
        // behind it, read every element as null (#925).
        if owner.is_none()
            && let Some(store) = self.vif_frame_collection(name)
        {
            let store = store.to_string();
            let index = self.eval_scalar_self(index)?;
            if !self.is_associative_array(&store) && !self.vif_index_in_bounds(&store, index) {
                return None;
            }
            let token = self
                .get_signal_value_by_name(&format!("{}[{}]", store, index))?
                .to_u64()?;
            return self
                .iface_by_token(token)
                .map(|inst| (inst.to_string(), None));
        }
        let owner = owner.or_else(|| {
            let th = self
                .this_stack
                .last()
                .copied()
                .flatten()
                .filter(|&h| h != 0)?;
            let cn = self.heap.get(th)?.as_ref()?.class_name.as_str();
            self.class_vif_decl(cn, name).map(|_| (cn, th))
        });
        // §8.9: a static member reached through an object still names the
        // declaring class's one store.
        let owner = owner.map(|(cn, oh)| {
            if let Some((decl, _)) = self.class_vif_decl(cn, name)
                && self
                    .module
                    .classes
                    .get(decl)
                    .is_some_and(|cd| cd.static_properties.contains(name))
            {
                (decl, 0)
            } else {
                (cn, oh)
            }
        });
        let (coll, modport) = match owner {
            // §8.9: a static collection of a class scope (`S::pq[0]`).
            Some((cn, 0)) => {
                let (_, (_, mp)) = self.class_vif_decl(cn, name)?;
                (
                    self.static_fixed_key_in(cn, name)
                        .unwrap_or_else(|| self.spec_static_coll_key_in_class(name, cn)),
                    mp.clone(),
                )
            }
            Some((cn, oh)) => {
                let (_, (_, mp)) = self.class_vif_decl(cn, name)?;
                (self.handle_collection_name(oh, name)?, mp.clone())
            }
            None if self.vif_collection(name)
                || self
                    .class_context_stack
                    .last()
                    .and_then(|c| c.as_deref())
                    .is_some_and(|c| self.static_fixed_key_in(c, name).is_some()) =>
            {
                (
                    self.class_context_stack
                        .last()
                        .and_then(|c| c.as_deref())
                        .and_then(|c| self.static_fixed_key_in(c, name))
                        .or_else(|| self.static_method_coll_key(name))
                        .unwrap_or_else(|| name.to_string()),
                    None,
                )
            }
            None => return None,
        };
        if !self.is_associative_array(&coll)
            && !self.vif_index_in_bounds(&coll, self.eval_scalar_self(index)?)
        {
            return None;
        }
        let token = self.coll_elem_handle(&coll, name, index)? as u64;
        self.iface_by_token(token)
            .map(|inst| (inst.to_string(), modport))
    }

    /// §13.5.1/§25.9: the per-call store of `name` when the running
    /// subroutine's frame declares it as a collection of virtual interfaces
    /// — a formal (`formal_dyn_key`) or a local (`declare_local_dyn`), whose
    /// element type the binder filed under the bare name or the store key.
    /// `None` for anything else, including a formal of another element type.
    pub(super) fn vif_frame_collection(&self, name: &str) -> Option<&str> {
        if self.module.interfaces.is_empty() {
            return None;
        }
        let store = self.dyn_name_lookup_innermost(name)?;
        let vif = |n: &str| {
            self.module
                .var_decl_types
                .get(n)
                .is_some_and(|dt| self.is_virtual_iface_type(dt))
        };
        (vif(store) || vif(name)).then_some(store)
    }

    /// §7.4/§7.5/§7.10: spare backing slots never denote live elements.
    fn vif_index_in_bounds(&self, collection: &str, index: i64) -> bool {
        if self.has_dynamic_array(collection)
            || self.has_queue_var(collection)
            || self.sig_contains_key(&format!("{}.size", collection))
        {
            index >= 0 && (index as u64) < self.get_queue_size(collection)
        } else if let Some((lo, hi, _)) = self.array_bounds_opt(collection) {
            (lo..=hi).contains(&index)
        } else {
            true
        }
    }

    /// §25.8/§25.9/§25.10 — THE receiver resolution step: the interface
    /// instance (with the declared modport) that a receiver expression of
    /// VIRTUAL-INTERFACE type denotes, whatever its spelling:
    /// * a bare name — a vif formal or plain `virtual` variable, or a vif
    ///   property of `this`, own or inherited, instance or static;
    /// * a vif property reached through any class-handle chain — `cfg.vif`,
    ///   `a.cfg.vif`, `this.cfg.vif`, `c.vif` (a local or formal handle),
    ///   `d.cfg.vif` at module scope, `Cls::svif`;
    /// * an element of a vif array or collection — `vifs[i]`, `d.vifs[i]`,
    ///   `cfg.vifs[i]`, `vq[0]`.
    ///
    /// The owner chain resolves side-effect-free (`&self`): a receiver that
    /// needs a CALL to reach its owner never resolves here, so no consumer
    /// evaluates a receiver twice. `None` when `recv` is no bound vif.
    pub(super) fn vif_recv_target(&self, recv: &Expression) -> Option<(String, Option<String>)> {
        if !self.module.packages.is_empty()
            && let Some(stripped) = self.strip_package_lvalue(recv)
        {
            return self.vif_recv_target(&stripped);
        }
        match &recv.kind {
            ExprKind::Paren(inner) => self.vif_recv_target(inner),
            // The receiver-call machinery has already evaluated this call
            // once; its virtual-interface result carries the instance token.
            ExprKind::Call(_bx_call3) => {
                let token = self.recv_call_memo_hit(recv)?.to_u64()?;
                self.iface_by_token(token).map(|b| (b.to_string(), None))
            }
            ExprKind::Ident(h) if h.root.is_none() => self.vif_recv_path(&h.path),
            ExprKind::MemberAccess(bx_member_access33) => {let (owner, member) = (&bx_member_access33.expr, &bx_member_access33.member);
                if self.vif_tokens_stored
                    && let Some((bound, modport)) = self.vif_member_operand(recv)
                {
                    return bound.map(|bound| (bound, modport));
                }
                // §8.25/§25.9: a static vif of a specialization,
                // `G#(virtual pif)::one`, binds per specialization.
                // §26.3: a static vif of a PACKAGE-qualified class,
                // `pkg::G::one`, reaches the same class-scope cell; neither
                // spelling resolves an owner HANDLE, so consult the static
                // binding directly instead of walking a nonexistent chain.
                let class_scope_head = match &owner.kind {
                    ExprKind::Specialization(_bx_specialization1) => { true },
                    ExprKind::MemberAccess(bx_member_access34) => {let member = &bx_member_access34.member;
                        self.module.classes.contains_key(member.name.as_str())
                    }
                    _ => false,
                };
                if class_scope_head && let Some(b) = self.static_vif_binding(recv) {
                    return Some((b, None));
                }
                if !self.vif_prop_name_possible(&member.name) {
                    return None;
                }
                let owner = self.vif_owner_of_expr(owner)?;
                self.vif_named_target(Some(owner), &member.name, None)
            }
            ExprKind::Index { expr: base, index } => {
                // §7.2: an element of a structure's member.
                if self.vif_tokens_stored
                    && let Some((bound, modport)) = self.vif_member_operand(recv)
                {
                    return bound.map(|bound| (bound, modport));
                }
                // §8.25 / §25.10: a specialized static collection stores
                // interface tokens under its per-specialization key.
                if self.vif_tokens_stored
                    && let Some(coll) = self.static_vif_key(base)
                    && let Some(token) = self.coll_elem_handle(&coll, "", index)
                    && let Some(bound) = self.iface_by_token(token as u64)
                {
                    return Some((bound.to_string(), None));
                }
                match &base.kind {
                    ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
                    {
                        let (last, owner) = h.path.split_last()?;
                        let name = last.name.name.as_str();
                        if owner.is_empty() {
                            return self.vif_named_target(None, name, Some(index));
                        }
                        if !self.vif_prop_name_possible(name) {
                            return None;
                        }
                        let owner = self.vif_owner_of_path(owner)?;
                        self.vif_named_target(Some(owner), name, Some(index))
                    }
                    ExprKind::MemberAccess(bx_member_access35) => {let (owner, member) = (&bx_member_access35.expr, &bx_member_access35.member);
                        if !self.vif_prop_name_possible(&member.name) {
                            return None;
                        }
                        let owner = self.vif_owner_of_expr(owner)?;
                        self.vif_named_target(Some(owner), &member.name, Some(index))
                    }
                    // §7.4.5: `v2[0][1]` as nested index nodes (the
                    // method-scope parse): every index down to the array.
                    ExprKind::Index { .. } => {
                        let mut sels: Vec<&Expression> = vec![index];
                        let mut cur = base.as_ref();
                        while let ExprKind::Index { expr, index } = &cur.kind {
                            sels.push(index);
                            cur = expr;
                        }
                        sels.reverse();
                        match &cur.kind {
                            ExprKind::Ident(h)
                                if h.root.is_none()
                                    && h.path.iter().all(|s| s.selects.is_empty()) =>
                            {
                                let (last, owner) = h.path.split_last()?;
                                let name = last.name.name.as_str();
                                if owner.is_empty() {
                                    return self.vif_nd_elem_target(None, name, &sels);
                                }
                                if !self.vif_prop_name_possible(name) {
                                    return None;
                                }
                                let owner = self.vif_owner_of_path(owner)?;
                                self.vif_nd_elem_target(Some(owner), name, &sels)
                            }
                            ExprKind::MemberAccess(bx_member_access36) => {let (owner, member) = (&bx_member_access36.expr, &bx_member_access36.member);
                                if !self.vif_prop_name_possible(&member.name) {
                                    return None;
                                }
                                let owner = self.vif_owner_of_expr(owner)?;
                                self.vif_nd_elem_target(Some(owner), &member.name, &sels)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// §25.8/§25.9: the interface INSTANCE a bare name (or `name[i]` element
    /// key) is bound to — [`vif_bare_target`] without the modport.
    pub(super) fn vif_bound_for_root(&self, root: &str) -> Option<String> {
        let base = root.split('[').next().unwrap_or(root);
        self.vif_bare_target(base, root).map(|(b, _)| b)
    }

    /// A flat identifier expression over `path`.
    pub(super) fn hier_ident_expr(
        path: Vec<crate::ast::expr::HierPathSegment>,
        span: crate::ast::Span,
    ) -> Expression {
        Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path,
                span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        )
    }

    /// §25.9: a resolved virtual interface denotes a physical instance, not
    /// another class property. Root the rewritten path so a matching property
    /// name cannot rebind it again (e.g. `vif` bound to `vif.child`).
    fn resolved_iface_expr(
        path: Vec<crate::ast::expr::HierPathSegment>,
        span: crate::ast::Span,
    ) -> Expression {
        let mut expr = Self::hier_ident_expr(path, span);
        if let ExprKind::Ident(h) = &mut expr.kind {
            h.root = Some(crate::ast::expr::HierRoot::Root);
        }
        expr
    }

    /// The path segments of interface instance `bound` (`bus`, `top.u.bus`,
    /// `INT[1]`).
    pub(super) fn iface_path_segs(
        bound: &str,
        span: crate::ast::Span,
    ) -> Vec<crate::ast::expr::HierPathSegment> {
        bound
            .split('.')
            .map(|part| crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier {
                    name: part.to_string(),
                    span,
                },
                selects: Vec::new(),
                scoped: false,
            })
            .collect()
    }

    /// Could any name along the chain `e` be a vif property? The prefilter of
    /// [`vif_rebase_expr`] when no alias exists.
    pub(super) fn chain_may_name_vif(&self, e: &Expression) -> bool {
        // The member a chain SELECTS (`data` in `cfg.vif.data`, the method in
        // `cfg.vif.t()`, the leaf of a flat `d.vif.data`) is never a receiver:
        // start below it.
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => cur = expr,
                ExprKind::RangeSelect(__z) => cur = &__z.expr,
                _ => break,
            }
        }
        match &cur.kind {
            ExprKind::MemberAccess(bx_member_access37) => { let expr = &bx_member_access37.expr; cur = expr },
            ExprKind::Call(bx_call4) => { let func = &bx_call4.func; match &func.kind {
                ExprKind::MemberAccess(bx_member_access38) => { let expr = &bx_member_access38.expr; cur = expr },
                ExprKind::Ident(h) if h.path.len() >= 2 => {
                    return h.path[..h.path.len() - 1]
                        .iter()
                        .any(|s| self.vif_prop_name_possible(&s.name.name));
                }
                _ => return false,
            } },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                return h.path[..h.path.len() - 1]
                    .iter()
                    .any(|s| self.vif_prop_name_possible(&s.name.name));
            }
            _ => {}
        }
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access39) => {let (expr, member) = (&bx_member_access39.expr, &bx_member_access39.member);
                    if self.vif_prop_name_possible(&member.name) {
                        return true;
                    }
                    cur = expr;
                }
                ExprKind::Index { expr, .. } => { cur = expr },
            ExprKind::RangeSelect(bx_range_select3) => { let expr = &bx_range_select3.expr; cur = expr },
                ExprKind::Call(bx_call5) => { let func = &bx_call5.func; cur = func },
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Ident(h) => {
                    return h
                        .path
                        .iter()
                        .any(|s| self.vif_prop_name_possible(&s.name.name));
                }
                _ => return false,
            }
        }
    }

    /// §25.5: a modport-qualified reference spelled as a MEMBER CHAIN
    /// (`(ci.drv).bus_a` — how a task body parses the text; module level
    /// parses the same text as one flat ident) names the instance's own
    /// variable; the modport view only restricts directions. Rewrite the
    /// chain to the stripped FLAT ident so every consumer — reads, writes,
    /// NBAs — resolves the real signal, exactly as `strip_modport_segments`
    /// does inside `resolve_hier_name` for the flat spelling. None when no
    /// segment names a modport of the interface instance the preceding
    /// prefix resolves to.
    fn modport_strip_chain(&self, e: &Expression) -> Option<Expression> {
        if let Some(member) = self.indexed_modport_member(e) {
            return Some(member);
        }
        // Only a pure `.name` chain (or a flat multi-segment ident) has a
        // well-defined dotted spelling to strip; selects, calls and indices
        // keep their shape and stay with the machinery that owns them. An
        // inner segment must be spelled like some modport: the common chain
        // leaves here without allocating.
        let (root, names, span): (
            Option<crate::ast::expr::HierRoot>,
            Vec<String>,
            crate::ast::Span,
        ) = match &e.kind {
            ExprKind::Ident(h)
                if h.path.len() >= 3
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && h.path[1..h.path.len() - 1]
                        .iter()
                        .any(|s| self.modport_names.contains(s.name.name.as_str())) =>
            {
                (
                    h.root.clone(),
                    h.path.iter().map(|s| s.name.name.clone()).collect(),
                    h.span,
                )
            }
            ExprKind::MemberAccess(bx_member_access40) => {let inner = &bx_member_access40.expr;
                let mut cur: &Expression = inner;
                let mut inner_modport = false;
                while let ExprKind::MemberAccess(bx_member_access41) = &cur.kind {let (expr, member) = (&bx_member_access41.expr, &bx_member_access41.member);
                    inner_modport |= self.modport_names.contains(member.name.as_str());
                    cur = expr;
                }
                if !inner_modport {
                    return None;
                }
                let mut names: Vec<String> = Vec::new();
                let mut cur = e;
                while let ExprKind::MemberAccess(bx_member_access42) = &cur.kind {let (expr, member) = (&bx_member_access42.expr, &bx_member_access42.member);
                    names.push(member.name.clone());
                    cur = expr;
                }
                let ExprKind::Ident(h) = &cur.kind else {
                    return None;
                };
                if h.path.len() != 1 || !h.path[0].selects.is_empty() {
                    return None;
                }
                names.push(h.path[0].name.name.clone());
                names.reverse();
                if names.len() < 3 {
                    return None;
                }
                (h.root.clone(), names, e.span)
            }
            _ => return None,
        };
        let stripped = self.strip_modport_segments(&names.join("."))?;
        let path: Vec<crate::ast::expr::HierPathSegment> = stripped
            .split('.')
            .map(|part| crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier {
                    name: part.to_string(),
                    span,
                },
                selects: Vec::new(),
                scoped: false,
            })
            .collect();
        Some(Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root,
                module_scoped: false,
                path,
                span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        ))
    }

    /// Rewrite an expression chain whose RECEIVER is a bound virtual
    /// interface — at any depth, spelled any way [`vif_recv_target`]
    /// resolves — into a DIRECT access of the bound instance, so everything
    /// downstream (read, write, NBA, event and wait controls, clocking
    /// blocks, interface subroutine calls) sees the instance path, which
    /// already works in every shape. Inside a subroutine body the parser
    /// emits `MemberAccess`/`Index`/`Call` chains rather than one flat
    /// `Ident`; at module scope the same source is one flat `Ident`. `None`
    /// when no receiver in the chain is a bound vif — the common case, gated
    /// to a few emptiness and name checks.
    pub(super) fn vif_rebase_expr(&self, e: &Expression) -> Option<Expression> {
        // A definition-qualified self reference is an instance access even
        // without a virtual handle. Normalize the whole selected chain so
        // writes, reads and calls use the same instance as vif returns do.
        if let Some(local) = self.strip_own_definition_name(e) {
            return Some(local);
        }
        // §25.5: a modport-qualified chain (`(ci.drv).bus_a`, or the flat
        // `ci.drv.bus_a`) names the instance's own variable. Normalize it to
        // the stripped flat ident BEFORE the vif gates below — a design with
        // modports but no virtual interfaces never reaches them, and the
        // class-aggregate arms of the read/write paths would otherwise claim
        // the chain for heap storage.
        if !self.modport_names.is_empty()
            && let Some(stripped) = self.modport_strip_chain(e)
        {
            return Some(stripped);
        }
        let alias_possible = self.iface_alias_possible();
        // Returned handles live in the current receiver memo. They must not
        // enable collection-token lookup on every later member expression.
        let returned_possible = !self.recv_call_memo.is_empty();
        if !alias_possible
            && self.virtual_iface_bindings.is_empty()
            && self.static_vif_bindings.is_empty()
            && !self.vif_tokens_stored
            && !returned_possible
        {
            return None;
        }
        // Only CHAINS are rebased: a bare `v` read/write (or `d.v`, `varr[0]`)
        // is a HANDLE operation (`v2 = v;`, `v == null`) and stays untouched.
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => {}
            ExprKind::MemberAccess(_bx_member_access43) => { },
            ExprKind::Call(_bx_call6) => { },
            ExprKind::Index { .. } => { },
            ExprKind::RangeSelect(_bx_range_select4) => { }
            _ => return None,
        }
        if !alias_possible
            && !self.vif_tokens_stored
            && !returned_possible
            && !self.chain_may_name_vif(e)
        {
            return None;
        }
        let rebased = self.vif_rebase_chain(e)?;
        // §25.5, §25.9: a modport after the virtual interface (`vif.mp.cb`,
        // `vif.mp.cb.sig`) names the bound instance's own item, as the same
        // chain does at module scope (above). The rebased `bus.mp.cb` named
        // no clocking block, so `@(vif.mp.cb)` armed on nothing and
        // returned at once.
        if !self.modport_names.is_empty()
            && let Some(stripped) = self.modport_strip_chain(&rebased)
        {
            return Some(stripped);
        }
        Some(rebased)
    }

    /// The last name of every unpacked variable (array, queue, dynamic or
    /// associative array, unpacked structure) declared below a scope.
    fn scoped_unpacked_leaves(&self) -> &HashSet<String> {
        self.scoped_unpacked_leaves.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            let mut add = |name: &str| {
                if let Some((_, leaf)) = name.rsplit_once('.') {
                    let leaf = leaf.split('[').next().unwrap_or(leaf);
                    if !set.contains(leaf) {
                        set.insert(leaf.to_string());
                    }
                }
            };
            let m = &self.module;
            m.arrays.keys().for_each(|n| add(n));
            m.arrays_2d.keys().for_each(|n| add(n));
            m.arrays_nd.keys().for_each(|n| add(n));
            m.dynamic_arrays.iter().for_each(|n| add(n));
            m.queue_vars.iter().for_each(|n| add(n));
            m.associative_arrays.keys().for_each(|n| add(n));
            for (name, dt) in m.var_decl_types.as_map() {
                if name.contains('.') && self.unpacked_struct_of(dt).is_some() {
                    add(name);
                }
            }
            set
        })
    }

    /// §25.9, §7.6: the bound instance's variable for a member chain through
    /// a virtual interface that names an unpacked aggregate (an array, a
    /// queue, a dynamic or associative array, an unpacked structure), so the
    /// whole-aggregate copy, read and comparison paths, which resolve their
    /// operands by name, take the same variable a hierarchical reference
    /// does. `None` for any other expression, a scalar member included.
    pub(super) fn vif_aggregate_canon(&mut self, e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => {}
            ExprKind::MemberAccess(_bx_member_access44) => {}
            _ => return None,
        }
        // No virtual interface is bound (the gate of `vif_rebase_expr`), or
        // no name in the chain is an unpacked variable of any scope: the
        // common scalar access (`vif.valid = 1`) stops here.
        if !self.iface_alias_possible()
            && self.virtual_iface_bindings.is_empty()
            && self.static_vif_bindings.is_empty()
            && !self.vif_tokens_stored
            && self.recv_call_memo.is_empty()
        {
            return None;
        }
        let leaves = self.scoped_unpacked_leaves();
        let mut cur = e;
        let mut possible = false;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access45) => {let (expr, member) = (&bx_member_access45.expr, &bx_member_access45.member);
                    possible |= leaves.contains(member.name.as_str());
                    cur = expr;
                }
                ExprKind::Index { expr, .. } | ExprKind::Paren(expr) => cur = expr,
                ExprKind::Ident(h) => {
                    possible |= h.path[1..]
                        .iter()
                        .any(|s| leaves.contains(s.name.name.as_str()));
                    break;
                }
                _ => break,
            }
            if possible {
                break;
            }
        }
        if !possible {
            return None;
        }
        // §26.3: a handle held in a package (`pkg::vh.arr`) is stored under
        // its own name, as `vif_recv_target` reads it.
        let unqualified = if self.module.packages.is_empty() {
            None
        } else {
            self.strip_package_lvalue(e).or_else(|| match &e.kind {
                ExprKind::MemberAccess(bx_member_access46) => {let (expr, member) = (&bx_member_access46.expr, &bx_member_access46.member);
                    let recv = self.strip_package_lvalue(expr)?;
                    Some(Expression::new(
                        ExprKind::MemberAccess(Box::new(MemberAccessData {
                            expr: Box::new(recv),
                            member: member.clone(),
                            scoped: false,
                        })),
                        e.span,
                    ))
                }
                _ => None,
            })
        };
        let rebased = self.vif_rebase_expr(unqualified.as_ref().unwrap_or(e))?;
        // An array or collection of the instance under its stored name, one
        // flat identifier: the whole-array paths look their operand up by
        // it, and a one-segment name is not rebound through a property
        // again. (An associative array is none of the shapes
        // `is_unpacked_aggregate_operand` probes.)
        if let ExprKind::Ident(h) = &rebased.kind
            && h.path.iter().all(|s| s.selects.is_empty())
        {
            let flat = h
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            if self.has_assoc_entry(&flat)
                || self.has_dynamic_array(&flat)
                || self.has_queue_var(&flat)
                || self.has_array_entry(&flat)
                || self.module.arrays_2d.contains_key(&flat)
                || self.module.arrays_nd.contains_key(&flat)
            {
                return Some(Self::flat_name_ident(flat, rebased.span));
            }
        }
        self.is_unpacked_aggregate_operand(&rebased)
            .then_some(rebased)
    }

    /// A flattened path: the first prefix `path[..=i]` (with at least one
    /// segment after it) that is a bound vif is replaced by the bound
    /// instance's path.
    pub(super) fn vif_rebase_ident(
        &self,
        h: &crate::ast::expr::HierarchicalIdentifier,
        span: crate::ast::Span,
    ) -> Option<Expression> {
        if h.root.is_some() {
            return None;
        }
        let n = h.path.len();
        let alias_possible = self.iface_alias_possible();
        for i in 0..n.saturating_sub(1) {
            let seg = &h.path[i];
            let name = seg.name.name.as_str();
            if !(self.vif_prop_name_possible(name)
                || (i == 0 && (alias_possible || self.vif_tokens_stored))
                || (i != 0 && self.vif_tokens_stored && self.vif_member_leaf(name)))
            {
                continue;
            }
            let Some((bound, _)) = self.vif_recv_path(&h.path[..=i]) else {
                continue;
            };
            // IDENTITY REWRITE GUARD. Every consumer RE-ENTERS on the rewrite,
            // so a rewrite that reproduces its input recurses until the stack
            // dies. The universal UVM convention names the class property after
            // the interface instance (`virtual foo_if vif;` bound to
            // `foo_if vif()`), so `vif.x` would rebase to `vif.x`. Declining is
            // exactly equivalent: the path already names the instance.
            if i == 0 && seg.selects.is_empty() && bound == name {
                return None;
            }
            let mut segs = Self::iface_path_segs(&bound, span);
            segs.extend(h.path[i + 1..].iter().cloned());
            return Some(Self::resolved_iface_expr(segs, span));
        }
        None
    }

    /// Recursive half of [`vif_rebase_expr`]: the innermost receiver in the
    /// chain that is a bound vif becomes the instance identifier; the
    /// selects, members and call around it are rebuilt unchanged.
    pub(super) fn vif_rebase_chain(&self, e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() >= 2 => self.vif_rebase_ident(h, e.span),
            ExprKind::MemberAccess(bx_member_access47) => {let (recv, member) = (&bx_member_access47.expr, &bx_member_access47.member);
                if let Some((bound, _)) = self.vif_recv_target(recv) {
                    // Identity guard (see `vif_rebase_ident`): the receiver
                    // already names the bound instance.
                    if matches!(&recv.kind, ExprKind::Ident(rh)
                        if rh.path.len() == 1
                            && rh.path[0].selects.is_empty()
                            && rh.path[0].name.name == bound)
                    {
                        return None;
                    }
                    // The instance's member as ONE flat identifier — exactly
                    // the module-scope spelling `bus.data` of the same access,
                    // which every consumer (width inference and NBA targets
                    // included) resolves.
                    let mut segs = Self::iface_path_segs(&bound, e.span);
                    segs.push(crate::ast::expr::HierPathSegment {
                        name: member.clone(),
                        selects: Vec::new(),
                        scoped: false,
                    });
                    return Some(Self::resolved_iface_expr(segs, e.span));
                }
                let nb = self.vif_rebase_chain(recv)?;
                // A plain member of a rebased instance path stays flat too
                // (`cfg.vif.cb.data` → `bus.cb.data`).
                if let ExprKind::Ident(h) = &nb.kind {
                    let mut path = h.path.clone();
                    path.push(crate::ast::expr::HierPathSegment {
                        name: member.clone(),
                        selects: Vec::new(),
                        scoped: false,
                    });
                    return Some(Self::resolved_iface_expr(path, e.span));
                }
                Some(Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(nb),
                        member: member.clone(),
                        scoped: false,
                    })),
                    e.span,
                ))
            }
            ExprKind::Index { expr, index } => {
                let nb = self.vif_rebase_chain(expr)?;
                Some(Expression::new(
                    ExprKind::Index {
                        expr: Box::new(nb),
                        index: index.clone(),
                    },
                    e.span,
                ))
            }
            ExprKind::RangeSelect(bx_range_select5) => {let (expr, left, right, kind) = (&bx_range_select5.expr, &bx_range_select5.left, &bx_range_select5.right, &bx_range_select5.kind);
                let nb = self.vif_rebase_chain(expr)?;
                Some(Expression::new(
                    ExprKind::RangeSelect(Box::new(RangeSelectData {
                        expr: Box::new(nb),
                        left: left.clone(),
                        right: right.clone(),
                        kind: *kind,
                    })),
                    e.span,
                ))
            }
            ExprKind::Call(bx_call7) => {let (func, args) = (&bx_call7.func, &bx_call7.args);
                let nf = self.vif_rebase_chain(func)?;
                Some(Expression::new(
                    ExprKind::Call(Box::new(CallData {
                        func: Box::new(nf),
                        args: args.clone(),
                    })),
                    e.span,
                ))
            }
            _ => None,
        }
    }

    /// May some interface alias exist for any name (an alias frame entry or
    /// a module-level vif variable alias)?
    #[inline]
    pub(super) fn iface_alias_possible(&self) -> bool {
        self.local_vif_frame()
            .is_some_and(|m| !m.bindings.is_empty())
            || !self.viface_var_aliases.is_empty()
    }

    /// Could the bare name `raw` resolve through any virtual-interface
    /// source: an alias in the active frame or module scope, a vif property,
    /// a per-object type-parameterized vif binding, or an interface instance
    /// of that name? When false every vif lookup on it misses.
    pub(super) fn vif_name_possible(&self, raw: &str) -> bool {
        self.local_vif_frame()
            .is_some_and(|f| f.bindings.contains_key(raw))
            || (!self.viface_var_aliases.is_empty()
                && (self.viface_var_aliases.contains_key(raw)
                    || (!self.contested_pkg_vars.is_empty()
                        && self
                            .viface_var_aliases
                            .contains_key(self.vif_variable_name(raw).as_ref()))))
            || self.vif_prop_name_possible(raw)
            || self.this_has_prop_vif(raw)
            || self.is_interface_instance(raw)
    }

    /// Could `resolve_vif_rhs_name(e)` come back with an interface-instance
    /// name? Its sources: a vif binding (keyed by a vif property name), a
    /// frame-local alias, an interface instance reached by path (whose last
    /// segment is a tail of an instance path), or an element `a[i]` of an interface-instance array. When false the
    /// strict resolver returns None and callers filtering on
    /// `is_interface_instance` find nothing; the resolver only reads state.
    pub(super) fn vif_rhs_possible(&self, e: &Expression) -> bool {
        if !self.module.packages.is_empty()
            && let Some(stripped) = self.strip_package_lvalue(e)
        {
            return self.vif_rhs_possible(&stripped);
        }
        if let Some(local) = self.strip_own_definition_name(e) {
            return self.vif_rhs_possible(&local);
        }
        if !self.static_vif_names.is_empty() {
            let leaf = match &e.kind {
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                ExprKind::MemberAccess(bx_member_access48) => { let member = &bx_member_access48.member; Some(member.name.as_str()) },
                _ => None,
            };
            if leaf.is_some_and(|l| self.static_vif_names.contains(l)) {
                return true;
            }
        }
        // `o.leaf.mp`, `o.arr[1]`: a nested interface instance (#612).
        if !matches!(self.nested_iface_gate(e), (false, false)) {
            return true;
        }
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => self.vif_name_possible(&h.path[0].name.name),
            ExprKind::Ident(h) => {
                if h.path.iter().any(|s| !s.selects.is_empty()) {
                    return true;
                }
                let last = h.path[h.path.len() - 1].name.name.as_str();
                (h.path.len() == 2
                    && (self.is_interface_instance(&h.path[0].name.name)
                        || self.class_member_names().vif_props.contains(last)
                        // §25.9: `t.v` where `v` is a module-scope
                        // virtual-interface VARIABLE alias, e.g. an omitted
                        // formal's default.
                        || (h.path[0].name.name == self.module.name
                            && self.viface_var_aliases.contains_key(last))))
                    || self.iface_path_parts().0.contains(last)
            }
            ExprKind::MemberAccess(bx_member_access49) => {let (expr, member) = (&bx_member_access49.expr, &bx_member_access49.member);
                matches!(&expr.kind, ExprKind::Ident(bh)
                    if bh.path.len() == 1 && self.is_interface_instance(&bh.path[0].name.name))
                    || self
                        .class_member_names()
                        .vif_props
                        .contains(member.name.as_str())
                    || self.iface_path_parts().0.contains(member.name.as_str())
                    // §25.9: `t.v` where `v` is a module-scope virtual-interface
                    // VARIABLE alias, e.g. an omitted formal's default.
                    || (matches!(&expr.kind, ExprKind::Ident(bh)
                            if bh.path.len() == 1
                                && bh.path[0].name.name == self.module.name)
                        && self.viface_var_aliases.contains_key(member.name.as_str()))
            }
            ExprKind::Index { expr: base, .. } => {
                if self.vif_tokens_stored && self.static_vif_key(base).is_some() {
                    return true;
                }
                match &base.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 => {
                        let n = h.path[0].name.name.as_str();
                        self.iface_path_parts().1.contains(n)
                        // §25.10: an element of a vif array / collection
                        // (`vq[i]`, `pa[i]`).
                        || self.vif_prop_name_possible(n)
                        || self
                            .local_vif_frame()
                            .is_some_and(|f| f.bindings.contains_key(n))
                        || self.this_has_prop_vif(n)
                        || self.module.var_decl_types.get(n)
                            .is_some_and(|dt| self.is_virtual_iface_type(dt))
                        || (self.vif_tokens_stored && self.vif_collection(n))
                    }
                    ExprKind::Ident(h) => h
                        .path
                        .last()
                        .is_some_and(|s| self.vif_prop_name_possible(&s.name.name)),
                    ExprKind::MemberAccess(bx_member_access50) => {let member = &bx_member_access50.member;
                        self.vif_prop_name_possible(&member.name)
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Every `.`-separated tail of an interface-instance path (the path
    /// included), and every prefix of one that ends before a `[` (with its
    /// last segment alone).
    pub(super) fn iface_path_parts(&self) -> &(HashSet<String>, HashSet<String>) {
        self.iface_path_parts.get_or_init(|| {
            let mut tails: HashSet<String> = HashSet::default();
            let mut heads: HashSet<String> = HashSet::default();
            for inst in self
                .module
                .instances
                .iter()
                .filter(|i| self.module.interfaces.contains(i.def_name.as_str()))
            {
                let p = inst.path.as_str();
                tails.insert(p.to_string());
                for (k, c) in p.char_indices() {
                    match c {
                        '.' => {
                            tails.insert(p[k + 1..].to_string());
                        }
                        '[' => {
                            heads.insert(p[..k].to_string());
                            // The array's own name, for `o.arr[1]` (#612).
                            if let Some(leaf) = p[..k].rsplit('.').next() {
                                heads.insert(leaf.to_string());
                            }
                        }
                        _ => {}
                    }
                }
            }
            (tails, heads)
        })
    }

    /// §26.3: binding keys follow the same package ownership as signal
    /// storage. A frame local still hides an imported package variable.
    pub(super) fn vif_variable_name<'a>(&self, name: &'a str) -> std::borrow::Cow<'a, str> {
        let (base, suffix) = name
            .split_once('[')
            .map_or((name, ""), |(base, _)| (base, &name[base.len()..]));
        if !self.contested_pkg_vars.contains(base)
            || self
                .local_stack
                .last()
                .is_some_and(|f| f.contains_key(base))
        {
            return std::borrow::Cow::Borrowed(name);
        }
        let qualified = match self.pkg_scope_stack.last().and_then(|p| p.as_deref()) {
            Some(pkg) => self.pkg_var_storage(pkg, base),
            None => self.contested_pkg_var_in_scope(base),
        };
        match qualified {
            Some(mut qualified) => {
                qualified.push_str(suffix);
                std::borrow::Cow::Owned(qualified)
            }
            None => std::borrow::Cow::Borrowed(name),
        }
    }

    /// §23.9/§25.9: per-frame virtual-interface formal and local aliases.
    /// Returns `Some(Some(inst))` if bound, `Some(None)` if declared vif and
    /// unbound (`null`), or `None` if `name` is not a vif alias in this frame.
    pub(super) fn vif_frame_alias(&self, name: &str) -> Option<Option<String>> {
        let frame = self.local_vif_frame()?;
        let bound = frame.bindings.get(name)?;
        if frame.is_task_frame
            && let Some(storage) = self.ref_alias_stack.last().and_then(|m| m.get(name))
        {
            let b = self
                .ref_alias_peek(storage)
                .and_then(|v| v.to_u64())
                .and_then(|t| self.iface_by_token(t))
                .map(str::to_string);
            return Some(b);
        }
        if bound.is_empty() {
            return Some(None);
        }
        self.is_interface_instance(bound)
            .then(|| Some(bound.clone()))
    }

    pub(super) fn iface_alias_for(&self, name: &str) -> Option<String> {
        if let Some(frame) = self.local_vif_frame()
            && let Some(b) = frame.bindings.get(name)
        {
            if frame.is_task_frame
                && let Some(storage) = self.ref_alias_stack.last().and_then(|m| m.get(name))
            {
                return self
                    .ref_alias_peek(storage)
                    .and_then(|v| v.to_u64())
                    .and_then(|t| self.iface_by_token(t))
                    .map(str::to_string);
            }
            return (!b.is_empty()).then(|| b.clone());
        }
        if self.viface_var_aliases.is_empty() {
            return None; // fast path: no vif variables bound anywhere
        }
        let bound = self
            .viface_var_aliases
            .get(self.vif_variable_name(name).as_ref())?;
        // §23.9 / §8.4: a frame-local or class property hides an enclosing
        // module variable. Formal aliases above still take precedence.
        if self
            .local_stack
            .last()
            .is_some_and(|frame| frame.contains_key(name))
        {
            return None;
        }
        let class = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .and_then(|handle| self.heap.get(handle).and_then(|object| object.as_ref()))
            .map(|object| object.class_name.as_str())
            .or_else(|| {
                self.class_context_stack
                    .last()
                    .and_then(|class| class.as_deref())
            });
        if class.is_some_and(|class| self.class_vif_decl(class, name).is_some()) {
            return None;
        }
        Some(bound.clone())
    }

    /// §26.3: the task a `pkg::t` callee names — the package-qualified key
    /// elaboration gives a colliding declaration, else the hoisted bare one.
    /// None unless the head is a registered package that no signal shadows.
    pub(super) fn package_task_target(
        &mut self,
        func: &Expression,
    ) -> Option<std::rc::Rc<TaskDeclaration>> {
        let (pkg, name) = match &func.kind {
            ExprKind::Ident(h)
                if h.path.len() == 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                (h.path[0].name.name.clone(), h.path[1].name.name.clone())
            }
            ExprKind::MemberAccess(bx_member_access51) => { let (recv, member) = (&bx_member_access51.expr, &bx_member_access51.member); match &recv.kind {
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                    (h.path[0].name.name.clone(), member.name.clone())
                }
                _ => return None,
            } },
            _ => return None,
        };
        if !self.module.packages.contains(&pkg)
            || self.signal_name_to_id.contains_key(pkg.as_str())
            || self.sig_contains_key(&pkg)
        {
            return None;
        }
        let qualified = format!("{}::{}", pkg, name);
        // §26.3: P::f cannot enable a local blocking task named f.
        if self.module.functions.contains_key(&qualified) {
            return None;
        }
        self.task_decl_rc(&qualified)
            .or_else(|| self.task_decl_rc(&name))
    }

    /// Resolve a dotted/interface task ENABLE target to its full key in
    /// `module.tasks` ("u_if.sample_one"), or None if the callee is not a
    /// known hierarchical/interface task. Handles both syntactic forms
    /// (flattened multi-segment Ident, and MemberAccess in class bodies)
    /// and both binding shapes: a vif alias/property on the HEAD name
    /// (`vif.t()`), and a vif property reached through a handle chain
    /// (`cfg.vif.t()`, `this.vif.t()` — the owner object is evaluated and
    /// its property binding consulted).
    pub(super) fn resolve_hier_task_target(&self, func: &Expression) -> Option<String> {
        // §25.8/§25.9: a callee reached through a bound virtual-interface
        // receiver (`cfg.vif.t()`, `d.a.cfg.vif.t()`, `vifs[i].t()`) names the
        // bound instance's task.
        if let Some(rebased) = self.vif_rebase_expr(func) {
            return self.resolve_hier_task_target(&rebased);
        }
        // The path itself, else under the executing scope and upward (§23.8).
        let in_tasks = |full: String| -> Option<String> {
            if self.module.tasks.contains_key(&full) {
                Some(full)
            } else {
                self.scoped_subroutine_key(&full)
                    .filter(|p| self.module.tasks.contains_key(p))
            }
        };
        // Form 1: head-name binding — alias/formal, then the §25.8
        // class-property binding on the current `this`.
        let head_parts: Option<(String, Vec<String>)> = match &func.kind {
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|sg| sg.selects.is_empty()) =>
            {
                Some((
                    h.path[0].name.name.clone(),
                    h.path[1..].iter().map(|sg| sg.name.name.clone()).collect(),
                ))
            }
            // Inside a subroutine body a dotted name parses as a MemberAccess
            // chain — `ai.bi.tick` is `(ai.bi).tick` — so flatten the whole
            // chain down to its select-free root, not just one level. With
            // only one level a three-segment enable in a task never inlined:
            // it ran synchronously and its `#delay` loop outlived `$finish`.
            ExprKind::MemberAccess(_bx_member_access52) => {
                let mut members: Vec<String> = Vec::new();
                let mut cur = func;
                loop {
                    match &cur.kind {
                        ExprKind::MemberAccess(bx_member_access53) => {let (recv, member) = (&bx_member_access53.expr, &bx_member_access53.member);
                            members.push(member.name.clone());
                            cur = recv;
                        }
                        ExprKind::Ident(h1)
                            if !h1.path.is_empty()
                                && h1.path.iter().all(|sg| sg.selects.is_empty()) =>
                        {
                            let mut tail: Vec<String> =
                                h1.path[1..].iter().map(|sg| sg.name.name.clone()).collect();
                            tail.extend(members.into_iter().rev());
                            break Some((h1.path[0].name.name.clone(), tail));
                        }
                        _ => break None,
                    }
                }
            }
            _ => None,
        };
        if let Some((head, tail)) = head_parts {
            let head_owned = self
                .iface_alias_for(&head)
                .or_else(|| {
                    let this_h = self.this_stack.last().copied().flatten()?;
                    self.virtual_iface_bindings
                        .get(&(this_h, head.clone()))
                        .map(|(bound, _)| bound.clone())
                })
                .unwrap_or(head);
            let mut segs: Vec<&str> = vec![head_owned.as_str()];
            segs.extend(tail.iter().map(|t| t.as_str()));
            if let Some(full) = in_tasks(segs.join(".")) {
                return Some(full);
            }
        } else if let Some(segs) = self.hier_segments(func) {
            // A path through generate-block / instance-array selects
            // (`g[0].a.d.wait_rst()`) names the task by its evaluated path.
            if segs.len() >= 2 && segs.iter().any(|sg| sg.contains('[')) {
                if let Some(full) = in_tasks(segs.join(".")) {
                    return Some(full);
                }
            }
        }
        // Form 2: nested owner — split the callee into
        // (owner expr, vif property, method) and consult the owner OBJECT's
        // property binding.
        let (owner, prop, meth): (Expression, String, String) = match &func.kind {
            ExprKind::Ident(h)
                if h.path.len() >= 3 && h.path.iter().all(|sg| sg.selects.is_empty()) =>
            {
                let n = h.path.len();
                let mut owner_h = h.clone();
                owner_h.path.truncate(n - 2);
                (
                    Expression::new(ExprKind::Ident(Box::new(*owner_h)), func.span),
                    h.path[n - 2].name.name.clone(),
                    h.path[n - 1].name.name.clone(),
                )
            }
            ExprKind::MemberAccess(bx_member_access54) => { let (recv, member) = (&bx_member_access54.expr, &bx_member_access54.member); match &recv.kind {
                ExprKind::MemberAccess(bx_member_access55) => { let (r2, p2) = (&bx_member_access55.expr, &bx_member_access55.member); ((**r2).clone(), p2.name.clone(), member.name.clone()) },
                ExprKind::Ident(h1)
                    if h1.path.len() >= 2 && h1.path.iter().all(|sg| sg.selects.is_empty()) =>
                {
                    let n = h1.path.len();
                    let mut owner_h = h1.clone();
                    owner_h.path.truncate(n - 1);
                    (
                        Expression::new(ExprKind::Ident(Box::new(*owner_h)), recv.span),
                        h1.path[n - 1].name.name.clone(),
                        member.name.clone(),
                    )
                }
                _ => return None,
            } },
            _ => return None,
        };
        let oh = self.eval_handle_expr(&owner)?;
        if oh == 0 {
            return None;
        }
        let bound = self.virtual_iface_bindings.get(&(oh, prop))?.0.clone();
        in_tasks(format!("{}.{}", bound, meth))
    }

    pub(super) fn indexed_iface_alias_for(&self, expr: &Expression) -> Option<String> {
        let ExprKind::Index { expr: base, index } = &expr.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let idx = self.eval_scalar_self(index)?;
        self.iface_alias_for(&format!("{}[{}]", h.path[0].name.name, idx))
    }

    /// Is `path` an elaborated INTERFACE instance (e.g. `bus` of
    /// definition `bus_if`)? Used to validate the RHS of a
    /// `vif = <instance>` alias assignment (LRM §25.9) so an unrelated
    /// value assignment never records a bogus alias.
    /// Could `lv` be an element of a multi-dimensional vif array — two or
    /// more index selects (nested or on one segment) down to a name some
    /// class declares as a vif property, or to a variable that is such an
    /// array? A cheap name gate, no evaluation.
    pub(super) fn vif_nd_elem_lvalue(&self, lv: &Expression) -> bool {
        if self.module.interfaces.is_empty() {
            return false;
        }
        let mut depth = 0usize;
        let mut cur = lv;
        while let ExprKind::Index { expr, .. } = &cur.kind {
            depth += 1;
            cur = expr;
        }
        match &cur.kind {
            ExprKind::MemberAccess(bx_member_access56) => {let member = &bx_member_access56.member;
                depth >= 2 && self.vif_prop_name_possible(&member.name)
            }
            ExprKind::Ident(h) => h.path.last().is_some_and(|s| {
                depth + s.selects.len() >= 2
                    && (self.vif_prop_name_possible(&s.name.name)
                        || h.path.len() == 1 && self.vif_array_rank(&s.name.name) == depth)
            }),
            _ => false,
        }
    }

    /// §10.9.1, §7.6: assign an array of virtual interfaces of several
    /// dimensions, a row of one, or an array of them in a structure, from an
    /// assignment pattern or another such array.
    pub(super) fn bind_vif_array_aggregate(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        let Some(bound) = self.capture_vif_array(lvalue, rvalue, 2) else {
            return false;
        };
        for (elem, inst) in bound {
            let operand = Self::bound_iface_expr(inst.as_deref(), elem.span);
            let stmt = Statement::new(
                StatementKind::BlockingAssign {
                    lvalue: elem.clone(),
                    rvalue: operand.clone(),
                },
                elem.span,
            );
            self.exec_stmt_blocking_assign(&stmt, &elem, &operand);
        }
        true
    }

    /// Each element of the array of virtual interfaces `lvalue` with the
    /// instance that `rvalue` gives it. Every operand is read before any
    /// element is bound, since `x = '{x[1], x[0]}` can name what it
    /// replaces. `None` for anything else, or an array variable of fewer
    /// than `min_rank` dimensions.
    pub(super) fn capture_vif_array(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        min_rank: usize,
    ) -> Option<Vec<(Expression, Option<String>)>> {
        if !self.any_vif_possible()
            || !matches!(
                Self::unparen(rvalue).kind,
                ExprKind::AssignmentPattern(_)
                    | ExprKind::Ident(_)
                    | ExprKind::Index { .. }
                    | ExprKind::MemberAccess(_)
            )
        {
            return None;
        }
        let dims = self.vif_row_dims(lvalue, min_rank)?;
        let mut elems = Vec::new();
        if !self.collect_vif_elems(lvalue, &dims, rvalue, &mut elems) {
            return None;
        }
        Some(
            elems
                .into_iter()
                .map(|(elem, operand)| (elem, self.vif_named_now(&operand)))
                .collect(),
        )
    }

    /// The dimensions left of `e`, a fixed-size array of virtual interfaces
    /// or a row of one, as declared: a variable or a class property of at
    /// least `min_rank` dimensions, or a member of a structure.
    fn vif_row_dims(&self, e: &Expression, min_rank: usize) -> Option<Vec<(i64, i64)>> {
        let mut depth = 0;
        let mut root = e;
        while let ExprKind::Index { expr, .. } = &root.kind {
            depth += 1;
            root = expr;
        }
        let (dims, of_structure) = self.vif_array_dims(root)?;
        let ranked = of_structure || dims.len() >= min_rank;
        (ranked && depth < dims.len()).then(|| dims[depth..].to_vec())
    }

    /// The dimensions of the fixed-size array of virtual interfaces `root`,
    /// a variable, a class property or a member of a structure, and whether
    /// it is the last.
    fn vif_array_dims(&self, root: &Expression) -> Option<(Vec<(i64, i64)>, bool)> {
        let member = match &root.kind {
            ExprKind::Ident(h) if h.path.last()?.selects.is_empty() => {
                h.path.last()?.name.name.as_str()
            }
            ExprKind::MemberAccess(m) => m.member.name.as_str(),
            _ => return None,
        };
        if let ExprKind::Ident(h) = &root.kind
            && h.path.len() == 1
            && self.vif_array_rank(member) > 0
        {
            return (!self.vif_collection_sized_at_run_time(member))
                .then(|| self.fixed_array_dims(member))?
                .map(|dims| (dims, false));
        }
        let owner = match &root.kind {
            _ if !self.vif_prop_name_possible(member) => None,
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let this = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .filter(|&h| h != 0);
                this.and_then(|h| Some(self.heap.get(h)?.as_ref()?.class_name.as_str()))
            }
            ExprKind::Ident(h) => self
                .vif_owner_of_path(&h.path[..h.path.len() - 1])
                .map(|o| o.0),
            ExprKind::MemberAccess(m) => self.vif_owner_of_expr(&m.expr).map(|o| o.0),
            _ => None,
        };
        if let Some(class) = owner {
            let (decl, _) = self.class_vif_decl(class, member)?;
            let cd = self.module.classes.get(decl)?;
            return (cd.array_prop_decl_dims.get(member))
                .or_else(|| cd.array_nd_properties.get(member).map(|a| &a.0))
                .or_else(|| cd.static_nd_arrays.get(member).map(|a| &a.0))
                .map(|dims| (dims.clone(), false));
        }
        let cell = self.vif_member_cell(root)?.1;
        let (dt, dims) = self.flat_path_dim_bounds(&cell)?;
        if !self.is_virtual_iface_type(&dt) || self.vif_collection_sized_at_run_time(&cell) {
            return None;
        }
        dims.map(|dims| (dims, true))
    }

    /// The declared dimensions of the fixed-size unpacked array `name`.
    fn fixed_array_dims(&self, name: &str) -> Option<Vec<(i64, i64)>> {
        let m = &self.module;
        let ranges = match (
            m.arrays_nd.get(name),
            m.arrays_2d.get(name),
            m.arrays.get(name),
        ) {
            (Some((dims, _)), ..) => dims.clone(),
            (_, Some((a, b, _)), _) => vec![*a, *b],
            (.., Some((lo, hi, _))) if m.descending_arrays.contains(name) => vec![(*hi, *lo)],
            (.., Some((lo, hi, _))) => vec![(*lo, *hi)],
            _ => return None,
        };
        match m.unpacked_decl_dims.get(name) {
            Some(dims) if dims.len() == ranges.len() => Some(dims.to_vec()),
            _ => Some(ranges),
        }
    }

    /// The dimension of the array of interface instances that `e` names.
    fn iface_array_dims(&self, e: &Expression) -> Option<(i64, i64)> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let [only] = h.path.as_slice() else {
            return None;
        };
        let name = only.name.name.as_str();
        let count = self.iface_instance_array(name)?.len() as i64;
        let declared = self
            .module
            .unpacked_decl_dims
            .get(name)
            .and_then(|d| d.first().copied());
        let dims = declared.unwrap_or((0, count - 1));
        self.is_interface_instance(&format!("{name}[{}]", dims.0))
            .then_some(dims)
    }

    /// Pair each element of `target`, of dimensions `dims`, with its operand
    /// in `value`, left to right.
    fn collect_vif_elems(
        &self,
        target: &Expression,
        dims: &[(i64, i64)],
        value: &Expression,
        out: &mut Vec<(Expression, Expression)>,
    ) -> bool {
        let Some(((left, right), rest)) = dims.split_first() else {
            out.push((target.clone(), value.clone()));
            return true;
        };
        let count = left.abs_diff(*right) as usize + 1;
        let at = |base: &Expression, (left, right): (i64, i64), k: usize| {
            let index = if left <= right {
                left + k as i64
            } else {
                left - k as i64
            };
            Expression::new(
                ExprKind::Index {
                    expr: Box::new(base.clone()),
                    index: Box::new(Self::int_literal_expr(index, base.span)),
                },
                base.span,
            )
        };
        let value = Self::unparen(value);
        let operands: Vec<Expression> = match &value.kind {
            ExprKind::AssignmentPattern(items)
                if items.len() == count
                    && items
                        .iter()
                        .all(|i| matches!(i, AssignmentPatternItem::Ordered(_))) =>
            {
                items.iter().map(|i| i.expr().clone()).collect()
            }
            ExprKind::AssignmentPattern(items) => match items.as_slice() {
                [AssignmentPatternItem::Default(e)] => {
                    let each = if rest.is_empty() {
                        e.clone()
                    } else {
                        value.clone()
                    };
                    vec![each; count]
                }
                _ => return false,
            },
            _ => {
                let from = match self.vif_row_dims(value, 1) {
                    Some(from) if from.len() == dims.len() => from[0],
                    None if rest.is_empty() => match self.iface_array_dims(value) {
                        Some(from) => from,
                        None => return false,
                    },
                    _ => return false,
                };
                if from.0.abs_diff(from.1) as usize + 1 != count {
                    return false;
                }
                (0..count).map(|k| at(value, from, k)).collect()
            }
        };
        (operands.iter().enumerate()).all(|(k, operand)| {
            self.collect_vif_elems(&at(target, (*left, *right), k), rest, operand, out)
        })
    }

    /// §25.10: the number of fixed unpacked dimensions of the variable `name`
    /// when it is an array of virtual interfaces, else 0.
    fn vif_array_rank(&self, name: &str) -> usize {
        let m = &self.module;
        let vif = (m.var_decl_types.get(name)).is_some_and(|dt| self.is_virtual_iface_type(dt));
        if !vif {
            0
        } else if let Some(shape) = m.arrays_nd.get(name) {
            shape.0.len()
        } else if m.arrays_2d.contains_key(name) {
            2
        } else {
            usize::from(m.arrays.contains_key(name))
        }
    }

    /// The interface instance that `e` names, when it is the name
    /// `bound_iface_expr` gives one.
    fn bound_iface_name<'e>(&self, e: &'e Expression) -> Option<&'e str> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let [only] = h.path.as_slice() else {
            return None;
        };
        (h.root == Some(crate::ast::expr::HierRoot::Root)
            && self.is_interface_instance(&only.name.name))
        .then_some(only.name.name.as_str())
    }

    /// §25.9: an operand that names interface instance `inst`, or null, in
    /// every scope.
    pub(super) fn bound_iface_expr(inst: Option<&str>, span: crate::ast::Span) -> Expression {
        let Some(inst) = inst else {
            return Expression::new(ExprKind::Null, span);
        };
        Self::resolved_iface_expr(
            vec![crate::ast::expr::HierPathSegment {
                name: crate::ast::Identifier {
                    name: inst.to_string(),
                    span,
                },
                selects: Vec::new(),
                scoped: false,
            }],
            span,
        )
    }

    /// §25.9: is `lv` one virtual interface: a variable, an element of an
    /// array of them, a class property or a structure member?
    fn names_one_vif(&self, lv: &Expression) -> bool {
        let mut depth = 0;
        let mut root = lv;
        while let ExprKind::Index { expr, .. } | ExprKind::Paren(expr) = &root.kind {
            depth += usize::from(matches!(root.kind, ExprKind::Index { .. }));
            root = expr;
        }
        if let ExprKind::Ident(h) = &root.kind
            && let [only] = h.path.as_slice()
            && only.selects.is_empty()
        {
            let name = self.vif_variable_name(&only.name.name);
            if (self.module.var_decl_types.get(name.as_ref()))
                .is_some_and(|dt| self.is_virtual_iface_type(dt))
            {
                return !self.vif_collection_sized_at_run_time(&name)
                    && self.vif_array_rank(&name) == depth;
            }
        }
        if self.vif_member_store(lv).is_some() {
            return true;
        }
        // A property of an object. A variable of an instance (`u.i`) can have
        // the name of a property and of an interface instance.
        let property = match &root.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            ExprKind::MemberAccess(m) => Some(m.member.name.as_str()),
            _ => None,
        };
        property.is_some_and(|p| self.vif_prop_name_possible(p))
            && !Self::flatten_member_path(root)
                .is_some_and(|segs| self.signal_name_to_id.contains_key(segs.join(".").as_str()))
            && (self.vif_operand(lv).is_some()
                || depth > 1
                    && self
                        .vif_array_dims(root)
                        .is_some_and(|(d, _)| d.len() == depth))
    }

    fn vif_collection_sized_at_run_time(&self, name: &str) -> bool {
        self.has_dynamic_array(name) || self.has_queue_var(name) || self.has_assoc_entry(name)
    }

    /// §10.4.2, §9.4.5: the interface instance that `lhs <= rhs`, or an
    /// assignment with a timing control of its own, binds to the virtual
    /// interface `lhs`, taken when the statement runs; `Some(None)` for null.
    /// `None` when `lhs` is no virtual interface.
    pub(super) fn capture_vif_rhs(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<Option<String>> {
        if !self.any_vif_possible() || !self.names_one_vif(lhs) {
            return None;
        }
        Some(self.vif_named_now(rhs))
    }

    /// The interface instance that the operand `rhs` names now.
    pub(super) fn vif_named_now(&mut self, rhs: &Expression) -> Option<String> {
        let mut rhs = Self::unparen(rhs);
        while let ExprKind::Conditional {
            condition,
            then_expr,
            else_expr,
        } = &rhs.kind
        {
            let taken = self.eval_expr(condition).is_true();
            rhs = Self::unparen(if taken { then_expr } else { else_expr });
        }
        match &rhs.kind {
            ExprKind::Null => None,
            ExprKind::Call(_) => {
                self.last_vif_return = None;
                self.pending_vif_return = None;
                let value = self.eval_expr(rhs);
                let pending = self.pending_vif_return.take();
                self.last_vif_return.take().or(pending).or_else(|| {
                    let token = value.to_u64()?;
                    self.iface_by_token(token).map(str::to_string)
                })
            }
            _ => match self.vif_operand_eval(rhs) {
                Some(bound) => bound,
                None => self.resolve_vif_rhs_name_strict(rhs),
            },
        }
        .filter(|inst| !inst.is_empty())
    }

    /// §25.3: the instance paths of the interface instance ARRAY `base`
    /// (`intf[0]`, `intf[1]`, …), in index order; `None` when no instance
    /// `base[i]` exists.
    pub(super) fn iface_instance_array(&self, base: &str) -> Option<Vec<String>> {
        if self.module.interfaces.is_empty() || self.is_interface_instance(base) {
            return None;
        }
        let mut found: Vec<(i64, String)> = self
            .module
            .instances
            .iter()
            .filter(|i| self.module.interfaces.contains(i.def_name.as_str()))
            .filter_map(|i| {
                let rest = i.path.strip_prefix(base)?.strip_prefix('[')?;
                let idx: i64 = rest.strip_suffix(']')?.parse().ok()?;
                Some((idx, i.path.to_string()))
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        found.sort_by_key(|(i, _)| *i);
        Some(found.into_iter().map(|(_, p)| p).collect())
    }

    pub(super) fn is_interface_instance(&self, path: &str) -> bool {
        // Built once: the instance list is fixed after elaboration, and this
        // is asked per virtual-interface operand at run time (a linear scan
        // with a string compare per instance was 1.5 % of a c910 run).
        let set = self.iface_instance_paths.get_or_init(|| {
            self.module
                .instances
                .iter()
                .filter(|i| self.module.interfaces.contains(i.def_name.as_str()))
                .map(|i| i.path.to_string())
                .collect()
        });
        set.contains(path)
    }

    /// §25.9: the VALUE a virtual interface bound to instance `path` holds —
    /// a non-null token derived from the path (FNV-1a folded to 31 bits, low
    /// bit set), the same for every holder, so handles compare equal exactly
    /// when they name the same instance.
    pub(super) fn iface_handle_token(path: &str) -> u64 {
        let mut hsh: u64 = 0xcbf29ce484222325;
        for b in path.bytes() {
            hsh ^= b as u64;
            hsh = hsh.wrapping_mul(0x100000001b3);
        }
        (hsh & 0x7FFF_FFFF) | 1
    }

    /// The interface instance a virtual-interface VALUE names (the inverse
    /// of [`iface_handle_token`]) — how a vif held in storage with no binding
    /// slot (a queue, dynamic or associative array element) resolves.
    pub(super) fn iface_by_token(&self, token: u64) -> Option<&str> {
        self.iface_by_token
            .get_or_init(|| {
                self.module
                    .instances
                    .iter()
                    .filter(|i| self.module.interfaces.contains(i.def_name.as_str()))
                    .map(|i| (Self::iface_handle_token(&i.path), i.path.to_string()))
                    .collect()
            })
            .get(&token)
            .map(String::as_str)
    }

    /// Is the collection stored as `coll` — a class property's
    /// `<handle>#<prop>` store or a plain variable — declared with
    /// virtual-interface elements (`virtual bus_if vq[$]`)?
    pub(super) fn vif_collection(&self, coll: &str) -> bool {
        if self.module.interfaces.is_empty() {
            return false;
        }
        match coll.split_once('#') {
            // §13.5.1/§25.9: the per-call store of a collection FORMAL or a
            // subroutine-local collection (`@f#7`, `formal_dyn_key` /
            // `declare_local_dyn`) carries the declared element type.
            Some(_) if coll.starts_with('@') => self
                .module
                .var_decl_types
                .get(coll)
                .is_some_and(|dt| self.is_virtual_iface_type(dt)),
            Some((h, _)) if h.parse::<usize>().is_err() => self.static_vif_collection(coll),
            Some((h, prop)) => {
                self.vif_prop_name_possible(prop)
                    && h.parse::<usize>()
                        .ok()
                        .and_then(|h| self.heap.get(h)?.as_ref())
                        .is_some_and(|i| self.class_vif_decl(&i.class_name, prop).is_some())
            }
            None => {
                self.module
                    .var_decl_types
                    .get(coll)
                    .is_some_and(|dt| self.is_virtual_iface_type(dt))
                    || self.static_vif_collection(coll)
            }
        }
    }

    /// §8.9/§25.9: is `coll` the store of a STATIC collection some class
    /// declares with virtual-interface elements (`static virtual pif pq[$]`,
    /// stored bare or as `Cls::pq`)?
    pub(super) fn static_vif_collection(&self, coll: &str) -> bool {
        let leaf = coll.rsplit("::").next().unwrap_or(coll);
        if self.vif_prop_name_possible(leaf)
            && self.module.classes.values().any(|cd| {
                cd.virtual_iface_properties.contains_key(leaf)
                    && cd.static_collections.iter().any(|(n, ..)| n == leaf)
            })
        {
            return true;
        }
        let Some((base, _)) = &self.current_spec else {
            return false;
        };
        let Some(cd) = self.module.classes.get(base) else {
            return false;
        };
        cd.static_collections.iter().any(|(n, ..)| n == leaf)
            && cd
                .property_types
                .get(leaf)
                .is_some_and(|dt| self.is_virtual_iface_type(dt))
    }

    /// §25.9: does `dt` denote a virtual-interface handle type — `virtual
    /// <iface>[.modport]` spelled out, a bare interface type name, or a
    /// typedef chain (package-scoped, `$unit` or local) ending at either?
    /// Is `dt` a class handle type (a class name, through typedefs)?
    pub(super) fn dt_is_class_handle(dt: &DataType, module: &ElaboratedModule) -> bool {
        match super::elaborate::resolve_typedef_chain(dt, &module.typedef_types) {
            DataType::TypeReference { name, .. } => {
                (module.classes.contains_key(&name.name.name)
                    && !module.interfaces.contains(&name.name.name))
                    // §15.3, §15.4, §9.7: the built-in classes of package
                    // `std`; a handle of one starts null like any other.
                    || (matches!(
                        name.name.name.as_str(),
                        "mailbox" | "semaphore" | "process"
                    ) && name.scopes.iter().all(|s| s.name.name == "std")
                        && !module.typedef_types.contains_key(&name.name.name))
            }
            _ => false,
        }
    }

    /// True when a resolved concrete type NAME denotes a class handle. Mirrors
    /// `dt_is_class_handle` for the case where the concrete type of a CLASS
    /// TYPE PARAMETER has already been resolved to a name string (e.g. `T`
    /// bound to `item` in a specialization), so a `function T f()` return
    /// variable is seeded null rather than x.
    pub(super) fn dt_name_is_class_handle(name: &str, module: &ElaboratedModule) -> bool {
        let base = name.trim();
        (module.classes.contains_key(base) && !module.interfaces.contains(base))
            || (matches!(base, "mailbox" | "semaphore" | "process")
                && !module.typedef_types.contains_key(base))
    }

    /// §6.18, §8.23, A.2.2.1 `[ class_scope ] type_identifier`: the target of
    /// a virtual-interface typedef reached through a class scope —
    /// `C::vif_t`, `C#(8)::vif_t`, `cfg_t::vif_t` (a typedef of a
    /// specialization), `pkg::C::vif_t`, or a base class's typedef through a
    /// derived class. Elaboration keys a class typedef `<class>::<leaf>` and
    /// the bare leaf only when one class declares it, so the scope as written
    /// reached nothing and the declaration was not a virtual interface. None
    /// for a leaf no class declares as a virtual-interface typedef.
    pub(super) fn class_scope_vif_typedef(
        &self,
        name: &crate::ast::types::TypeName,
    ) -> Option<&DataType> {
        if name.scopes.is_empty()
            || !self
                .class_member_names()
                .vif_typedef_leaves
                .contains(name.name.name.as_str())
        {
            return None;
        }
        self.class_scope_typedef_target(name)
    }

    /// The class a scope names and that class's typedef `name.name`, walking
    /// its bases. Not gated: `class_scope_vif_typedef` is the cheap entry.
    pub(super) fn class_scope_typedef_target(
        &self,
        name: &crate::ast::types::TypeName,
    ) -> Option<&DataType> {
        let leaf = name.name.name.as_str();
        if let Some(dt) = self.module.typedef_types.get(&name.qualified()) {
            return Some(dt);
        }
        let n = name.scopes.len();
        let link = &name.scopes.last()?.name.name;
        let class = (n >= 2)
            .then(|| format!("{}::{}", name.scopes[n - 2].name.name, link))
            .and_then(|q| self.resolve_class_scope_prefix(&q))
            .or_else(|| self.resolve_class_scope_prefix(link))
            .map(|(c, _)| c)?;
        let mut cur = Some(class);
        for _ in 0..64 {
            let c = cur?;
            let base = c.split('#').next().unwrap_or(&c);
            let cd = self.module.classes.get(base)?;
            let qualified = format!("{base}::{leaf}");
            if let Some(dt) = cd
                .typedef_targets
                .get(leaf)
                .or_else(|| cd.typedef_targets.get(&qualified))
                .or_else(|| self.module.typedef_types.get(&qualified))
            {
                return Some(dt);
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// `resolve_typedef_chain`, following a class-scoped virtual-interface
    /// typedef through the class its scope names first (see
    /// `class_scope_vif_typedef`): the qualified key alone missed it, and
    /// the bare leaf may be another scope's typedef.
    pub(super) fn typedef_chain_scoped<'a>(&'a self, dt: &'a DataType) -> &'a DataType {
        let mut cur = dt;
        for _ in 0..64 {
            let DataType::TypeReference { name, .. } = cur else {
                break;
            };
            let next = self
                .class_scope_vif_typedef(name)
                .or_else(|| super::elaborate::lookup_scoped_type(name, &self.module.typedef_types));
            match next {
                Some(n) if !std::ptr::eq(n, cur) => cur = n,
                _ => break,
            }
        }
        cur
    }

    /// `dt_is_virtual_iface`, also through a class scope.
    pub(super) fn decl_is_virtual_iface(&self, dt: &DataType) -> bool {
        match self.typedef_chain_scoped(dt) {
            DataType::Interface { .. } => true,
            DataType::TypeReference { name, .. } => {
                self.module.interfaces.contains(&name.name.name)
            }
            _ => false,
        }
    }

    pub(super) fn dt_is_virtual_iface(dt: &DataType, module: &ElaboratedModule) -> bool {
        match super::elaborate::resolve_typedef_chain(dt, &module.typedef_types) {
            DataType::Interface { .. } => true,
            DataType::TypeReference { name, .. } => module.interfaces.contains(&name.name.name),
            _ => false,
        }
    }

    /// Is `dt` a virtual-interface variable type — the `virtual <iface>`
    /// form (`DataType::Interface`) or a TypeReference naming a known
    /// interface definition? Mirrors the formal-arg check in
    /// `vif_formal_alias` (LRM §25.9).
    pub(super) fn is_virtual_iface_type(&self, dt: &crate::ast::types::DataType) -> bool {
        use crate::ast::types::DataType;
        // §6.18 / §25.9: package variables retain their declared typedef;
        // its resolved interface type carries the binding semantics too.
        // §8.23: so does a class-scoped one (`cfg_t::vif_t`).
        match self.typedef_chain_scoped(dt) {
            DataType::Interface { .. } => true,
            DataType::TypeReference { name, .. } => {
                let n = &name.name.name;
                if self.module.interfaces.contains(n) {
                    // Name collision resolution (§3.12): a plain (non-`virtual`)
                    // `TypeReference` whose NAME is BOTH an interface and a
                    // class (e.g. `interface shared;` + `class shared;`) is an
                    // ambiguous probe. SV resolves the procedural block-local
                    // declaration `shared h;` to the CLASS handle, NOT a
                    // virtual interface, so prefer the class when one exists.
                    // Only an explicit `virtual <iface>` (`DataType::Interface`
                    // above) unambiguously denotes a virtual interface.
                    if self.module.classes.contains_key(n)
                        || self.module.covergroups.contains_key(n)
                    {
                        return false;
                    }
                    return true;
                }
                // A TYPE-PARAM formal (`function void set(T value)` inside
                // `uvm_config_db#(virtual pipe_if)`) is a virtual-interface
                // type when the ACTIVE SPECIALIZATION binds it to one —
                // without this, the §25.9 formal alias never engaged and a
                // vif passed through config_db arrived as nothing
                // (issue #113: the driver's vif stayed null).
                if let Some(resolved) = self.resolve_type_param_binding(n) {
                    return self.bound_type_is_vif(&resolved);
                }
                false
            }
            _ => false,
        }
    }

    /// Resolve a `(handle, prop)` virtual-interface binding to its bound
    /// interface instance name, if any.
    #[allow(dead_code)]
    pub(super) fn virtual_iface_bound_name(&self, handle: usize, prop: &str) -> Option<String> {
        self.virtual_iface_bindings
            .get(&(handle, prop.to_string()))
            .map(|(n, _)| n.clone())
    }
}

impl Simulator {
    pub(super) fn vm_vif_read(
        &mut self,
        owner: usize,
        read: &super::bytecode::VifSignalRead,
    ) -> Option<Value> {
        use super::bytecode::{VifAccess, VifSource};
        let owned;
        if let VifAccess::CopyTo {
            receiver,
            property,
            modport,
        } = &read.access
        {
            let target = self.vm_regs[*receiver as usize].to_u64().unwrap_or(0) as usize;
            if owner == 0 && self.null_this_property_fault(owner, &read.property) {
                return Some(Value::zero(1));
            }
            note_store_write(name_key(property));
            let slot = (target, property.clone());
            match self.virtual_iface_binding_get(owner, &read.property) {
                Some((path, _)) => {
                    let binding = (path.clone(), modport.clone());
                    self.virtual_iface_bindings.insert(slot, binding);
                }
                None => {
                    self.virtual_iface_bindings.remove(&slot);
                }
            }
            return Some(Value::zero(1));
        }
        if matches!(read.access, VifAccess::Token) && matches!(read.source, VifSource::Instance) {
            let token = self
                .virtual_iface_binding_get(owner, &read.property)
                .map_or(0, |(path, _)| Self::iface_handle_token(path));
            return Some(Value::from_u64(token, 32));
        }
        let bound = match &read.source {
            VifSource::Register(reg) => {
                self.iface_by_token(self.vm_regs[*reg as usize].to_u64()?)?
            }
            VifSource::Instance => {
                let (path, port) = self.virtual_iface_binding_get(owner, &read.property)?;
                if port.is_some() && matches!(read.access, VifAccess::Store(..)) {
                    return None;
                }
                path.as_str()
            }
            VifSource::Static(class) => {
                owned = self.static_vif_binding_of_scope(class, &read.property, None)?;
                &owned
            }
            VifSource::Element(reg) => {
                let index = self.vm_regs[*reg as usize].to_index()?;
                let store = self.handle_collection_name(owner, &read.property)?;
                let token = self
                    .get_signal_value_by_name(&format!("{store}[{index}]"))?
                    .to_u64()?;
                self.iface_by_token(token)?
            }
        };
        match read.access {
            VifAccess::Token => return Some(Value::from_u64(Self::iface_handle_token(bound), 32)),
            VifAccess::Function => {
                let name = format!("{bound}.{}", read.leaf);
                return Some(self.call_scoped_subroutine(&name, &[]));
            }
            VifAccess::Memory(reg) => {
                let index = self.vm_regs[reg as usize].to_index()?;
                return self.lookup_signal_value(&format!("{bound}.{}[{index}]", read.leaf));
            }
            _ => {}
        }
        let id = if let Some((path, id)) = read.cached.get()
            && path == bound
        {
            *id
        } else {
            let id = match &read.access {
                VifAccess::Clocking(sig) => {
                    let cb = format!("{bound}.{}", read.leaf);
                    let mirror = Self::clocking_mirror_name(&self.module, &cb, sig);
                    *self.signal_name_to_id.get(mirror.as_str())?
                }
                _ => {
                    let name = format!("{bound}.{}", read.leaf);
                    *self.signal_name_to_id.get(name.as_str())?
                }
            };
            read.cached.get_or_init(|| (bound.to_string(), id));
            id
        };
        if let VifAccess::Store(src, part) = read.access {
            if self.forced_signals.contains_key(&id) {
                return None;
            }
            if part.is_some()
                && self
                    .module
                    .packed_full_dims
                    .get(self.id_to_name.get(id)?.as_ref())
                    .is_some_and(|dims| dims.len() != 1 || dims[0].1 != 0 || dims[0].0 < 0)
            {
                return None;
            }
            let src = &self.vm_regs[src as usize];
            let value = if let Some((hi, lo)) = part {
                let mut merged = self.signal_table[id].clone();
                let w = hi - lo + 1;
                merged.copy_bits_from(lo as usize, &src.resize_for_assign(w), 0, w as usize);
                merged
            } else {
                src.clone()
            };
            self.store_named_cell(id, value);
            return Some(Value::zero(1));
        }
        let value = &self.signal_table[id];
        Some(match read.access {
            VifAccess::Packed(off, w) => {
                value.range_select((off + w - 1) as usize, off as usize)
            }
            VifAccess::PackedElem(reg, ew, (left, right)) => {
                let Some(idx) = self.vm_regs[reg as usize].to_index() else {
                    return Some(Value::new(ew));
                };
                if idx < left.min(right) || idx > left.max(right) {
                    return Some(Value::new(ew));
                }
                let slot = if left >= right {
                    idx - right
                } else {
                    right - idx
                };
                let off = (slot as usize).checked_mul(ew as usize)?;
                if off + ew as usize > value.width as usize {
                    return Some(Value::new(ew));
                }
                value.range_select(off + ew as usize - 1, off)
            }
            _ => value.clone(),
        })
    }
}
