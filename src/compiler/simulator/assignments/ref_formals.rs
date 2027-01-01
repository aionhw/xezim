//! Redirection of `ref` formals to their actuals.

use super::*;

impl Simulator {
    // §13.5.2: the pinned element key has no dimensions of its own.
    // Apply a packed select using the formal's layout, then write through.
    fn ref_select_uses_frame(&self, name: &str, storage: &str) -> bool {
        Self::ref_frame_parts(storage).is_some()
            || (storage.ends_with(']')
                && self.module.packed_full_dims.contains_key(name)
                && self.local_stack.last().is_some_and(|f| f.contains_key(name)))
    }

    /// §13.5.2: an element, bit or part-select access on a `ref` formal
    /// (`a[i]`, `a[i][j]`, `a[7:0]`, `a[i].f`) goes THROUGH to the caller's
    /// actual — for a formal aliased to module-visible storage the storage
    /// name replaces the formal; for an aggregate bound by identity (no local
    /// copy exists) the actual's own hierarchical name is extended with the
    /// formal's selects. Whole-name reads and writes keep their existing
    /// routing (see `ref_alias_stack`); this covers the selected forms, which
    /// previously wrote a dead local copy while the matching read went to
    /// the storage — `a[1] = 9` inside the task read back x.
    pub(in crate::compiler::simulator) fn ref_formal_redirect_hier(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
        selected: bool,
    ) -> Option<crate::ast::expr::HierarchicalIdentifier> {
        if hier.root.is_some() || hier.path.is_empty() {
            return None;
        }
        // A bare name is redirected only underneath an `Index`/`RangeSelect`
        // wrapper (`selected`); the whole-name forms keep their own routing.
        if !selected && hier.path.len() == 1 && hier.path[0].selects.is_empty() {
            return None;
        }
        let name = hier.path[0].name.name.as_str();
        // §13.5.2: an UNPACKED-struct formal binds member-wise into the frame
        // (its `<formal>.` marker) and copies back on return, as the
        // MemberAccess arm of `ref_formal_redirect_inner` already honours.
        // Redirecting a member ELEMENT (`r.arr[i]`, `r.mm[i][j]`) to the
        // actual bypassed that copy, and the stale frame value then
        // clobbered the write at return. Only a member whose storage is
        // per-element leaves (no frame key of its own) is exempt; a member
        // that is one frame leaf keeps the redirect. Probed only for a name
        // that would redirect.
        let member_wise_struct = |sim: &Self| {
            if !sim.any_struct_formal_markers
                || hier.path.len() < 2
                || hier.path.iter().any(|s| !s.selects.is_empty())
            {
                return false;
            }
            let Some(frame) = sim.local_stack.last() else {
                return false;
            };
            let path = hier
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            frame.contains_key(format!("{}.", name).as_str()) && !frame.contains_key(path.as_str())
        };
        if let Some(storage) = self.ref_alias_stack.last().and_then(|m| m.get(name)) {
            // A formal bound to an actual of the SAME name (`run_checks(ref
            // u7_t [..] cnt)` called as `run_checks(cnt)`) rewrote the
            // identifier to itself, and the evaluator re-entered this
            // redirect on the rewritten node until the stack overflowed.
            // Plain resolution of the name already reaches that storage.
            if storage == name
                || self.ref_select_uses_frame(name, storage)
                || member_wise_struct(self)
                || (hier.path.len() >= 2 && self.ref_elem_handle_formal(name))
            {
                return None;
            }
            // A pinned property (`<pin>.<prop>`): the formal's selects go on
            // the property segment.
            if let Some(mut pinned) = Self::ref_pin_hier(storage, hier.span) {
                // A member of a packed struct formal is sliced out of the
                // property's value by the packed-leaf paths (see
                // `ref_alias_base_value`); the pin has no declared type to
                // resolve the member through.
                if hier.path.len() >= 2
                    && hier.path[0].selects.is_empty()
                    && self
                        .packed_leaf_of_hier(&format!("{}.{}", name, hier.path[1].name.name))
                        .is_some()
                {
                    return None;
                }
                let mut rest = hier.path.clone();
                let first = rest.remove(0);
                pinned.path[1].selects = first.selects;
                pinned.path.extend(rest);
                return Some(pinned);
            }
            let mut path = hier.path.clone();
            path[0].name.name = storage.clone();
            return Some(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path,
                span: hier.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            });
        }
        // Identity-bound aggregate: the formal has no storage of its own.
        // Formals the copy-in machineries own (scalars with a local slot, 1-D
        // arrays, associative arrays, queues — copied back on return) are not
        // listed: a direct write to the actual would be undone by the stale
        // copy-back.
        if !self
            .ref_identity_stack
            .last()
            .is_some_and(|v| v.iter().any(|n| n == name))
            || member_wise_struct(self)
        {
            return None;
        }
        let actual = self.ref_binding_stack.last().and_then(|m| m.get(name))?;
        let ExprKind::Ident(ah) = &actual.kind else {
            return None;
        };
        if ah.path.is_empty() {
            return None;
        }
        // A self-mapped binding (`a` -> `a`) would rewrite forever.
        if ah.path.len() == 1 && ah.path[0].selects.is_empty() && ah.path[0].name.name == name {
            return None;
        }
        let mut path = ah.path.clone();
        let mut rest = hier.path.clone();
        let first = rest.remove(0);
        path.last_mut().unwrap().selects.extend(first.selects);
        path.extend(rest);
        Some(crate::ast::expr::HierarchicalIdentifier {
            root: ah.root.clone(),
            module_scoped: ah.module_scoped,
            path,
            span: hier.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })
    }

    /// `ref_formal_redirect_hier` applied through `Index`/`RangeSelect`
    /// wrappers down to the root identifier of an lvalue or operand.
    pub(in crate::compiler::simulator) fn ref_formal_redirect_expr(
        &self,
        e: &Expression,
    ) -> Option<Expression> {
        if !self.ref_redirect_possible() {
            return None;
        }
        self.ref_formal_redirect_inner(e, false)
    }

    /// §13.5.2: a selected access (`v[i]`, `v[m:l]`, `v[i][j]`, `v.f`) whose
    /// root is a `ref` formal aliased to a caller's automatic frame slot
    /// (`__xz_ref_frame:...`). `ref_formal_redirect_hier` declines frame
    /// storage because the raw `__xz_ref_frame:` prefix is not a routable
    /// identifier, so callers sync the formal's frame copy with
    /// `ref_alias_read`/`ref_alias_write` instead.
    pub(in crate::compiler::simulator) fn ref_frame_selected_formal(
        &self,
        e: &Expression,
    ) -> Option<(String, String)> {
        if !self.ref_redirect_possible() {
            return None;
        }
        let mut selected = false;
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Index { expr, .. } => {
                    selected = true;
                    cur = expr;
                }
                ExprKind::RangeSelect(rs) => {
                    selected = true;
                    cur = &rs.expr;
                }
                ExprKind::MemberAccess(ma) => {
                    selected = true;
                    cur = &ma.expr;
                }
                ExprKind::Ident(h) => {
                    if h.root.is_some() || h.path.is_empty() {
                        return None;
                    }
                    if !selected && h.path.len() == 1 && h.path[0].selects.is_empty() {
                        return None;
                    }
                    let fname = h.path[0].name.name.as_str();
                    let storage = self.ref_alias_stack.last()?.get(fname)?;
                    if !self.ref_select_uses_frame(fname, storage) {
                        return None;
                    }
                    if !self
                        .local_stack
                        .last()
                        .is_some_and(|f| f.contains_key(fname))
                    {
                        return None;
                    }
                    return Some((fname.to_string(), storage.clone()));
                }
                _ => return None,
            }
        }
    }

    /// IEEE 1800-2023 §13.5.2: a `ref` formal names the actual's storage,
    /// so an event control on it (`@(posedge sig)`, `@(sig)`, `@(b[2])`)
    /// waits for a change of the ACTUAL. The formal itself is a frame value
    /// with no signal behind it: the wait resolved to nothing, fell through
    /// to the NBA-region fallback and resumed in the same time step. Each
    /// term naming a formal aliased to module-visible storage (or an
    /// identity-bound aggregate) is rewritten onto the actual. `None` when
    /// no term changes.
    pub(in crate::compiler::simulator) fn ref_event_control(
        &self,
        event: &EventControl,
    ) -> Option<EventControl> {
        let redirect = |e: &Expression| -> Option<Expression> {
            let mut inner = e;
            while let ExprKind::Paren(x) = &inner.kind {
                inner = x;
            }
            self.ref_formal_redirect_inner(inner, true)
        };
        match event {
            EventControl::HierIdentifier(e) => redirect(e).map(EventControl::HierIdentifier),
            EventControl::Identifier(id) => {
                let e = Expression::new(
                    ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                        root: None,
                        module_scoped: false,
                        path: vec![crate::ast::expr::HierPathSegment {
                            name: id.clone(),
                            selects: Vec::new(),
                            scoped: false,
                        }],
                        span: id.span,
                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                        bound: crate::ast::binding::Bound::UNSET,
                    })),
                    id.span,
                );
                redirect(&e).map(EventControl::HierIdentifier)
            }
            EventControl::EventExpr(terms) => {
                let mut out: Option<Vec<crate::ast::stmt::EventExpr>> = None;
                for (k, t) in terms.iter().enumerate() {
                    if let Some(ne) = redirect(&t.expr) {
                        let v = out.get_or_insert_with(|| terms.clone());
                        v[k].expr = ne;
                    }
                }
                out.map(EventControl::EventExpr)
            }
            EventControl::Star | EventControl::ParenStar => None,
        }
    }

    /// §13.5.2: the `ref` formal that `e` selects from (`v[3]`, `v[7:4]`,
    /// `v.f`), with its storage, when that is an automatic variable of the
    /// caller. No name reaches such a variable from here, so
    /// `ref_formal_redirect_hier` can't rewrite the select onto it: the
    /// select works on the frame copy.
    pub(in crate::compiler::simulator) fn ref_frame_select_target(
        &self,
        e: &Expression,
    ) -> Option<(String, String)> {
        let mut root = e;
        let mut selected = false;
        loop {
            root = match &root.kind {
                ExprKind::Index { expr, .. } => expr,
                ExprKind::RangeSelect(select) => &select.expr,
                ExprKind::MemberAccess(access) => &access.expr,
                ExprKind::Paren(inner) => {
                    root = inner;
                    continue;
                }
                _ => break,
            };
            selected = true;
        }
        let ExprKind::Ident(h) = &root.kind else {
            return None;
        };
        let seg = h.path.first()?;
        if h.root.is_some() || !(selected || h.path.len() > 1 || !seg.selects.is_empty()) {
            return None;
        }
        let (name, storage) = self
            .ref_alias_stack
            .last()?
            .get_key_value(seg.name.name.as_str())?;
        self.ref_select_uses_frame(name, storage).then_some(())?;
        Some((name.clone(), storage.clone()))
    }

    /// `assign_value` for a select of the `ref` formal `name` that
    /// `ref_frame_select_target` found: bring the frame copy up to date,
    /// write the select there, and store the result in the caller's variable.
    #[inline(never)]
    pub(in crate::compiler::simulator) fn assign_ref_frame_select(
        &mut self,
        name: &str,
        storage: &str,
        lhs: &Expression,
        val: &Value,
    ) -> bool {
        // An index that calls a function can write the caller's variable, so
        // evaluate the indices before taking the copy.
        let Some(lhs) = self.frozen_select_target(lhs) else {
            return false;
        };
        let lhs = &*lhs;
        self.ref_alias_refresh_slot(name);
        // Without its alias the formal is a plain local of the frame.
        let Some(depth) = self.ref_alias_stack.len().checked_sub(1) else {
            return false;
        };
        self.ref_alias_stack[depth].remove(name);
        let changed = if val.has_xz() {
            self.assign_value_xz(lhs, val)
        } else {
            self.assign_value_inner(lhs, val)
        };
        if let Some(v) = self.local_stack.last().and_then(|f| f.get(name)).cloned() {
            self.ref_alias_write(storage, &v);
        }
        self.ref_alias_stack[depth].insert(name.to_string(), storage.to_string());
        if changed && !self.condition_waiters.is_empty() {
            self.check_condition_waiters_for_write(lhs);
        }
        changed
    }

    /// Cheap reject for the hot paths: only a call with an aliased or an
    /// identity-bound `ref` formal can redirect anything.
    #[inline(always)]
    pub(in crate::compiler::simulator) fn ref_redirect_possible(&self) -> bool {
        self.ref_redirect_hot
    }

    pub(in crate::compiler::simulator) fn refresh_ref_redirect_hot(&mut self) {
        self.ref_redirect_hot = self.ref_alias_stack.last().is_some_and(|m| !m.is_empty())
            || self
                .ref_identity_stack
                .last()
                .is_some_and(|v| !v.is_empty());
    }

    pub(in crate::compiler::simulator) fn ref_formal_redirect_inner(
        &self,
        e: &Expression,
        selected: bool,
    ) -> Option<Expression> {
        match &e.kind {
            ExprKind::Ident(h) => self
                .ref_formal_redirect_hier(h, selected)
                .map(|nh| Expression::new(ExprKind::Ident(Box::new(nh)), e.span)),
            ExprKind::Index { expr, index } => {
                self.ref_formal_redirect_inner(expr, true).map(|ne| {
                    Expression::new(
                        ExprKind::Index {
                            expr: Box::new(ne),
                            index: index.clone(),
                        },
                        e.span,
                    )
                })
            }
            ExprKind::RangeSelect(bx_range_select) => { let (expr, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right); self.ref_formal_redirect_inner(expr, true).map(|ne| {
                Expression::new(
                    ExprKind::RangeSelect(Box::new(RangeSelectData {
                        expr: Box::new(ne),
                        kind: kind.clone(),
                        left: left.clone(),
                        right: right.clone(),
                    })),
                    e.span,
                )
            }) },
            // §13.5.2: `r.f = v` on a `ref` formal — the MemberAccess shape
            // (how a member write parses inside a subroutine body) missed
            // the redirect, so the write fell to the member-write
            // fall-throughs, which read the formal's integral value back as
            // a heap handle (id-collision-in-heap) or vanished on a phantom
            // name. Redirect the RECEIVER to the caller's actual and rebuild
            // the access. An UNPACKED-struct formal is exempt: it binds
            // member-wise (frame keys `<formal>.<member>`) and the return
            // copy-back delivers the frame copy to the caller's actual —
            // redirecting here would bypass that copy and let the stale
            // call-time value clobber the write at return.
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                if let ExprKind::Ident(rh) = &expr.kind {
                    if rh.path.len() == 1 && rh.path[0].selects.is_empty() {
                        let key = format!("{}.{}", rh.path[0].name.name, member.name);
                        // A member with per-element (or nested) leaves has
                        // no key of its own; the formal's `<formal>.` marker
                        // still says it is bound member-wise.
                        if self.local_stack.last().is_some_and(|f| {
                            f.contains_key(&key)
                                || (self.any_struct_formal_markers
                                    && f.contains_key(
                                        format!("{}.", rh.path[0].name.name).as_str(),
                                    ))
                        }) {
                            return None;
                        }
                    }
                }
                // A handle formal aliased to an element is read from its
                // refreshed frame slot (see `ref_elem_handle_formal`).
                if Self::expr_root_first_seg(expr).is_some_and(|r| self.ref_elem_handle_formal(r)) {
                    return None;
                }
                self.ref_formal_redirect_inner(expr, true).map(|ne| {
                    Expression::new(
                        ExprKind::MemberAccess(Box::new(MemberAccessData {
                            expr: Box::new(ne),
                            member: member.clone(),
                            scoped: false,
                        })),
                        e.span,
                    )
                })
            }
            _ => None,
        }
    }
}
