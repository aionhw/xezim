//! Simulator class members.

use super::*;

impl Simulator {
    /// §8.4, §7.4.5: select the storage for a multidimensional array of
    /// either an object or a module. A bare leaf produced by hierarchical
    /// name lookup is only a fallback for an explicit receiver.
    pub(super) fn multidim_array_store<'h>(
        &mut self,
        hier: &'h HierarchicalIdentifier,
        base: &Expression,
        has_shape: impl Fn(&Self, &str) -> bool,
    ) -> std::borrow::Cow<'h, str> {
        // §8.9, §7.4.5: `Cls::m[i][j]` names the declaring class's shared
        // store of a multi-dimensional static array (`Base::m` when `m` is
        // inherited), whatever the spelling resolves to.
        if (hier.path.len() == 2 || hier.path[0].name.name.contains("::"))
            && let Some(key) = self.static_fixed_key_from_hier(hier)
            && has_shape(self, &key)
        {
            return key.into();
        }
        let name = self.resolve_hier_name(hier);
        let bare_leaf = hier.path.last().is_some_and(|seg| {
            seg.selects.is_empty() && seg.name.name == name.as_ref()
        });
        if hier.path.len() >= 2 {
            if !has_shape(self, &name) || (bare_leaf && !self.no_class_objects()) {
                let scoped = self.expr_assoc_name(base);
                if let Some(key) = scoped.as_ref().filter(|key| has_shape(self, key)) {
                    return key.clone().into();
                }
                // §23.6: a task's procedural name resolution can stop at
                // the bare leaf because an unpacked array root has no signal
                // cell. Look up the complete hierarchy in the array shapes.
                if hier.path.iter().all(|seg| seg.selects.is_empty()) {
                    let raw = hier.path.iter()
                        .map(|seg| seg.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    let root = self.module.name.as_str();
                    let absolute = raw.strip_prefix(root).and_then(|s| s.strip_prefix('.'));
                    if let Some(key) = absolute.filter(|key| has_shape(self, key)) {
                        return key.to_owned().into();
                    }
                    if has_shape(self, &raw) {
                        return raw.into();
                    }
                }
                if let Some(key) = scoped {
                    return key.into();
                }
            }
        } else if (bare_leaf || !has_shape(self, &name))
            && let Some(scoped) = self.instance_assoc_member(&name)
        {
            return scoped.into();
        }
        name
    }

    /// The declared store for the root of a multidimensional select chain.
    /// Member access can name class storage (§8.4) or a design instance (§23.6).
    pub(super) fn multidim_root_store<'a>(
        &mut self,
        base: &'a Expression,
        has_shape: impl Fn(&Self, &str) -> bool,
    ) -> Option<std::borrow::Cow<'a, str>> {
        match &base.kind {
            ExprKind::Ident(hier) => {
                if hier.path.iter().any(|seg| !seg.selects.is_empty()) {
                    // §7.2, §7.4.2, §23.6: fold segment selects into segment
                    // names so `resolve_hier_name` cannot drop `[k]` and alias
                    // `aa[5].mm` onto a template/bare `aa.mm` or `mm` shape.
                    let mut folded = (**hier).clone();
                    for seg in &mut folded.path {
                        for sel in std::mem::take(&mut seg.selects) {
                            let i = self.eval_scalar_self(&sel)?;
                            seg.name.name = format!("{}[{}]", seg.name.name, i);
                        }
                    }
                    folded.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    folded.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let name = self.multidim_array_store(&folded, base, &has_shape);
                    if !name.contains('[') {
                        return None;
                    }
                    return has_shape(self, &name).then(|| name.into_owned().into());
                }
                Some(self.multidim_array_store(hier, base, has_shape))
            }
            ExprKind::MemberAccess(ma) => {
                if !self.no_class_objects()
                    && self.coll_member_possible(&ma.member.name)
                    && let Some(name) = self.expr_assoc_name(base).filter(|n| has_shape(self, n))
                {
                    return Some(name.into());
                }
                // §7.4.2 (§8.23 instance arrays, §23.6 generate blocks): a
                // dotted select chain is built with the index expressions kept
                // on each segment's `.selects` so the `unselected` check below
                // can tell a receiver's element (`aa[5].mm`, `q[0].m`) from a
                // module-level array of the same name.
                let ident = Self::member_chain_as_hier_ident(base)?;
                let ExprKind::Ident(hier) = &ident.kind else {
                    return None;
                };
                let name = self.multidim_array_store(hier, base, &has_shape);
                // §7.4.2: a receiver's element (`aa[k].m`, `q[0].m`) has its
                // own store. The path without its selects names another array,
                // such as a module's own `m`.
                let selects: usize = hier.path.iter().map(|seg| seg.selects.len()).sum();
                let unselected = name.matches('[').count() < selects && {
                    let path = hier.path.iter().map(|seg| seg.name.name.as_str());
                    let path = path.collect::<Vec<_>>().join(".");
                    path == *name
                        || path.strip_suffix(&*name).is_some_and(|s| s.ends_with('.'))
                        || name.strip_suffix(&path).is_some_and(|s| s.ends_with('.'))
                };
                (!unselected && has_shape(self, &name)).then(|| name.into_owned().into())
            }
            _ => None,
        }
    }

    /// §8.9, §7.4.5: the shared store key of a multi-dimensional static
    /// class array named by `h` (`S` in a method of its class, `Cls::S`).
    pub(super) fn static_nd_store_key(&self, h: &HierarchicalIdentifier) -> Option<String> {
        let key = self.static_fixed_key_from_hier(h).or_else(|| {
            (h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty())
                .then(|| self.instance_assoc_member(&h.path[0].name.name))
                .flatten()
        })?;
        (key.contains("::") && self.has_array_2d_or_nd(&key)).then_some(key)
    }

    /// §8.9: the shared store key of a static class array of any number of
    /// dimensions named by `h` (`S` in a method of its class, `Cls::S`).
    pub(super) fn static_array_store_key(&self, h: &HierarchicalIdentifier) -> Option<String> {
        if self.module.classes.is_empty() {
            return None;
        }
        let key = self.static_fixed_key_from_hier(h).or_else(|| {
            (h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty())
                .then(|| self.instance_assoc_member(&h.path[0].name.name))
                .flatten()
        })?;
        (key.contains("::")
            && (self.module.arrays.contains_key(&key)
                || self.module.arrays_2d.contains_key(&key)
                || self.module.arrays_nd.contains_key(&key)))
        .then_some(key)
    }

    /// §8.23, §8.25: a select chain on, or a whole operand of, a
    /// multi-dimensional static array named through a specialization
    /// (`p#(3)::SQ[2][1]`, `$size(p#(3)::SQ)`). Each specialization has
    /// its own store, keyed like the one its static methods use. Returns
    /// that specialization and the chain spelled `p::SQ[..]`, its selects
    /// already evaluated in the caller's scope, to be resolved with the
    /// specialization active. A typedef of a specialization (`typedef p#(3)
    /// p3_t;`, `p3_t::SQ`) or of a class names it too (§6.18), a
    /// one-dimensional array included: that chain comes back spelled
    /// `p#(3)::SQ[..]` or `c::SQ[..]`, with no specialization to activate.
    /// None for any other shape.
    pub(super) fn spec_static_nd_chain(
        &mut self,
        e: &Expression,
    ) -> Option<(Option<(String, String)>, Expression)> {
        let mut root = e;
        loop {
            match &root.kind {
                ExprKind::Index { expr, .. } => { root = expr },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; root = expr },
                // A member of a selected element (`p#(3)::SP[1][0].b`).
                ExprKind::MemberAccess(bx_member_access)
                    if matches!(
                        bx_member_access.expr.kind,
                        ExprKind::Index { .. } | ExprKind::RangeSelect(_)
                    ) =>
                {let expr = &bx_member_access.expr;
                    root = expr
                }
                _ => break,
            }
        }
        let (spec, member, via_typedef) = match &root.kind {
            ExprKind::MemberAccess(bx_member_access1) if matches!(bx_member_access1.expr.kind, ExprKind::Specialization(_)) => {let (scope, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                let lexical = self.lexical_spec();
                let spec =
                    self.resolve_call_spec_params(Self::extract_call_spec(scope), &lexical)?;
                (spec, member.name.as_str(), false)
            }
            // §8.25.1: the bare package-qualified spelling
            // (`p::lib::grid[i][j]`, or its canonical MemberAccess form)
            // names the same store: the specialization active for the
            // reference, else the default. Without this the bare form
            // read and wrote a different (empty) store than
            // `p::lib#(8)::grid[i][j]`.
            ExprKind::MemberAccess(access) if matches!(
                &access.expr.kind,
                ExprKind::MemberAccess(link) if matches!(&link.expr.kind, ExprKind::Ident(h)
                        if h.path.len() == 1 && h.path[0].selects.is_empty())
            ) => {
                let (scope, member) = (&access.expr, &access.member);
                let ExprKind::MemberAccess(link) = &scope.kind
                else {
                    unreachable!()
                };
                let (inner, cls_id) = (&link.expr, &link.member);
                let ExprKind::Ident(h) = &inner.kind else {
                    unreachable!()
                };
                let owner = self.pkg_class_static_owner(
                    &h.path[0].name.name,
                    &cls_id.name,
                    &member.name,
                )?;
                let sig = match &self.current_spec {
                    Some((base, sig)) if base == &owner => sig.clone(),
                    _ => self.canonicalize_spec_sig(&owner, ""),
                };
                ((owner, sig), member.name.as_str(), false)
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 3
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && self.pkg_class_static_member(
                        &h.path[0].name.name,
                        &h.path[1].name.name,
                        &h.path[2].name.name,
                    ) =>
            {
                let cls = h.path[1].name.name.clone();
                let owner = self.pkg_class_static_owner(
                    &h.path[0].name.name,
                    &cls,
                    &h.path[2].name.name,
                )?;
                let sig = match &self.current_spec {
                    Some((base, sig)) if base == &owner => sig.clone(),
                    _ => self.canonicalize_spec_sig(&owner, ""),
                };
                ((owner, sig), h.path[2].name.name.as_str(), false)
            }
            // The same reference when `pkg_scope` renamed a colliding
            // package class: `p1::lib::grid[i][j]` arrives already
            // flattened to the 2-segment `Ident(["p1::lib", "grid"])`
            // (or its MemberAccess form), naming the default
            // specialization outside the class (§8.25.1), the current
            // one inside it.
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && self.is_mangled_pkg_class(&h.path[0].name.name)
                    // The respelled chain keeps this shape; with the
                    // specialization active it resolves generically.
                    && self
                        .current_spec
                        .as_ref()
                        .is_none_or(|(base, _)| base != &h.path[0].name.name) =>
            {
                let owner = h.path[0].name.name.clone();
                let sig = self.canonicalize_spec_sig(&owner, "");
                ((owner, sig), h.path[1].name.name.as_str(), false)
            }
            ExprKind::MemberAccess(access) if matches!(
                &access.expr.kind,
                    ExprKind::Ident(h)
                        if h.path.len() == 1
                            && h.path[0].selects.is_empty()
                            && self.is_mangled_pkg_class(&h.path[0].name.name)
                            && self
                                .current_spec
                                .as_ref()
                                .is_none_or(|(base, _)| base != &h.path[0].name.name)
                ) => {
                let (scope, member) = (&access.expr, &access.member);
                let ExprKind::Ident(h) = &scope.kind else {
                    unreachable!()
                };
                let owner = h.path[0].name.name.clone();
                let sig = self.canonicalize_spec_sig(&owner, "");
                ((owner, sig), member.name.as_str(), false)
            }
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 2
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && self
                        .class_member_names()
                        .static_or_param
                        .contains(&h.path[1].name.name)
                    && !self.module.classes.contains_key(&h.path[0].name.name)
                    && !self.module.packages.contains(&h.path[0].name.name) =>
            {
                let (alias, member) = (&h.path[0].name.name, &h.path[1].name.name);
                let spec = match self.resolve_typedef_spec(alias) {
                    Some(spec) => spec,
                    None => match self.class_alias_spec(alias)? {
                        (_, Some(spec)) => spec,
                        (class, None) => {
                            self.static_fixed_key_in(&class, member)?;
                            let mut path = h.clone();
                            path.path[0].name.name = class;
                            path.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                            path.cached_resolved_name = crate::ast::cache::NameCache::new();
                            path.bound = crate::ast::binding::Bound::UNSET;
                            let named = Expression::new(ExprKind::Ident(path), root.span);
                            return Some((None, self.respell_spec_chain(e, root, named, false)));
                        }
                    },
                };
                (spec, member.as_str(), true)
            }
            _ => return None,
        };
        if !self.module.classes.contains_key(&spec.0) {
            return None;
        }
        self.ensure_spec_statics(&spec.0, &spec.1);
        let key = self.static_fixed_key_in_spec(&spec.0, member, Some(&spec))?;
        if !self.module.arrays_2d.contains_key(&key)
            && !self.module.arrays_nd.contains_key(&key)
            && !(via_typedef && self.module.arrays.contains_key(&key))
        {
            return None;
        }
        if via_typedef {
            let class_ref = Expression::new(
                ExprKind::Ident(Box::new(HierarchicalIdentifier {
                    root: None,
                    module_scoped: false,
                    path: vec![HierPathSegment {
                        name: crate::ast::Identifier {
                            name: spec.0.clone(),
                            span: root.span,
                        },
                        selects: Vec::new(),
                        scoped: false,
                    }],
                    span: root.span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                })),
                root.span,
            );
            let spec_root = Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(Expression::new(
                        ExprKind::Specialization(Box::new(SpecializationData {
                            base: Box::new(class_ref),
                            type_args_text: spec.1.clone(),
                        })),
                        root.span,
                    )),
                    member: crate::ast::Identifier {
                        name: member.to_string(),
                        span: root.span,
                    },
                    scoped: false,
                })),
                root.span,
            );
            return Some((None, self.respell_spec_chain(e, root, spec_root, false)));
        }
        let seg = |name: &str| HierPathSegment {
            name: crate::ast::Identifier {
                name: name.to_string(),
                span: root.span,
            },
            selects: Vec::new(),
            scoped: false,
        };
        let flat_root = Expression::new(
            ExprKind::Ident(Box::new(HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![seg(&spec.0), seg(member)],
                span: root.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            root.span,
        );
        Some((
            Some(spec),
            self.respell_spec_chain(e, root, flat_root, true),
        ))
    }

    /// `e` with its root `root` replaced by `new_root` and, with `capture`,
    /// every select replaced by the literal of its value (see
    /// `spec_static_nd_chain`).
    fn respell_spec_chain(
        &mut self,
        e: &Expression,
        root: &Expression,
        new_root: Expression,
        capture: bool,
    ) -> Expression {
        if std::ptr::eq(e, root) {
            return new_root;
        }
        let kind = match &e.kind {
            ExprKind::Index { expr, index } => {
                let base = self.respell_spec_chain(expr, root, new_root, capture);
                let index = if capture {
                    self.capture_index_literal(index, expr)
                } else {
                    (**index).clone()
                };
                ExprKind::Index {
                    expr: Box::new(base),
                    index: Box::new(index),
                }
            }
            ExprKind::RangeSelect(bx_range_select1) => {let (expr, kind, left, right) = (&bx_range_select1.expr, &bx_range_select1.kind, &bx_range_select1.left, &bx_range_select1.right);
                let base = self.respell_spec_chain(expr, root, new_root, capture);
                let (left, right) = if capture {
                    (
                        self.capture_index_literal(left, expr),
                        self.capture_index_literal(right, expr),
                    )
                } else {
                    ((**left).clone(), (**right).clone())
                };
                ExprKind::RangeSelect(Box::new(RangeSelectData {
                    expr: Box::new(base),
                    kind: kind.clone(),
                    left: Box::new(left),
                    right: Box::new(right),
                }))
            }
            ExprKind::MemberAccess(bx_member_access2) => { let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member); ExprKind::MemberAccess(Box::new(MemberAccessData {
                scoped: bx_member_access2.scoped,
                expr: Box::new(self.respell_spec_chain(expr, root, new_root, capture)),
                member: member.clone(),
            })) },
            _ => return new_root,
        };
        Expression::new(kind, e.span)
    }

    fn static_proxy_store(&mut self, key: &str, val: &Value, notify: bool) {
        let proxy = format!("{}{}", STATIC_PROXY_PREFIX, key);
        if let Some(&id) = self.signal_name_to_id.get(proxy.as_str()) {
            let w = self.signal_widths[id];
            let nv = if val.is_real
                || val.width == w
                || self.signal_is_string.get(id).copied().unwrap_or(false)
            {
                val.clone()
            } else {
                val.resize(w)
            };
            if self.signal_table[id] != nv {
                write_sig!(self, id, nv);
            }
            if notify {
                self.mark_dirty_id(id);
                self.note_edge_write(id);
                self.table_modified = true;
            }
        }
    }

    /// Sync a static property's proxy signal during startup / lazy init without
    /// firing change notifications.
    pub(super) fn sync_static_proxy_init(&mut self, key: &str, val: &Value) {
        self.static_proxy_store(key, val, false);
    }

    /// Propagate a runtime write of static property `key` to its proxy signal.
    pub(super) fn notify_static_proxy_write(&mut self, key: &str, val: &Value) {
        self.static_proxy_store(key, val, true);
    }

    pub(super) fn class_static_set(&mut self, start_class: &str, prop: &str, val: Value) -> bool {
        // A bare-scope write (`db::cnt = v`) binds the default
        // specialization, like the read (see `bind_bare_scope_spec`).
        let saved = self.bind_bare_scope_spec(start_class);
        let done = self.class_static_set_inner(start_class, prop, val);
        self.restore_bare_scope_spec(saved);
        done
    }

    pub(super) fn remember_static_sample(&mut self, key: &str) {
        if (self.proc_sampled || !self.sva_sites.is_empty())
            && !self.sva_static_before.contains_key(key)
            && let Some(old) = self.class_statics.get(key)
        {
            self.sva_static_before.insert(key.to_owned(), old.clone());
        }
    }

    fn class_static_set_inner(&mut self, start_class: &str, prop: &str, val: Value) -> bool {
        if let Some(key) = self.static_prop_key(start_class, prop) {
            if !self.class_statics.contains_key(&key) {
                let _ = self.class_static_get(start_class, prop);
            }
            let val = self.fit_static_cell(&key, prop, val);
            self.remember_static_sample(&key);
            let prev = self.class_statics.insert(key.clone(), val.clone());
            if prev.as_ref() != Some(&val) {
                self.notify_static_proxy_write(&key, &val);
            }
            true
        } else {
            false
        }
    }

    /// If `name` is a bare identifier naming an associative-array property
    /// of the current class context (and `this` is a live handle), return
    /// the instance-scoped storage name `<handle>#<name>`.
    /// §7.4.2: the flat storage name of an N-D fixed-array CLASS-property
    /// element — `obj.m[i][j]` → `<handle>#m[i][j]`, any depth, `this`/bare
    /// receivers included. Every per-element cell exists (construction seeds
    /// the whole shape), but no read or write path resolved the chain: the
    /// property fell through to a packed bit-select of its unused scalar cell,
    /// so `[0][0]` read a stray bit and everything else read x — while the 1-D
    /// `obj.m[i]` beside it worked (`expr_assoc_name` covers 1-D).
    pub(super) fn class_nd_elem_name(
        &mut self,
        base: &Expression,
        outer_index: &Expression,
    ) -> Option<String> {
        if self.no_class_objects() {
            return None;
        }
        // Collect the index expressions without evaluating them. This probe
        // runs for every indexed read/write while class objects exist, and
        // must not consume a selector's side effects before establishing
        // that the receiver really owns an N-D fixed-array property (§7.4.2).
        let mut idxs: Vec<&Expression> = vec![outer_index];
        let mut cur = base;
        while let ExprKind::Index { expr: b, index } = &cur.kind {
            idxs.push(index);
            cur = b;
        }
        // §8.14: the declaration a hidden member's reference sees.
        let seen = self.shadowed_rewrite(cur);
        let cur = seen.as_ref().unwrap_or(cur);
        // The receiver: `obj.m` / `this.m` (MemberAccess or 2-seg Ident), or a
        // bare `m` inside a method.
        let (handle, member) = match &cur.kind {
            ExprKind::MemberAccess(bx_member_access3) => {let (recv, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                let h = match &recv.kind {
                    ExprKind::This => self.this_stack.last().copied().flatten()?,
                    _ => self.eval_expr(recv).to_u64().map(|h| h as usize)?,
                };
                (h, member.name.clone())
            }
            // Elaboration flattens a member chain to a MULTI-SEGMENT Ident
            // (`o.sub.g` arrives as one 3-segment path, not nested
            // MemberAccess), so a receiver behind more than one handle hop
            // fell to the `_` arm below and every chained element access
            // read x / wrote nowhere. Walk the middle segments through heap
            // properties; for two segments the loop is empty and this is the
            // old arm exactly.
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                // 3+ segments: gate on the leaf naming SOME class's collection
                // member before any handle evaluation — this arm sits in the
                // hot indexed-read path, and an ungated chain attempt on every
                // hierarchical `top.dut.arr[i]` eval cost +0.4% instructions
                // on an axi4 UVM run.
                if h.path.len() > 2
                    && !self
                        .chained_coll_members()
                        .contains(h.path.last()?.name.name.as_str())
                {
                    return None;
                }
                let obj = &h.path[0].name.name;
                let mut hh = if obj == "this" || obj == "super" {
                    self.this_stack.last().copied().flatten()?
                } else {
                    self.eval_ident_handle(obj)?
                };
                for seg in &h.path[1..h.path.len() - 1] {
                    if hh == 0 {
                        return None;
                    }
                    let inst = self.heap.get(hh).and_then(|o| o.as_ref())?;
                    hh = inst
                        .read_prop(&seg.name.name)
                        .and_then(|v| v.to_u64())? as usize;
                }
                (hh, h.path.last()?.name.name.clone())
            }
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let hh = self.this_stack.last().copied().flatten()?;
                (hh, h.path[0].name.name.clone())
            }
            _ => return None,
        };
        if handle == 0 {
            return None;
        }
        let cn = self
            .heap
            .get(handle)
            .and_then(|x| x.as_ref())
            .map(|i| i.class_name.to_string())?;
        let mut cur_cn = Some(cn);
        let mut found = false;
        while let Some(c) = cur_cn {
            let cd = self.module.classes.get(&c)?;
            if let Some((shape, _)) = cd.array_nd_properties.get(&member) {
                if shape.len() != idxs.len() {
                    return None;
                }
                found = true;
                break;
            }
            if Self::class_declares_member(cd, &member) {
                return None;
            }
            cur_cn = cd.extends.clone();
        }
        if !found {
            return None;
        }
        let mut name = format!("{}#{}", handle, member);
        for index in idxs.iter().rev() {
            // §7.4.6: reject unknown bits and unrepresentable labels.
            let i = self.eval_expr(index).to_index()?;
            name.push_str(&format!("[{}]", i));
        }
        Some(name)
    }

    /// §8.9: the store key of a fixed-size STATIC array member reachable
    /// from `class_name`'s inheritance chain — `{DeclaringClass}::{member}`,
    /// nearest declarer first (a subclass redeclaring the name hides the
    /// base's copy; an inherited-only member resolves to the base's key, so
    /// every subclass shares the ONE store §8.9 prescribes).
    pub(super) fn static_fixed_key_in(&self, class_name: &str, member: &str) -> Option<String> {
        self.static_fixed_key_in_spec(class_name, member, None)
    }

    /// §8.13, §8.25: the specialization of the parameterized class
    /// `declaring` that class `class_name` inherits from; `None` when
    /// `class_name` is parameterized, so its own specialization decides.
    pub(super) fn extended_spec(&self, class_name: &str, declaring: &str) -> Option<(String, String)> {
        // The nearest parameterized ancestor binds the ones above it.
        let (base, sig) = self.inherited_param_spec(class_name)?;
        let sig = self.ancestor_spec(&base, &sig, declaring)?;
        Some((declaring.to_string(), sig))
    }

    /// §8.9, §8.13: the specialization that class `class_name`, not
    /// parameterized itself, extends, when it brings in statics to set up
    /// before they are used: collections, fixed arrays, and those whose
    /// initializer calls a function or constructs an object.
    pub(super) fn inherited_setup_spec(&self, class_name: &str) -> Option<(String, String)> {
        let mut cur = self.get_class_def(class_name)?.extends.as_deref();
        for _ in 0..64 {
            let cd = self.get_class_def(cur?)?;
            let set_up = !cd.static_fixed_arrays.is_empty()
                || !cd.static_collections.is_empty()
                || cd.property_inits.iter().any(|(prop, init)| {
                    cd.static_properties.contains(prop)
                        && (Self::expr_contains_call(init) || Self::static_new_args(init).is_some())
                });
            if set_up && self.class_is_parameterized(&cd.name) {
                return self.inherited_param_spec(class_name);
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §8.9, §8.13, §8.25: the store key of the static `member` that class
    /// `class_name`, not parameterized itself, inherits from the one
    /// specialization of `declaring` it extends, whatever runs now.
    fn inherited_static_key(
        &self,
        class_name: &str,
        declaring: &str,
        member: &str,
    ) -> Option<String> {
        let resolve = || {
            let spec = self.extended_spec(class_name, declaring)?;
            self.static_prop_key_spec(declaring, member, Some(&spec))
        };
        // §23.9: the key then also names the module instance that runs.
        if self.any_multi_modclass() {
            return resolve();
        }
        {
            let mut memo = self.inherited_static_keys.borrow_mut();
            if memo.0 != self.type_tables_gen {
                *memo = (self.type_tables_gen, HashMap::default());
            }
            if let Some(key) = memo.1.get(class_name).and_then(|m| m.get(member)) {
                return key.clone();
            }
        }
        let key = resolve();
        self.inherited_static_keys
            .borrow_mut()
            .1
            .entry(class_name.to_string())
            .or_default()
            .insert(member.to_string(), key.clone());
        key
    }

    pub(super) fn static_fixed_key_in_spec(
        &self,
        class_name: &str,
        member: &str,
        spec: Option<&(String, String)>,
    ) -> Option<String> {
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            if cd.static_fixed_arrays.iter().any(|(n, ..)| n == member) {
                if self.class_is_parameterized(cn) {
                    if spec.is_none()
                        && cn != class_name
                        && let Some(key) = self.inherited_static_key(class_name, cn, member)
                    {
                        return Some(key);
                    }
                    return self.static_prop_key_spec(cn, member, spec);
                }
                return Some(format!("{}::{}", cn, member));
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §8.9, §8.25.1: the store key of the static array `member` named through
    /// a typedef of the specialization `spec` (`alias_t::s`).
    fn typedef_static_fixed_key(&mut self, spec: (String, String), member: &str) -> Option<String> {
        let key = self.static_fixed_key_in_spec(&spec.0, member, Some(&spec))?;
        self.ensure_spec_statics(&spec.0, &spec.1);
        Some(key)
    }

    /// `typedef_static_fixed_key` for a typedef that gives no parameters (see
    /// `class_alias_spec`).
    fn class_alias_static_key(&mut self, alias: &str, member: &str) -> Option<String> {
        if !self.has_static_class_arrays {
            return None;
        }
        match self.class_alias_spec(alias)? {
            (_, Some(spec)) => self.typedef_static_fixed_key(spec, member),
            (class, None) => self.static_fixed_key_in(&class, member),
        }
    }

    /// §6.18, §8.25: the class `alias` names when it is a typedef that gives
    /// no parameters: a plain class, or the default specialization of a
    /// parameterized one (`typedef P #() PD;`), which comes with it.
    fn class_alias_spec(&self, alias: &str) -> Option<(String, Option<(String, String)>)> {
        let class = self.resolve_simple_typedef_class(alias)?;
        if !self.class_is_parameterized(&class) {
            return Some((class, None));
        }
        let sig = self.spec_sig_for_args(&class, None)?;
        Some((class.clone(), Some((class, sig))))
    }

    /// §8.25: the specialization of the parameterized class `class` that the
    /// class of `inst` is or extends.
    pub(super) fn hidden_base_spec(
        &self,
        inst: &super::class_state::ClassInstance,
        class: &str,
    ) -> Option<(String, String)> {
        if !self.class_is_parameterized(class) {
            return None;
        }
        match inst.spec() {
            Some((base, sig)) => Some((class.to_string(), self.ancestor_spec(base, sig, class)?)),
            None => self.extended_spec(&inst.class_name, class),
        }
    }

    /// §8.9, §8.14: the store of the static collection `member` of `class`, a
    /// base of the class of `inst`, in the specialization that class extends
    /// (`class d extends b #(12)`, §8.25).
    fn hidden_static_store(
        &self,
        inst: &super::class_state::ClassInstance,
        class: &str,
        member: &str,
    ) -> Option<String> {
        let extended = self.hidden_base_spec(inst, class);
        let spec = extended.as_ref().or(inst.spec());
        if self.collection_is_static_in(class, member) {
            Some(self.spec_static_coll_key_in_class_with(member, class, spec))
        } else {
            self.static_fixed_key_in_spec(class, member, spec)
        }
    }

    /// §8.9, §8.15: the store key of the static array `super.member` names in
    /// a method running for object `handle`: the declaration the base class of
    /// the method's class sees, which that class may hide with its own.
    fn super_static_fixed_key(&self, handle: usize, member: &str) -> Option<String> {
        let inst = self.heap.get(handle)?.as_ref()?;
        let lexical = self.class_context_stack.last()?.as_deref()?;
        if !self.class_is_a(&inst.class_name, lexical) {
            return None;
        }
        let mut cur = self.module.classes.get(lexical)?.extends.as_deref();
        for _ in 0..64 {
            let cn = cur?;
            let cd = self.module.classes.get(cn)?;
            if cd.static_fixed_arrays.iter().any(|(n, ..)| n == member) {
                let extended = match inst.spec() {
                    None if self.class_is_parameterized(cn) => {
                        self.extended_spec(&inst.class_name, cn)
                    }
                    _ => None,
                };
                return self.static_fixed_key_in_spec(
                    cn,
                    member,
                    extended.as_ref().or(inst.spec()),
                );
            }
            // §8.14: a nearer property of the name hides the static array.
            if cd.properties.contains_key(member) {
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §8.9: a source-spelled `Cls::member` (or the flattened `Cls.member`
    /// an inlined path can produce) naming a fixed-size static array,
    /// resolved through Cls's chain to the DECLARING class's store key —
    /// `C::B` inherited from `Base` maps to `Base::B`.
    /// §8.9: hier-shape-aware variant — `Cls::member` may reach resolution
    /// as a TWO-SEGMENT Ident whose leaf the generic resolver collapses to
    /// (`resolve_hier_name([C, R])` yields bare "R"), losing the class. Map
    /// from the ORIGINAL segments instead.
    pub(super) fn static_fixed_key_from_hier(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<String> {
        match hier.path.len() {
            1 => self.static_fixed_key_for_name(&hier.path[0].name.name),
            2 if hier.path[0].selects.is_empty() => {
                let cls = &hier.path[0].name.name;
                if !self.module.classes.contains_key(cls) {
                    return None;
                }
                self.static_fixed_key_in(cls, &hier.path[1].name.name)
            }
            _ => None,
        }
    }

    pub(super) fn static_fixed_key_for_name(&self, name: &str) -> Option<String> {
        // Fast reject before building any pattern searcher: both shapes below
        // need a `::` or `.` separator, and the overwhelming majority of calls
        // pass a bare identifier. This runs under `instance_assoc_member`
        // (22.3M calls on an axi4Lite UVM run) where the two `split_once`
        // searchers cost ~3% of the whole run.
        if !name.as_bytes().iter().any(|&b| b == b':' || b == b'.') {
            return None;
        }
        let (cls, member) = name.split_once("::").or_else(|| name.split_once('.'))?;
        if member.is_empty() || member.contains(':') || member.contains('.') {
            return None;
        }
        if !self.module.classes.contains_key(cls) {
            return None;
        }
        self.static_fixed_key_in(cls, member)
    }

    /// Does `cls` REDECLARE `member` as a STATIC collection — i.e. declare it
    /// in its OWN body while an ANCESTOR also declares it? Used to distinguish
    /// a derived class that restates a base's static collection (gets its own
    /// §8.9 cell) from a class that merely INHERITS it (shares the ancestor's
    /// cell) or that is the SOLE declarer (keeps the bare store). A sole
    /// declarer must NOT report true — routing its per-class key would split
    /// storage that registration keeps bare.
    pub(super) fn class_declares_coll(&self, cls: &str, member: &str) -> bool {
        let owns = self
            .module
            .classes
            .get(cls)
            .map(|cd| cd.static_collections.iter().any(|(n, _, _)| n == member))
            .unwrap_or(false);
        if !owns {
            return false;
        }
        // Only a RESTATE counts: some ancestor must ALSO declare it.
        let mut anc = self
            .module
            .classes
            .get(cls)
            .and_then(|cd| cd.extends.clone());
        while let Some(cn) = anc {
            let cd = self.module.classes.get(&cn);
            match cd {
                Some(d) => {
                    if d.static_collections.iter().any(|(n, _, _)| n == member) {
                        return true;
                    }
                    anc = d.extends.clone();
                }
                None => break,
            }
        }
        false
    }

    /// Is `member` a STATIC queue/assoc/dynamic-array collection property of
    /// `start_class` or an ancestor (i.e. it is in `static_collections`)?
    /// §8.9: `member` is a STATIC scalar/handle property of
    /// `start_class` or an ancestor (not a collection or fixed array,
    /// which have their own stores).
    pub(super) fn class_declares_static_scalar(&self, start_class: &str, member: &str) -> bool {
        let mut cur: Option<&str> = Some(start_class);
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(cn) {
                if cd.static_properties.contains(member)
                    && !cd.static_collections.iter().any(|(n, _, _)| n == member)
                {
                    return true;
                }
                cur = cd.extends.as_deref();
            } else {
                break;
            }
        }
        false
    }

    pub(super) fn member_is_static_coll(&self, start_class: &str, member: &str) -> bool {
        let mut cur: Option<&str> = Some(start_class);
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(cn) {
                if cd.static_collections.iter().any(|(n, _, _)| n == member) {
                    return true;
                }
                cur = cd.extends.as_deref();
            } else {
                break;
            }
        }
        false
    }

    /// Is `member` a STATIC associative-array property of `start_class` or an ancestor?
    pub(super) fn member_is_static_assoc(&self, start_class: &str, member: &str) -> bool {
        let mut cur: Option<&str> = Some(start_class);
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(cn) {
                if cd
                    .static_collections
                    .iter()
                    .any(|(n, is_a, _)| n == member && *is_a)
                {
                    return true;
                }
                cur = cd.extends.as_deref();
            } else {
                break;
            }
        }
        false
    }

    /// A block-local non-string declaration clears a stale string flag for
    /// its bare name. Inside a subroutine frame the removal is logged so the
    /// frame's exit re-inserts it — an enclosing scope's `string m` must not
    /// be clobbered by a nested `int m` (§6.21/§23.8). Outside any frame
    /// (process scope) it is a plain removal, as before.
    pub(super) fn forget_string_flag(&mut self, name: &str) {
        if class_metadata!(self.string_signals, remove(name)) {
            if let Some(log) = self.string_signals_removed.last_mut() {
                log.push(name.to_string());
            }
        }
        // A non-string local declared in a task's own frame shadows a
        // same-named string formal for the rest of that frame.
        if let (Some(entry), Some(top)) = (
            self.task_string_formals.last_mut(),
            self.local_gen_stack.last(),
        ) {
            if entry.fgen == *top {
                entry.strings.retain(|n| n != name);
            }
        }
    }

    pub(super) fn record_frame_string_kind(&mut self, name: &str, is_string: bool) {
        let Some(&fgen) = self.local_gen_stack.last() else {
            return;
        };
        let pos = match self
            .task_string_formals
            .iter()
            .rposition(|e| e.fgen == fgen)
        {
            Some(pos) => pos,
            None => {
                self.task_string_formals.push(TaskFrameStrings {
                    fgen,
                    strings: Vec::new(),
                    others: Vec::new(),
                });
                self.task_string_formals.len() - 1
            }
        };
        let e = &mut self.task_string_formals[pos];
        let (keep, remove) = if is_string {
            (&mut e.strings, &mut e.others)
        } else {
            (&mut e.others, &mut e.strings)
        };
        remove.retain(|n| n != name);
        if !keep.iter().any(|n| n == name) {
            keep.push(name.to_string());
        }
    }

    /// Resolve this formal's string kind without discarding an explicit
    /// typedef scope or a declaring alias's lexical scope.
    pub(super) fn frame_formal_is_string(&self, dt: &DataType) -> bool {
        self.frame_formal_is_string_in(dt, "")
    }

    pub(super) fn frame_formal_is_string_in(&self, dt: &DataType, scope: &str) -> bool {
        if scope.is_empty() && self.plain_class_ref(dt).is_some() {
            return false;
        }
        let mut current = dt;
        let mut prefix = scope.to_string();
        let mut seen = Vec::<String>::new();
        for _ in 0..16 {
            if Self::is_string_data_type(current) {
                return true;
            }
            let DataType::TypeReference { name, .. } = current else {
                return false;
            };
            let leaf = name.name.name.as_str();
            let scoped = name.has_scope();
            let lexical = (!scoped && !prefix.is_empty()).then(|| format!("{prefix}::{leaf}"));
            let lexical = lexical.filter(|key| self.module.typedef_types.contains_key(key));
            let key = if scoped {
                name.qualified()
            } else if let Some(key) = lexical {
                key
            } else {
                // A bare runtime type parameter wins over a same-named
                // global alias. A target reached through a package alias
                // instead keeps the package's lexical type lookup.
                let parameter_site = prefix.is_empty()
                    || self
                        .module
                        .classes
                        .get(&prefix)
                        .is_some_and(|cd| cd.type_param_names.iter().any(|n| n == leaf));
                if parameter_site {
                    let bound = self.resolve_type_param_binding(leaf).or_else(|| {
                        let h = self.this_stack.last().copied().flatten()?;
                        self.heap.get(h)?.as_ref()?.type_bindings().get(leaf).cloned()
                    });
                    if let Some(bound) = bound {
                        if bound == "string" {
                            return true;
                        }
                        if seen.contains(&bound) {
                            return false;
                        }
                        seen.push(bound.clone());
                        let Some(next) = self.module.typedef_types.get(&bound) else {
                            return false;
                        };
                        prefix = bound
                            .rsplit_once("::")
                            .map_or(String::new(), |(p, _)| p.to_string());
                        current = next;
                        continue;
                    }
                }
                leaf.to_string()
            };
            if seen.contains(&key) {
                return false;
            }
            seen.push(key.clone());
            // lookup_scoped_type permits a leaf fallback. An explicitly
            // qualified declaration must not bind an unrelated leaf alias.
            let Some(next) = self.module.typedef_types.get(&key) else {
                return false;
            };
            prefix = key
                .rsplit_once("::")
                .map_or(String::new(), |(p, _)| p.to_string());
            current = next;
        }
        false
    }

    /// Reclassify a bound blocking method task after its callee context is
    /// active. Replace the entry already owned by TaskCleanup; do not push
    /// another entry or change its teardown ownership.
    pub(super) fn refresh_bound_task_string_kinds(
        &mut self,
        ports: &[crate::ast::decl::FunctionPort],
    ) {
        let Some(&fgen) = self.local_gen_stack.last() else {
            return;
        };
        let Some(pos) = self
            .task_string_formals
            .iter()
            .rposition(|e| e.fgen == fgen)
        else {
            return;
        };
        if let Some(entry) = self.task_frame_strings(fgen, ports) {
            self.task_string_formals[pos] = entry;
        }
    }

    /// The `task_string_formals` entry for a task frame of generation `fgen`
    /// with formals `ports`, or `None` when no formal needs one.
    pub(super) fn task_frame_strings(
        &self,
        fgen: u64,
        ports: &[crate::ast::decl::FunctionPort],
    ) -> Option<TaskFrameStrings> {
        let mut strings = Vec::new();
        let mut others = Vec::new();
        for port in ports {
            let n = &port.name.name;
            if self.frame_formal_is_string(&port.data_type) {
                strings.push(n.clone());
            } else {
                // A different process may declare a string of this name later.
                others.push(n.clone());
            }
        }
        (!strings.is_empty() || !others.is_empty()).then_some(TaskFrameStrings {
            fgen,
            strings,
            others,
        })
    }

    /// Does the frame-local or design name `name` hold a `string`? A task
    /// frame's own formals decide for the names they declare (see
    /// `task_string_formals`); otherwise the global `string_signals` set.
    #[inline]
    pub(super) fn frame_name_is_string(&self, name: &str) -> bool {
        match self.task_frame_string_flag(name) {
            Some(is_string) => is_string,
            None => self.string_signals.contains(name),
        }
    }

    /// §13.5 / §6.16: whether `name` is a `string` formal (`Some(true)`) or
    /// a non-string formal (`Some(false)`) of the task frame that holds it in
    /// the running process; `None` when that frame is not a task frame with a
    /// `task_string_formals` entry for it. The innermost frame declaring
    /// `name` decides, so a nested subroutine's same-named formal or local
    /// is not affected.
    #[inline]
    pub(super) fn task_frame_string_flag(&self, name: &str) -> Option<bool> {
        if self.task_string_formals.is_empty() {
            return None;
        }
        let i = self.frame_index_in_method(name)?;
        self.task_frame_string_flag_at(i, name)
    }

    pub(super) fn frame_index_in_method(&self, name: &str) -> Option<usize> {
        let base = self.method_local_base.last().copied().unwrap_or(0);
        let rel = self
            .local_stack
            .get(base..)?
            .iter()
            .rposition(|f| f.contains_key(name))?;
        Some(base + rel)
    }

    pub(super) fn task_frame_string_flag_at(&self, i: usize, name: &str) -> Option<bool> {
        let fgen = *self.local_gen_stack.get(i)?;
        let entry = self
            .task_string_formals
            .iter()
            .rev()
            .find(|e| e.fgen == fgen)?;
        if entry.strings.iter().any(|n| n == name) {
            Some(true)
        } else if entry.others.iter().any(|n| n == name) {
            Some(false)
        } else {
            None
        }
    }

    /// Does the lvalue mention any of `names` — root identifier segments or
    /// member names — without allocating? Mirrors `collect_lvalue_target_names`.
    pub(super) fn lvalue_hits_names(lhs: &Expression, names: &HashSet<String>) -> bool {
        match &lhs.kind {
            ExprKind::Ident(h) => h.path.iter().any(|seg| names.contains(&seg.name.name)),
            ExprKind::MemberAccess(bx_member_access4) => {let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                names.contains(&member.name) || Self::lvalue_hits_names(expr, names)
            }
            ExprKind::Index { expr, .. } => {
                Self::lvalue_hits_names(expr, names)
             },
            ExprKind::RangeSelect(bx_range_select2) => {let expr = &bx_range_select2.expr;
                Self::lvalue_hits_names(expr, names)
             }
            ExprKind::Concatenation(parts) => {
                parts.iter().any(|p| Self::lvalue_hits_names(p, names))
            }
            _ => false,
        }
    }

    /// The class collection names that a variable declared outside every
    /// class also has: at the top level or in a package, or in an instance of
    /// a module that declares classes. Meaningful only before the static
    /// collections are registered, which adds their own names to the same
    /// tables.
    pub(super) fn names_declared_outside_classes(&self) -> HashSet<String> {
        let m = &self.module;
        let scoped = self.any_modclass();
        m.var_decl_types
            .keys()
            .chain(m.signals.keys())
            .chain(m.arrays.keys())
            .chain(m.associative_arrays.keys())
            .chain(m.queue_vars.iter())
            .chain(m.dynamic_arrays.iter())
            .chain(m.coll_shapes.keys())
            .filter_map(|n| match n.rsplit_once('.') {
                Some((_, leaf)) => scoped.then_some(leaf),
                None => Some(n.as_str()),
            })
            .filter(|n| self.coll_member_possible(n))
            .map(str::to_string)
            .collect()
    }

    /// The running method's own store of the bare collection `name`, when
    /// that name is one of `clashing_class_colls` and no local struct or
    /// array of structs hides it (§23.9).
    #[cold]
    #[inline(never)]
    pub(super) fn own_clashing_coll(&self, name: &str) -> Option<String> {
        self.clashing_class_colls
            .contains(name)
            .then(|| self.instance_assoc_member(name))
            .flatten()
            .filter(|_| !self.frame_struct_hides(name))
    }

    /// Does the static collection `member` need per-DECLARING-class storage?
    /// True when TWO OR MORE distinct classes declare it (§8.9) — sibling
    /// collisions (the four `uvm_cmdline_*` classes each declaring
    /// `static … settings[$]`) and a derived class that REDECLARES a base's
    /// static collection (`d::m_q` vs `b::m_q`) alike. Inherited-ONLY access
    /// (a single declarer) keeps the bare store the runtime relies on.
    pub(super) fn static_coll_name_collides(&self, member: &str) -> bool {
        if self.colliding_static_colls_ready {
            return self.colliding_static_colls.contains(member);
        }
        let mut decls: Vec<&str> = self
            .module
            .classes
            .values()
            .filter(|cd| cd.static_collections.iter().any(|(nm, _, _)| nm == member))
            .map(|cd| cd.name.as_str())
            .collect();
        decls.sort_unstable();
        decls.dedup();
        decls.len() >= 2
    }

    /// Is a STATIC assoc collection member string-keyed? Walks `start_class`
    /// up its extends chain consulting `static_assoc_key_types`. A key type
    /// recorded as a plain TYPE PARAMETER (e.g. `static T map[K];` where the
    /// active specialization binds `K` to `string`) is resolved through the
    /// active specialization [1] before judging; statics have no instance so
    /// `current_spec` is the only binding source.
    pub(super) fn static_member_is_string_keyed(&self, start_class: &str, member: &str) -> bool {
        let mut cur = Some(start_class.to_string());
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(&cn) {
                if cd
                    .static_collections
                    .iter()
                    .any(|(n, is_a, _)| n == member && *is_a)
                {
                    if let Some(kt) = cd.static_assoc_key_types.get(member) {
                        let mut concrete = self
                            .resolve_type_param_binding(kt)
                            .unwrap_or_else(|| kt.clone());
                        if let Some(c2) = self.resolve_type_param_binding(&concrete) {
                            concrete = c2;
                        }
                        if concrete == "string" {
                            return true;
                        }
                    }
                }
                cur = cd.extends.clone();
            } else {
                break;
            }
        }
        false
    }

    /// Does `start_class` or an ancestor declare `name` as a STATIC
    /// queue/assoc/dynamic-array collection (i.e. it is in
    /// `static_collections`)?
    pub(super) fn collection_is_static_in(&self, start_class: &str, name: &str) -> bool {
        let mut cur: Option<&str> = Some(start_class);
        while let Some(cn) = cur {
            if let Some(cd) = self.module.classes.get(cn) {
                if cd.static_collections.iter().any(|(n, _, _)| n == name) {
                    return true;
                }
                if cd.properties.contains_key(name) {
                    return false;
                }
                cur = cd.extends.as_deref();
            } else {
                break;
            }
        }
        false
    }

    /// `#[cold]` + never inlined: this hangs off a guard that runs 22M+
    /// times on a UVM run, and letting it fatten `instance_assoc_member`
    /// measurably perturbed that hot path's code generation.
    #[cold]
    #[inline(never)]
    pub(super) fn chained_member_scoped(&self, name: &str, fd: usize) -> Option<String> {
        // A dotted name with THREE or more segments can be a HANDLE CHAIN
        // to a collection member (`o.sub.g`). Every fallback that funnels
        // through here got None for it, so a chained element write landed
        // nowhere and a chained read came back x. Walk the chain through
        // heap properties; a module hierarchical path fails the first hop
        // (or the final class-membership check) and returns None exactly
        // as before. Two-segment forms keep their existing paths — the
        // last-dot probe below is a short backward scan, so they exit at
        // nearly the original cost.
        if self.no_class_objects() {
            return None;
        }
        let ld = name.rfind('.').unwrap_or(fd);
        if ld == fd {
            return None;
        }
        // The FINAL segment must be a collection member declared by SOME
        // class — kills module hierarchical paths before any handle
        // evaluation (whose static-property probe walks the class-context
        // chain on a miss). The unscanned middle keeps the '#'/'[' reject.
        let member_leaf = &name[ld + 1..];
        if name[fd..ld].bytes().any(|b| matches!(b, b'#' | b'[')) {
            return None;
        }
        if !self.chained_coll_members().contains(member_leaf) {
            return None;
        }
        let segs: Vec<&str> = name.split('.').collect();
        let mut h = if segs[0] == "this" || segs[0] == "super" {
            self.this_stack.last().copied().flatten()?
        } else {
            self.eval_ident_handle(segs[0])?
        };
        if h == 0 {
            return None;
        }
        for seg in &segs[1..segs.len() - 1] {
            let inst = self.heap.get(h).and_then(|o| o.as_ref())?;
            h = inst.read_prop(*seg).and_then(|v| v.to_u64())? as usize;
            if h == 0 {
                return None;
            }
        }
        let member = segs[segs.len() - 1];
        // §8.14: the copy the last handle's declared class sees.
        if self.prop_maybe_shadowed(member) {
            let mut path = Self::chain_expr(&[segs[0].to_string()], crate::ast::Span::dummy());
            if let ExprKind::Ident(p) = &mut path.kind {
                let head = p.path[0].clone();
                p.path.extend(segs[1..].iter().map(|s| {
                    let mut seg = head.clone();
                    seg.name.name = s.to_string();
                    seg
                }));
            }
            if let Some(seen) = self.shadowed_member_rewrite(&path)
                && let ExprKind::MemberAccess(m) = &seen.kind
            {
                return Some(Self::handle_member_key(h, &m.member.name));
            }
        }
        // The final object's CLASS must declare the member as an
        // array/collection property — this is what keeps an unrelated
        // name whose value happens to collide with a live handle from
        // hijacking the resolution.
        let mut cur = self
            .heap
            .get(h)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string());
        while let Some(c) = cur {
            let Some(cd) = self.module.classes.get(&c) else {
                break;
            };
            if cd.array_properties.contains_key(member)
                || cd.array_nd_properties.contains_key(member)
                || cd.queue_properties.contains_key(member)
                || cd.assoc_properties.contains_key(member)
            {
                return Some(format!("{}#{}", h, member));
            }
            if Self::class_declares_member(cd, member) {
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// Every collection/array member name declared by ANY class, built once.
    /// The cheap pre-filter for chained-handle resolution: a leaf that is in
    /// no class cannot be a member chain, so no handle evaluation (whose
    /// static-property probe walks the class-context chain on a miss) runs
    /// for module hierarchical names.
    pub(super) fn chained_coll_members(&self) -> &HashSet<String> {
        self.chained_coll_member_names.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            for cd in self.module.classes.values() {
                for k in cd
                    .array_properties
                    .keys()
                    .chain(cd.array_nd_properties.keys())
                    .chain(cd.queue_properties.keys())
                    .chain(cd.assoc_properties.keys())
                {
                    set.insert(k.clone());
                }
            }
            set
        })
    }

    /// §20.7: the instance-scoped store (`<handle>#<member>`) behind a
    /// HANDLE-QUALIFIED array member operand — `a.M`, `this.M`. `new`
    /// registers every fixed-size array property under that name in the
    /// `arrays`/`arrays_2d`/`arrays_nd` tables, so once the operand resolves
    /// to it the ordinary declared-bounds path answers the query.
    ///
    /// Both spellings the parser produces are accepted: an explicit
    /// `MemberAccess`, and the flattened two-segment `Ident` — the same pair
    /// `assign_class_collection_pattern` already resolves for whole-array
    /// writes. Returns None unless the object's class, or an ancestor, really
    /// declares `member` as a fixed-size array, which leaves a module
    /// hierarchical path and a packed (non-array) member on their existing
    /// paths.
    pub(super) fn handle_member_array_name(&self, expr: &Expression) -> Option<String> {
        let (handle, member) = match &expr.kind {
            ExprKind::MemberAccess(bx_member_access5) => {let (base, member) = (&bx_member_access5.expr, &bx_member_access5.member);
                let h = match &base.kind {
                    ExprKind::This => self.this_stack.last().copied().flatten()?,
                    ExprKind::Ident(b) if b.path.len() == 1 && b.path[0].selects.is_empty() => {
                        self.eval_ident_handle(&b.path[0].name.name)?
                    }
                    _ => return None,
                };
                (h, member.name.as_str())
            }
            ExprKind::Ident(hi)
                if hi.path.len() == 2 && hi.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let base = &hi.path[0].name.name;
                let h = if base == "this" || base == "super" {
                    self.this_stack.last().copied().flatten()?
                } else {
                    self.eval_ident_handle(base)?
                };
                (h, hi.path[1].name.name.as_str())
            }
            _ => return None,
        };
        if handle == 0 {
            return None;
        }
        let mut cur = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.to_string());
        while let Some(c) = cur {
            let Some(cd) = self.module.classes.get(&c) else {
                break;
            };
            if cd.array_properties.contains_key(member)
                || cd.array_nd_properties.contains_key(member)
            {
                return Some(format!("{}#{}", handle, member));
            }
            if Self::class_declares_member(cd, member) {
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// `format!("{}#{}", handle, member)`: the instance-scoped store name of
    /// a collection member, built without the formatting machinery.
    pub(super) fn handle_member_key(handle: usize, member: &str) -> String {
        let mut out = String::with_capacity(member.len() + 21);
        Self::push_i64(&mut out, handle as i64);
        out.push('#');
        out.push_str(member);
        out
    }

    pub(super) fn instance_assoc_member(&self, name: &str) -> Option<String> {
        if self.module.classes.is_empty() {
            return None;
        }
        // §8.9: `Cls::member` / flattened `Cls.member` spellings of a static
        // fixed array resolve to the declaring class's store BEFORE the
        // dotted-name guard below can reject them.
        if let Some(k) = self.static_fixed_key_for_name(name) {
            return Some(k);
        }
        // §23.9 / §13.5 (#534): an unpacked-array FORMAL of the running
        // method is bound under its bare name (a module-array row plus a
        // frame marker) and shadows a same-named class member; it must not
        // be lifted to the object's storage. The array-row test keeps the
        // marker probe off the common path.
        if self.has_array_entry(name)
            && let Some(frame) = self.local_stack.last()
            && frame.contains_key(&format!("\u{1}array_formal:{name}"))
        {
            return None;
        }
        // This guard sees every call (22M+ on a UVM run): keep the ORIGINAL
        // vectorizable one-pass `any` for the overwhelmingly common bare
        // names (a manual classify loop here measured +0.5% instructions on
        // an axi4 UVM run), and only when a special byte exists rescan to
        // tell a rejected spelling from a possible handle chain.
        if name.bytes().any(|b| matches!(b, b'#' | b'.' | b'[')) {
            let mut first_dot: Option<usize> = None;
            for (i, b) in name.bytes().enumerate() {
                match b {
                    b'#' | b'[' => return None,
                    b'.' => {
                        first_dot = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let fd = first_dot?;
            return self.chained_member_scoped(name, fd);
        }
        // Every store below is a collection some class declares under this
        // name (or types with a parameter or a dimensioned typedef).
        if !self.coll_member_possible(name) {
            return None;
        }
        // §8.10 / §13.3: the running subroutine's own formal or automatic
        // local of this name (an entry in its rename frame, or a scalar in
        // its local frame) shadows a same-named property:
        // `uvm_packer::put_bits(ref bit bitstream[])`
        // must read its formal, not the class's `static bit bitstream[]`.
        if self.dyn_name_lookup_innermost(name).is_some() || self.frame_scalar_shadows(name) {
            return None;
        }
        // §8.9: inside a STATIC method there is no `this`; the lexical class
        // context still resolves a bare static-array member to its store.
        let Some(handle) = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0)
        else {
            let ctx = self.class_context_stack.last().cloned().flatten()?;
            // A static QUEUE/ASSOC/dynamic-ARRAY property of a (possibly
            // parameterized) class, accessed BARE inside a static method
            // (e.g. uvm_config_db's `static pool m_rsc[comp]`): route to its
            // per-specialization store (`spec_static_coll_key` folds the
            // active spec), so an ELEMENT read/write `m[k]` and the builtin
            // ops (size/exists/...) agree on ONE store. Without this the
            // element path resolved to the bare name ─ a DIFFERENT store from
            // the per-spec key builtins use ─ so `m[k]=v` stored its value
            // where the later `m[k]`/`exists` never looked (and vice-versa).
            if self.collection_is_static_in(&ctx, name) {
                return Some(self.spec_static_coll_key(name).into_owned());
            }
            return self.static_fixed_key_in(&ctx, name);
        };
        // §8.14: a name some class redeclares names the declaration the
        // running method's class sees.
        if self.shadowed_prop_mask != 0
            && self.prop_maybe_shadowed(name)
            && let Some(store) = self.shadowed_member_store(handle, name)
        {
            return store;
        }
        // Use the runtime class of `this` (from the heap) rather than the
        // lexical class_context_stack.  When a bare method call (e.g. `body()`)
        // is inlined without updating class_context_stack, the stack still
        // holds the CALLER's class (e.g. "uvm_sequence_base"), so a foreach
        // over a member array declared in the concrete subclass ("my_seq")
        // would fail to resolve.  The heap always knows the actual type.
        // Borrowed walk: the owned form allocated the start class name and
        // one String per ancestor level, on a path that runs 22.3M times on
        // an axi4Lite UVM run.
        let inst = self.heap.get(handle).and_then(|x| x.as_ref())?;
        let ctx: &str = inst.class_name.as_str();
        let inst_spec = inst.spec();
        // Per-(class, name) verdict: every step below except a type-parameter
        // binding depends on the class tables only.
        loop {
            {
                let cache = self.member_coll_cache.borrow();
                if let Some(v) = cache.get(ctx).and_then(|m| m.get(name)) {
                    match v {
                        MemberCollKind::Coll(None) => {
                            return Some(Self::handle_member_key(handle, name));
                        }
                        MemberCollKind::Coll(Some(owner)) => {
                            if self.class_is_parameterized(owner) {
                                return Some(
                                    self.static_fixed_key_in_spec(ctx, name, inst_spec)
                                        .unwrap_or_else(|| format!("{}::{}", owner, name)),
                                );
                            }
                            return Some(format!("{}::{}", owner, name));
                        }
                        MemberCollKind::StaticColl => {
                            return Some(self.spec_static_coll_key_in_class_with(
                                name, ctx, inst_spec,
                            ));
                        }
                        MemberCollKind::Plain { raws, unbound } => {
                            let bound = !raws.is_empty()
                                && !inst.type_bindings().is_empty()
                                && raws.iter().any(|r| inst.type_bindings().contains_key(r));
                            if !bound {
                                return unbound.then(|| Self::handle_member_key(handle, name));
                            }
                            break;
                        }
                    }
                }
            }
            let v = self.member_coll_verdict(ctx, name);
            self.member_coll_cache
                .borrow_mut()
                .entry(ctx.to_string())
                .or_default()
                .insert(name.to_string(), v);
        }
        // Flattened index first: it answers the class-only part of the
        // decision (the four property maps and the static-fixed-array list,
        // in ancestry order) in one lookup. A property is declared once, so a
        // name can never be BOTH a static fixed array and a type-parameter-
        // bound collection in the same class — which is what lets the
        // handle-dependent `prop_bound_collection` probe move to the miss
        // path below instead of running at every level.
        if let Some(kind) = self.class_coll_lookup(ctx, name) {
            return Some(match kind {
                None => Self::handle_member_key(handle, name),
                Some(owner) if self.class_is_parameterized(&owner) => self
                    .static_fixed_key_in_spec(ctx, name, inst_spec)
                    .unwrap_or_else(|| format!("{}::{}", owner, name)),
                Some(owner) => format!("{}::{}", owner, name),
            });
        }
        // §8.25: a STATIC collection member (registered in `static_collections`, so
        // absent from `assoc_properties`/`queue_properties`/`class_coll_index`)
        // accessed BARE from an INSTANCE method must still resolve to the class's
        // shared static store — the same cell a static method (`spec_static_coll_key`)
        // and a `ClassName::m[...]` spelling use. Without this the element write
        // `m[k]=v` and later `m[k]`/`m.exists(k)` resolve to DIFFERENT stores
        // (the write auto-created a fresh empty cell), so values read back `x`/0
        // and `exists` is false — uvm_config_db's `m_waiters` waiter map broke
        // exactly this way. Uses the runtime class of `this` as the concrete ctx.
        if self.collection_is_static_in(ctx, name) {
            return Some(self.spec_static_coll_key_in_class_with(name, ctx, inst_spec));
        }
        // Miss: only the per-instance type-binding case can still match.
        if self
            .class_non_member_cache
            .borrow()
            .get(ctx)
            .is_some_and(|set| set.contains(name))
        {
            return None;
        }
        let mut cur: Option<&str> = Some(ctx);
        let mut declared = false;
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            declared |= cd.properties.contains_key(name);
            if self.prop_bound_collection(handle, cn, name) {
                return Some(Self::handle_member_key(handle, name));
            }
            if cd.properties.contains_key(name) {
                break;
            }
            cur = cd.extends.as_deref();
        }
        if !declared {
            // Not a property anywhere in the chain: the verdict cannot
            // depend on this instance's type bindings, so it holds for
            // every object of the class.
            self.class_non_member_cache
                .borrow_mut()
                .entry(ctx.to_string())
                .or_default()
                .insert(name.to_string());
        }
        None
    }

    /// §8.14: the store of the bare member `name` of `this` (`handle`) when
    /// the running method's class sees a declaration that the object's class
    /// hides: `Some(Some(key))` for a collection, `Some(None)` when what it
    /// sees is no collection. `None` when the plain name is the one seen.
    #[cold]
    #[inline(never)]
    fn shadowed_member_store(&self, handle: usize, name: &str) -> Option<Option<String>> {
        let view = match self.vm_light_class.as_deref() {
            Some(c) => c.as_str(),
            None => self.class_context_stack.last()?.as_deref()?,
        };
        let inst = self.heap.get(handle)?.as_deref()?;
        // The context can be a caller's, unrelated to this object.
        let mut cur = Some(inst.class_name.as_str());
        while cur != Some(view) {
            cur = self.module.classes.get(cur?)?.extends.as_deref();
        }
        let key = self.shadowed_prop_key_in(view, handle, name)?;
        let class = key.rsplit_once("::")?.0;
        if self.module.classes.get(class)?.static_properties.contains(name) {
            return Some(self.hidden_static_store(inst, class, name));
        }
        Some(
            (self.class_assoc_member(class, &key) || self.prop_bound_collection(handle, class, name))
                .then(|| Self::handle_member_key(handle, &key)),
        )
    }

    /// Build (once per class) the flattened member -> kind map described on
    /// `class_coll_index`. Walks derived -> base inserting only absent names,
    /// so the first level that declares a name wins, and within a level the
    /// per-instance collections take precedence over static fixed arrays —
    /// exactly the order the original level-by-level walk used.
    /// Look a member up in the flattened index, building it on first use.
    /// The lookup happens INSIDE the borrow so the common (miss / per-instance)
    /// path clones nothing — an earlier version handed back an `Arc` clone,
    /// i.e. an atomic increment on all 22.3M calls, which measured worse than
    /// the work it saved.
    pub(super) fn class_coll_lookup(
        &self,
        class_name: &str,
        member: &str,
    ) -> Option<Option<String>> {
        let cid = self.exact_class_meta_id(class_name)?;
        {
            let b = self.class_coll_index.borrow();
            if let Some(Some(idx)) = b.get(cid as usize) {
                return idx.get(member).cloned();
            }
        }
        self.build_class_coll_index_id(class_name, cid);
        let b = self.class_coll_index.borrow();
        b.get(cid as usize)
            .and_then(|opt| opt.as_ref())
            .and_then(|idx| idx.get(member).cloned())
    }

    pub(super) fn build_class_coll_index_id(&self, class_name: &str, cid: u32) {
        let mut map: HashMap<String, Option<String>> = HashMap::default();
        // §8.14: a nearer declaration of any kind hides a base collection.
        let mut hidden: HashSet<&str> = HashSet::default();
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            for k in cd
                .assoc_properties
                .keys()
                .chain(cd.queue_properties.keys())
                .chain(cd.array_properties.keys())
                .chain(cd.array_nd_properties.keys())
                .filter(|k| !hidden.contains(k.as_str()))
            {
                map.entry(k.clone()).or_insert(None);
            }
            for (n, ..) in cd
                .static_fixed_arrays
                .iter()
                .filter(|(n, ..)| !hidden.contains(n.as_str()))
            {
                map.entry(n.clone()).or_insert_with(|| Some(cn.to_string()));
            }
            hidden.extend(cd.properties.keys().map(String::as_str));
            cur = cd.extends.as_deref();
        }
        let mut cache = self.class_coll_index.borrow_mut();
        let idx = cid as usize;
        if cache.len() <= idx {
            cache.resize_with(idx + 1, || None);
        }
        cache[idx] = Some(map);
    }

    /// The class-only part of `instance_assoc_member` for `name` inside a
    /// method of runtime class `ctx` (see `MemberCollKind`).
    pub(super) fn member_coll_verdict(&self, ctx: &str, name: &str) -> MemberCollKind {
        if let Some(kind) = self.class_coll_lookup(ctx, name) {
            return MemberCollKind::Coll(kind);
        }
        if self.collection_is_static_in(ctx, name) {
            return MemberCollKind::StaticColl;
        }
        let mut raws: Vec<String> = Vec::new();
        let mut unbound = false;
        let mut cur: Option<&str> = Some(ctx);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            unbound = self.prop_bound_collection_in(None, cn, name);
            if let Some(cid) = self.exact_class_meta_id(cn)
                && let Some(raw) = self
                    .prop_raw_ty_cache
                    .borrow()
                    .get(cid as usize)
                    .and_then(|o| o.as_ref())
                    .and_then(|m| m.get(name))
                    .cloned()
                    .flatten()
            {
                if !raws.contains(&raw) {
                    raws.push(raw);
                }
            }
            if unbound || cd.properties.contains_key(name) {
                break;
            }
            cur = cd.extends.as_deref();
        }
        MemberCollKind::Plain { raws, unbound }
    }

    /// Does `class_name` or an ancestor declare `member` as an associative
    /// array or queue/dynamic-array (both stored per-instance as `<h>#<m>`)?
    /// Is `member` of the object at `handle` a collection BY TYPE BINDING —
    /// a property declared with a type parameter that this instance binds to
    /// a typedef carrying a dynamic/queue unpacked dimension (§6.20.3)?
    pub(super) fn prop_bound_collection(
        &self,
        handle: usize,
        class_name: &str,
        member: &str,
    ) -> bool {
        let bindings = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.type_bindings());
        self.prop_bound_collection_in(bindings, class_name, member)
    }

    /// `prop_bound_collection` under the given instance type bindings
    /// (`None`: no binding applies).
    pub(super) fn prop_bound_collection_in(
        &self,
        bindings: Option<&HashMap<String, String>>,
        class_name: &str,
        member: &str,
    ) -> bool {
        let Some(cid) = self.exact_class_meta_id(class_name) else {
            return false;
        };
        let cid_idx = cid as usize;
        // Hit path without allocations: the cached raw type and the
        // instance's binding are borrowed, and the dimension verdict is
        // read by `&str`.
        {
            let cache = self.prop_raw_ty_cache.borrow();
            if let Some(hit) = cache
                .get(cid_idx)
                .and_then(|o| o.as_ref())
                .and_then(|m| m.get(member))
            {
                let Some(raw) = hit.as_deref() else {
                    return false;
                };
                let concrete: &str = bindings
                    .and_then(|b| b.get(raw))
                    .map(String::as_str)
                    .unwrap_or(raw);
                if let Some(&v) = self.collection_dim_cache.borrow().get(concrete) {
                    return v;
                }
            }
        }
        let raw_ty: Option<String> = {
            let hit = self
                .prop_raw_ty_cache
                .borrow()
                .get(cid_idx)
                .and_then(|o| o.as_ref())
                .and_then(|m| m.get(member))
                .cloned();
            if let Some(hit) = hit {
                hit
            } else {
                let mut cur: Option<&str> = Some(class_name);
                let computed: Option<String> = loop {
                    let Some(cn) = cur else { break None };
                    match self.module.classes.get(cn) {
                        Some(cd) => {
                            if let Some(sig) = cd.properties.get(member) {
                                break sig.type_name.as_deref().cloned();
                            }
                            cur = cd.extends.as_deref();
                        }
                        None => break None,
                    }
                };
                let mut cache = self.prop_raw_ty_cache.borrow_mut();
                if cache.len() <= cid_idx {
                    cache.resize_with(cid_idx + 1, || None);
                }
                cache[cid_idx]
                    .get_or_insert_with(HashMap::default)
                    .insert(member.to_string(), computed.clone());
                computed
            }
        };
        let Some(raw) = raw_ty else { return false };
        // A type-param binding resolves first; otherwise the raw name may
        // itself be an array/queue typedef (`my_array_t data;` — the class
        // property elaboration is dim-blind for typedef'd types).
        let concrete = bindings.and_then(|b| b.get(&raw).cloned()).unwrap_or(raw);
        if let Some(&hit) = self.collection_dim_cache.borrow().get(&concrete) {
            return hit;
        }
        // A typedef name may itself be a class-LOCAL typedef, which
        // lives in the declaring class's `typedef_unpacked_dims`, NOT the
        // module-level map. Search BOTH: module-level first (package
        // typedefs), then every class's local typedefs for a matching name
        // with an unsized/queue first dimension (IEEE 1800-2023 §6.18).
        let is_collection_dim = |dims: &Vec<crate::ast::types::UnpackedDimension>| {
            dims.first().is_some_and(|d| {
                matches!(
                    d,
                    crate::ast::types::UnpackedDimension::Unsized(_)
                        | crate::ast::types::UnpackedDimension::Queue { .. }
                        | crate::ast::types::UnpackedDimension::Associative { .. }
                )
            })
        };
        let verdict = if let Some(dims) = self.module.typedef_unpacked_dims.get(&concrete) {
            is_collection_dim(dims)
        } else {
            self.module
                .classes
                .values()
                .find_map(|cd| cd.typedef_unpacked_dims.get(&concrete))
                .is_some_and(|dims| is_collection_dim(dims))
        };
        self.collection_dim_cache
            .borrow_mut()
            .insert(concrete, verdict);
        verdict
    }

    /// Can `member` be a collection store of an object or class
    /// (`class_assoc_member`, `prop_bound_collection`, `static_fixed_key_in`,
    /// `instance_assoc_member`)? Only if some class declares it as an
    /// associative/queue/array property, a static collection or a static
    /// fixed array, or types it with a class parameter or a typedef carrying
    /// unpacked dimensions. Rebuilt after a procedural `typedef`.
    pub(super) fn coll_member_possible(&self, member: &str) -> bool {
        let mut cell = self.coll_member_names.borrow_mut();
        let set = cell.get_or_insert_with(|| {
            let params = &self.class_member_names().params;
            let mut dimmed: HashSet<&str> = self
                .module
                .typedef_unpacked_dims
                .keys()
                .map(String::as_str)
                .collect();
            for cd in self.module.classes.values() {
                dimmed.extend(cd.typedef_unpacked_dims.keys().map(String::as_str));
            }
            let mut names: HashSet<String> = HashSet::default();
            for cd in self.module.classes.values() {
                names.extend(cd.assoc_properties.keys().cloned());
                names.extend(cd.queue_properties.keys().cloned());
                names.extend(cd.array_properties.keys().cloned());
                names.extend(cd.array_nd_properties.keys().cloned());
                names.extend(cd.static_collections.iter().map(|(n, ..)| n.clone()));
                names.extend(cd.static_fixed_arrays.iter().map(|(n, ..)| n.clone()));
                for (p, sig) in cd.properties.iter() {
                    if sig
                        .type_name
                        .as_deref()
                        .is_some_and(|t| params.contains(t.as_str()) || dimmed.contains(t.as_str()))
                    {
                        names.insert(p.clone());
                    }
                }
            }
            names
        });
        set.contains(member)
    }

    pub(super) fn class_assoc_member(&self, class_name: &str, member: &str) -> bool {
        // Walk the ancestry by BORROW. The owned form allocated a String for
        // the start class and another per level (`extends.clone()`); this
        // helper sits under `instance_assoc_member`, which runs 22.3M times
        // on an axi4Lite UVM run.
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            match self.module.classes.get(cn) {
                Some(cd) => {
                    // §7.4.2: a fixed multi-dimensional member (`int m [2][3]`)
                    // stores under `<handle>#m` as a 1-D one does; without
                    // it every whole-member write (`c.m = a`, a pattern, a
                    // row `c.m[1] = '{..}`) resolved nowhere and was dropped.
                    if cd.assoc_properties.contains_key(member)
                        || cd.queue_properties.contains_key(member)
                        || cd.array_properties.contains_key(member)
                        || cd.array_nd_properties.contains_key(member)
                    {
                        return true;
                    }
                    if cd.properties.contains_key(member) {
                        return false;
                    }
                    cur = cd.extends.as_deref();
                }
                None => return false,
            }
        }
        false
    }

    /// Resolve an instance-scoped collection (`<handle>#member`) from a known
    /// heap handle and member name. Returns Some only if `member` is an
    /// associative-array / queue / dynamic-array property of the object's
    /// class. Shared by the MemberAccess-Index base arm and the flattened
    /// `Ident([arr[idx], member])` arm of `expr_assoc_name` so that
    /// `arr[i].coll` and `foreach (arr[i].coll[k])` (parsed as a flattened
    /// Ident) both resolve the CORRECT element's collection — without this,
    /// `foreach (successors[s].m_predecessors[pred])` iterates
    /// `this.m_predecessors` instead of `successors[s].m_predecessors`, so
    /// the graph reads the wrong object's edges.
    ///
    /// This is the one answer to "which store is `obj.member`": every
    /// receiver spelling (`obj.m`, `this.m`, `super.m`, `a.b.m`, `arr[i].m`,
    /// `f().m`, `Cls::h.m`) resolves its object and asks here.
    pub(super) fn handle_collection_name(&self, handle: usize, member: &str) -> Option<String> {
        if handle == 0 {
            return None;
        }
        let inst = self.heap.get(handle).and_then(|x| x.as_ref())?;
        let cn = inst.class_name.as_str();
        // §8.14: `Base::s` of a static that the object's class hides.
        if let Some((base, plain)) = member.rsplit_once("::")
            && self.member_is_static_prop(base, plain)
        {
            return self.hidden_static_store(inst, base, plain);
        }
        if self.class_assoc_member(cn, member) || self.prop_bound_collection(handle, cn, member) {
            Some(Self::handle_member_key(handle, member))
        } else if self.collection_is_static_in(cn, member) {
            // §8.9: a STATIC associative array, queue or dynamic array is
            // one variable of the class, reached through an object "in the
            // usual way": the store the class's own methods use for the bare
            // name (`instance_assoc_member`), keyed by the specialization the
            // object was built with (§8.25), not the caller's.
            Some(self.spec_static_coll_key_in_class_with(member, cn, inst.spec()))
        } else {
            // §8.9: a fixed-size static array member of the receiver's class
            // chain names the class-qualified shared store, of the
            // specialization the object was built with (§8.25).
            self.static_fixed_key_in_spec(cn, member, inst.spec())
        }
    }

    /// Storage key of `ClassName::q` for a static queue or dynamic array
    /// (§8.9): the store the class's own methods use.
    pub(super) fn class_scoped_static_coll(
        &mut self,
        class: &str,
        member: &str,
    ) -> Option<String> {
        if !self.member_is_static_coll(class, member) {
            return None;
        }
        self.ensure_bare_class_scope_statics(class);
        Some(self.spec_static_coll_key_in_class(member, class))
    }

    /// Initialize the statics a bare class-scope reference (`Cls::member`,
    /// `pkg::cls::member` under its mangled key) names, before the access:
    /// the current specialization inside the class itself, else the
    /// default (§8.25.1) — as the parameterized spelling does. Without
    /// this a first access through the bare spelling leaves the store
    /// unregistered/uninitialized and a later `Cls#(W)::member` access
    /// initializes it then, resetting what the bare access already wrote.
    /// A non-parameterized class has no per-spec statics to initialize.
    pub(super) fn ensure_bare_class_scope_statics(&mut self, class: &str) {
        if self.is_mangled_pkg_class(class) || self.class_is_parameterized(class) {
            let sig = match &self.current_spec {
                Some((base, sig)) if base == class => sig.clone(),
                _ => self.canonicalize_spec_sig(class, ""),
            };
            self.ensure_spec_statics(class, &sig);
        }
    }

    /// Is `class` the qualified key `pkg_scope` renamed a colliding
    /// package class to (`p1::lib` for `class lib` in package `p1`,
    /// declared in `p1` per `class_decl_pkg`)? Such a key is how a bare
    /// `p1::lib::member` reference usually arrives — already flattened
    /// to a 2-segment class scope — so its store resolution must supply
    /// the default specialization the 3-segment spelling gets from
    /// [`Self::pkg_class_static_coll_key`] (§8.25.1). A module class
    /// (`top::lib`) and a nested class (`Outer::Inner`) have no
    /// `class_decl_pkg` entry and do not match.
    /// §8.3/§23.8: does a property of the enclosing class (or an ancestor)
    /// shadow the bare name `name`? A class property named like a class
    /// (`other C;` inside `class D`) wins over the class name in a method
    /// body, so `C.seqs` is the property's member, never `C::seqs` — the
    /// class-scope static resolvers must not claim it. Locals/signals are
    /// guarded at the call sites; this covers the property rung.
    pub(super) fn enclosing_class_property_shadows(&self, name: &str) -> bool {
        if name.contains("::") {
            return false;
        }
        let Some(Some(ctx)) = self.class_context_stack.last() else {
            return false;
        };
        let mut cur = Some(ctx.as_str());
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                return false;
            };
            if cd.property_types.contains_key(name)
                || cd.static_properties.contains(name)
                || cd.queue_properties.contains_key(name)
                || cd.assoc_properties.contains_key(name)
                || cd.array_properties.contains_key(name)
                || cd.array_nd_properties.contains_key(name)
                || cd.static_collections.iter().any(|(n, ..)| n == name)
                || cd.static_fixed_arrays.iter().any(|(n, ..)| n == name)
            {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    pub(super) fn is_mangled_pkg_class(&self, class: &str) -> bool {
        class.split_once("::").is_some_and(|(pkg, _)| {
            self.module
                .class_decl_pkg
                .get(class)
                .is_some_and(|decl_pkg| decl_pkg == pkg)
        })
    }

    /// The class key `pkg::cls::member` resolves to when it names a static
    /// collection (queue, dynamic or associative array, or fixed-size
    /// array) of class `cls` declared in package `pkg` — the one resolver
    /// every package-strip guard asks, so they cannot drift from
    /// [`Self::pkg_class_static_coll_key`]. Ownership must match
    /// POSITIVELY: `class_decl_pkg` records only package-declared classes,
    /// so a `$unit`/module `class lib` has no entry and must never claim
    /// `p1::lib.seqs` from a package variable `lib` in `p1` (§26.3); a
    /// same-named class in ANOTHER package, a package variable of that
    /// name, or a local/signal shadowing the package name likewise leaves
    /// the reference a package variable. When same-named classes collide
    /// (two packages, or a package and `$unit`/a module), `pkg_scope`
    /// renames the package class to its qualified spelling `pkg::cls` in
    /// the class table and `class_decl_pkg` alike, while the 3-segment
    /// reference keeps the bare segments — so the mangled key is tried
    /// first, then the bare key of an unmangled package class.
    pub(in crate::compiler::simulator) fn pkg_class_static_owner(
        &self,
        pkg: &str,
        cls: &str,
        member: &str,
    ) -> Option<String> {
        if !self.module.packages.contains(pkg)
            || self.signal_name_to_id.contains_key(pkg)
            || self.local_stack.last().is_some_and(|m| m.contains_key(pkg))
        {
            return None;
        }
        let qualified = format!("{pkg}::{cls}");
        if self.module.pkg_var_decls.contains_key(&qualified) {
            return None;
        }
        let owner = if self
            .module
            .class_decl_pkg
            .get(&qualified)
            .is_some_and(|decl_pkg| decl_pkg == pkg)
            && self.module.classes.contains_key(&qualified)
        {
            qualified
        } else if self
            .module
            .class_decl_pkg
            .get(cls)
            .is_some_and(|decl_pkg| decl_pkg == pkg)
            && self.module.classes.contains_key(cls)
        {
            cls.to_string()
        } else {
            return None;
        };
        (self.member_is_static_coll(&owner, member)
            || self.static_fixed_key_in(&owner, member).is_some())
        .then_some(owner)
    }

    /// Does `pkg::cls::member` name a static collection of the class
    /// `cls` declared in package `pkg` (see
    /// [`Self::pkg_class_static_owner`])?
    pub(in crate::compiler::simulator) fn pkg_class_static_member(
        &self,
        pkg: &str,
        cls: &str,
        member: &str,
    ) -> bool {
        self.pkg_class_static_owner(pkg, cls, member).is_some()
    }

    /// Storage key of `pkg::Class::member` for a static collection
    /// (§8.25, §8.25.1): the specialization the call path made active
    /// (`p::lib#(8)::seqs` arrives with that wrapper stripped and
    /// `current_spec` carrying `(lib, 8)`; inside the class the bare
    /// `p::lib::seqs` likewise names the current specialization,
    /// §8.25.1), or the default specialization for the bare spelling
    /// outside the class and for `p::lib#()::seqs`. Without this the
    /// receiver resolved to no store: `push_back`/`size` through the
    /// qualified scope were silently dropped and read back empty, and
    /// a `foreach` over the bare spelling iterated a phantom element
    /// of the empty queue.
    pub(in crate::compiler::simulator) fn pkg_class_static_coll_key(
        &mut self,
        pkg: &str,
        cls: &str,
        member: &str,
    ) -> Option<String> {
        let owner = self.pkg_class_static_owner(pkg, cls, member)?;
        let sig = match &self.current_spec {
            Some((base, sig)) if base == &owner => sig.clone(),
            _ => self.canonicalize_spec_sig(&owner, ""),
        };
        if self.member_is_static_coll(&owner, member) {
            self.ensure_spec_statics(&owner, &sig);
            let saved = self.current_spec.take();
            self.current_spec = Some((owner.clone(), sig));
            let key = self.static_prop_key(&owner, member);
            self.current_spec = saved;
            return key;
        }
        let spec_pair = (owner.clone(), sig);
        if let Some(k) = self.static_fixed_key_in_spec(&owner, member, Some(&spec_pair)) {
            self.ensure_spec_statics(&owner, &spec_pair.1);
            return Some(k);
        }
        None
    }

    /// `pkg::Class::static_coll` with selects or a member path below it
    /// (`p::lib::seqs[i]`, `p::lib::grid[i][j]`, `p::lib::seqs[i].field`)
    /// arrives with the qualified base flattened into one Ident (for a
    /// colliding package class, the 2-segment `["p1::lib", "seqs"]`) — under
    /// an `Index`/`MemberAccess` chain, or with the selects and fields
    /// folded into the Ident itself — shapes the generic element
    /// read/write arms do not resolve: the write was dropped and the
    /// read needed a bespoke arm that coerced an x/z index to element 0
    /// and split fixed-array stores from their writes. Rebuild it over
    /// the `MemberAccess` base the parameterized spelling
    /// (`p::lib#(8)::seqs[i]`) strips to, so one machinery — bounds,
    /// x/z index, associative key, field — serves both. `whole` also
    /// rewrites the bare collection itself (assignment targets); reads
    /// of the whole collection keep the flat shape their arms resolve.
    pub(in crate::compiler::simulator) fn pkg_class_static_canon(
        &self,
        e: &Expression,
        whole: bool,
    ) -> Option<Expression> {
        // Every rebuild below needs a package-declared class: the flattened
        // 2- and 1-segment shapes ask `is_mangled_pkg_class` and the
        // 3-segment one `pkg_class_static_member`, both of which match a
        // `class_decl_pkg` entry. Without one (a design with no package
        // classes) no expression is rewritten, and the probe, which runs
        // on every select read, is skipped.
        if self.module.class_decl_pkg.is_empty() {
            return None;
        }
        // Peel the select/member wrappers above the qualified base.
        enum Wrap<'a> {
            Index(&'a Expression),
            Member(&'a crate::ast::Identifier),
            Range(&'a Expression),
        }
        let mut wraps: Vec<Wrap> = Vec::new();
        let mut root = e;
        loop {
            match &root.kind {
                ExprKind::Index { expr, index } => {
                    wraps.push(Wrap::Index(index));
                    root = expr;
                }
                ExprKind::MemberAccess(access) => {
                    let (expr, member) = (&access.expr, &access.member);
                    wraps.push(Wrap::Member(member));
                    root = expr;
                }
                ExprKind::RangeSelect(range) => {
                    wraps.push(Wrap::Range(root));
                    root = &range.expr;
                }
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &root.kind else {
            return None;
        };
        // A colliding package class arrives already flattened to the
        // 2-segment `Ident(["p1::lib", "seqs"])` (`pkg_scope` renamed
        // the class to its qualified key); split the key back into its
        // package and class segments so the same rebuild applies. In a
        // module function/task or a class method the reference is not
        // flattened at all and arrives as
        // `MemberAccess(Ident(["p1::lib"]), seqs)`: the innermost peeled
        // member wrap is the static member itself.
        // With this class's specialization already active (inside the
        // class, or a respelled ND chain) the flat shape resolves
        // generically under it; rebuilding would loop through
        // `spec_static_nd_chain`'s respelling.
        let spec_inactive = self
            .current_spec
            .as_ref()
            .is_none_or(|(base, _)| base != &h.path[0].name.name);
        let (pkg_name, cls_name, member_name, member_selects, extra_segs) =
            if h.path.len() >= 3 {
                (
                    h.path[0].name.name.clone(),
                    h.path[1].name.clone(),
                    h.path[2].name.clone(),
                    h.path[2].selects.as_slice(),
                    &h.path[3..],
                )
            } else if h.path.len() == 2
                && self.is_mangled_pkg_class(&h.path[0].name.name)
                && spec_inactive
            {
                let (pkg, cls) = h.path[0].name.name.split_once("::")?;
                (
                    pkg.to_string(),
                    crate::ast::Identifier {
                        name: cls.to_string(),
                        span: h.path[0].name.span,
                    },
                    h.path[1].name.clone(),
                    h.path[1].selects.as_slice(),
                    &h.path[2..],
                )
            } else if h.path.len() == 1
                && self.is_mangled_pkg_class(&h.path[0].name.name)
                && spec_inactive
                && matches!(wraps.last(), Some(Wrap::Member(_)))
            {
                let Some(Wrap::Member(member)) = wraps.pop() else {
                    unreachable!()
                };
                let (pkg, cls) = h.path[0].name.name.split_once("::")?;
                (
                    pkg.to_string(),
                    crate::ast::Identifier {
                        name: cls.to_string(),
                        span: h.path[0].name.span,
                    },
                    member.clone(),
                    [].as_slice(),
                    &h.path[1..],
                )
            } else {
                return None;
            };
        if !h.path[0].selects.is_empty()
            || (h.path.len() >= 3 && !h.path[1].selects.is_empty())
            || (!whole && wraps.is_empty() && extra_segs.is_empty() && member_selects.is_empty())
            || !self.pkg_class_static_member(&pkg_name, &cls_name.name, &member_name.name)
        {
            return None;
        }
        // The qualified base in the MemberAccess shape the parameterized
        // spelling strips to: `((p).lib).seqs`.
        let mut pkg_hier = h.clone();
        pkg_hier.path.truncate(1);
        pkg_hier.path[0].name.name = pkg_name;
        pkg_hier.cached_signal_id = crate::ast::cache::SignalCache::new(None);
        pkg_hier.cached_resolved_name = crate::ast::cache::NameCache::new();
        let cls_access = Expression::new(
            ExprKind::MemberAccess(Box::new(crate::ast::expr::MemberAccessData {
                expr: Box::new(Expression::new(ExprKind::Ident(pkg_hier), e.span)),
                member: cls_name,
                scoped: false,
            })),
            e.span,
        );
        let mut out = Expression::new(
            ExprKind::MemberAccess(Box::new(crate::ast::expr::MemberAccessData {
                expr: Box::new(cls_access),
                member: member_name,
                scoped: false,
            })),
            e.span,
        );
        // Selects/fields folded into the flattened Ident, innermost first.
        for sel in member_selects {
            out = Expression::new(
                ExprKind::Index {
                    expr: Box::new(out),
                    index: Box::new(sel.clone()),
                },
                e.span,
            );
        }
        for seg in extra_segs {
            out = Expression::new(
                ExprKind::MemberAccess(Box::new(crate::ast::expr::MemberAccessData {
                    expr: Box::new(out),
                    member: seg.name.clone(),
                    scoped: false,
                })),
                e.span,
            );
            for sel in &seg.selects {
                out = Expression::new(
                    ExprKind::Index {
                        expr: Box::new(out),
                        index: Box::new(sel.clone()),
                    },
                    e.span,
                );
            }
        }
        for wrap in wraps.iter().rev() {
            out = match wrap {
                Wrap::Index(index) => Expression::new(
                    ExprKind::Index {
                        expr: Box::new(out),
                        index: Box::new((*index).clone()),
                    },
                    e.span,
                ),
                Wrap::Member(member) => Expression::new(
                    ExprKind::MemberAccess(Box::new(crate::ast::expr::MemberAccessData {
                        expr: Box::new(out),
                        member: (*member).clone(),
                        scoped: false,
                    })),
                    e.span,
                ),
                Wrap::Range(orig) => {
                    let ExprKind::RangeSelect(range) = &orig.kind else {
                        unreachable!()
                    };
                    Expression::new(
                        ExprKind::RangeSelect(Box::new(RangeSelectData {
                            expr: Box::new(out),
                            ..(**range).clone()
                        })),
                        e.span,
                    )
                }
            };
        }
        Some(out)
    }

    /// Whether `expr` names a whole associative array, so that a select of it
    /// takes a key and not an index (§7.8).
    pub(super) fn names_assoc_array(&mut self, expr: &Expression) -> bool {
        self.has_any_assoc_arrays()
            && self
                .expr_assoc_name(expr)
                .is_some_and(|name| self.is_associative_array(&name))
    }

    /// Instance-scoped storage name for an associative-array access whose
    /// base expression is either a bare member (`m` — uses `this`) or a
    /// member of another object (`obj.m`). Returns `<handle>#<member>`.
    pub(super) fn expr_assoc_name(&mut self, expr: &Expression) -> Option<String> {
        // §8.14: a member the object's class redeclares is the copy the
        // reference's declared class sees.
        if let Some(seen) = self.shadowed_rewrite(expr) {
            return self.expr_assoc_name(&seen);
        }
        // §7.8: a collection MEMBER OF A STRUCT property (`obj.pkt.qmem[k]`,
        // `pkt.qmem.push_back(v)`, `pkt.dmem = new[n]`) stores under the
        // instance-scoped `<handle>#<prop>.<member>`, registered on first
        // sight — before the direct-property arms below, which cannot see
        // through the struct member path.
        if let Some(n) = self.class_struct_coll_name(expr) {
            return Some(n);
        }
        // `this.m` / `obj.m` (either parse shape) on an object resolves to a
        // store only for a member some class can hold as a collection.
        let obj_member_name = match &expr.kind {
            // Every receiver shape but a class scope or specialization (the
            // static-collection arms) — checked by NAME before the arms below
            // evaluate a nested, indexed or call receiver: a name no class can
            // hold as a collection resolves to no store whatever the object.
            ExprKind::MemberAccess(bx_member_access6) => { let (base, member) = (&bx_member_access6.expr, &bx_member_access6.member); match &base.kind {
                ExprKind::Ident(bh)
                    if bh.path.len() == 1
                        && self.module.classes.contains_key(&bh.path[0].name.name) =>
                {
                    None
                }
                ExprKind::Specialization(_bx_specialization) => { None },
                _ => Some(member.name.as_str()),
            } },
            ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty() => {
                Some(h.path[1].name.name.as_str())
            }
            _ => None,
        };
        if obj_member_name.is_some_and(|m| !self.coll_member_possible(m)) {
            // `foreach (s.sp[2][k])`: a selected struct member may still
            // name an element of a fixed array of collections (§7.4.5).
            if let ExprKind::Ident(h) = &expr.kind
                && h.path.len() == 2
                && !h.path[1].selects.is_empty()
                && self.indexed_colls_live()
            {
                return self.selected_ident_coll_name(expr);
            }
            return None;
        }
        // `obj`/`member` pair → instance-scoped name if `member` is an
        // associative property of the object the handle points at.
        let obj_member = |sim: &Self, obj: &str, member: &str| -> Option<String> {
            // `this.member` — resolve via the current `this` handle, not a
            // variable lookup. Without this, an explicit-`this` associative or
            // queue write (`this.m_successors[k]=1`, as UVM's phase graph and
            // many class methods use) fails to resolve to `<handle>#member` and
            // is silently dropped, while the bare `member[k]=1` form works.
            let handle = if obj == "this" || obj == "super" {
                sim.this_stack.last().copied().flatten().unwrap_or(0)
            } else {
                sim.eval_ident_handle(obj).unwrap_or(0)
            };
            if handle == 0 {
                // §8.9: a static property needs no object, so a null handle
                // names the store of the class it is declared with.
                if !sim.has_static_class_arrays || obj == "this" || obj == "super" {
                    return None;
                }
                let (class, spec) = sim.declared_class_own_spec(obj, None)?;
                return sim.static_fixed_key_in_spec(&class, member, spec.as_ref());
            }
            if obj == "super"
                && let Some(key) = sim.super_static_fixed_key(handle, member)
            {
                return Some(key);
            }
            sim.handle_collection_name(handle, member)
        };
        match &expr.kind {
            // Explicit `this.member` / `obj.member` MemberAccess forms — the
            // flattened-Ident arms below never see them, so a
            // `this.data = val` whole-collection write went unresolved.
            ExprKind::MemberAccess(bx_member_access7) => { let (base, member) = (&bx_member_access7.expr, &bx_member_access7.member); match &base.kind {
                ExprKind::This => obj_member(self, "this", &member.name),
                ExprKind::Ident(bh) if bh.path.len() == 1 => {
                    // A typedef-ALIAS base (`typedef rt#(int) rt_i;` then
                    // `rt_i::all` as a whole-collection RHS) — not a class
                    // name and not an object: resolve the alias's per-spec
                    // static-collection key like the Specialization arm.
                    if !self.module.classes.contains_key(&bh.path[0].name.name)
                        && (bx_member_access7.scoped
                            || !self.enclosing_class_property_shadows(&bh.path[0].name.name))
                        && !self
                            .signal_name_to_id
                            .contains_key(bh.path[0].name.name.as_str())
                        && self
                            .current_spec
                            .as_ref()
                            .is_none_or(|(b, _)| b != &bh.path[0].name.name)
                    {
                        if let Some((base, sig)) = self.resolve_typedef_spec(&bh.path[0].name.name)
                        {
                            if self.member_is_static_coll(&base, &member.name) {
                                let saved = self.current_spec.take();
                                self.current_spec = Some((base.clone(), sig.clone()));
                                let key = self.static_prop_key(&base, &member.name);
                                self.current_spec = saved;
                                return key;
                            }
                            if let Some(k) =
                                self.typedef_static_fixed_key((base, sig), &member.name)
                            {
                                return Some(k);
                            }
                        } else if let Some(k) =
                            self.class_alias_static_key(&bh.path[0].name.name, &member.name)
                        {
                            return Some(k);
                        }
                    }
                    // `ClassName::static_collection.first(ref k)` — when the
                    // base is a CLASS name (not an object variable) and the
                    // member is a static associative-array collection, return
                    // the bare member name (static collections are stored
                    // globally by bare name). Without this, obj_member treats
                    // the class name as an object handle (0 → None), and the
                    // assoc-array first()/next() iteration silently fails.
                    if self.module.classes.contains_key(&bh.path[0].name.name)
                        && (bx_member_access7.scoped
                            || !self.enclosing_class_property_shadows(&bh.path[0].name.name))
                    {
                        // §8.25: an EXPLICITLY parameterized access
                        // `config_db#(int)::m_rsc.exists(c)`/`.num()` arrives
                        // here as a bare `Ident(config_db)` receiver (the outer
                        // value-context eval strips the `Specialization`
                        // wrapper before the builtin method dispatches). The
                        // active `current_spec` still carries `(config_db,
                        // int)`, so resolve the per-spec static-collection key
                        // the same way the `Specialization` arm below does;
                        // otherwise the read lands on bare `m_rsc` while the
                        // matching write went to `config_db#(int)::m_rsc`, and
                        // `exists()`/`num()` report empty.
                        if let Some((cb, cs)) = &self.current_spec {
                            if cb == &bh.path[0].name.name
                                && self.member_is_static_coll(cb, &member.name)
                            {
                                let sb = cb.clone();
                                let ss = cs.clone();
                                let saved = self.current_spec.take();
                                self.current_spec = Some((sb.clone(), ss));
                                let key = self.static_prop_key(&sb, &member.name);
                                self.current_spec = saved;
                                return key;
                            }
                        }
                        // A bare scope on a parameterized class binds its
                        // default specialization: run its static
                        // initializers so the collection store exists
                        // under the per-spec key below.
                        self.ensure_bare_scope_statics(&bh.path[0].name.name);
                        if self.is_associative_array(&member.name)
                            && !self.class_is_parameterized(&bh.path[0].name.name)
                        {
                            return Some(member.name.clone());
                        }
                        // §8.9: `ClassName::S[i]` — the class-qualified
                        // shared store of a fixed-size static array,
                        // resolved through the chain (a subclass scope may
                        // name an inherited static). Initialize the named
                        // specialization first, as the parameterized
                        // spelling does, or a later `Cls#(W)::S` access
                        // resets what this bare access wrote (§8.25.1).
                        // These class-scoped resolutions precede the bare
                        // associative fallback below: a member declared
                        // only in this class is also registered under its
                        // bare name, and `p1::lib::m` in a function/task/
                        // method (the unflattened
                        // `MemberAccess(Ident(["p1::lib"]), m)`) must name
                        // the class store, not bare `m` (§26.3).
                        if let Some(k) =
                            self.static_fixed_key_in(&bh.path[0].name.name, &member.name)
                        {
                            self.ensure_bare_class_scope_statics(&bh.path[0].name.name.clone());
                            return Some(k);
                        }
                        if let Some(k) =
                            self.class_scoped_static_coll(&bh.path[0].name.name, &member.name)
                        {
                            return Some(k);
                        }
                        if self.is_associative_array(&member.name) {
                            return Some(member.name.clone());
                        }
                    }
                    obj_member(self, &bh.path[0].name.name, &member.name)
                }
                // §8.14: a hidden member of a flattened handle chain
                // (`h.b.q` spelled `h.b` + `base::q` by the rewrite above).
                ExprKind::Ident(_) if member.name.contains("::") => {
                    let h = self.eval_handle_expr(base).filter(|&h| h != 0)?;
                    self.handle_collection_name(h, &member.name)
                }
                // `arr[i].member` — base is an array INDEX expression.
                // Evaluate the element to a class handle and resolve the
                // instance-scoped collection `<handle>#member` (an
                // associative array / queue / dynamic array owned by that
                // object). Without this, traversal `successors[s].m_predecessors`
                // resolves to nothing, so the sibling graph reads the wrong
                // object's edges. Restricted to an Index base (not every complex
                // base) so `a.b.member` / `f().member` keep their prior fall-through
                // behavior. Scalar members are unaffected (class_assoc_member
                // returns false → None → caller falls through to the property read).
                ExprKind::Index { .. } => {
                    let h = self.eval_expr(base).to_u64().unwrap_or(0) as usize;
                    self.handle_collection_name(h, &member.name)
                }
                // `pkg::Class::static_coll` — the package-qualified class
                // scope (see pkg_class_static_coll_key). The generic
                // nested arm below evaluates `pkg::Class` as an object
                // handle, gets 0, and resolves no store.
                ExprKind::MemberAccess(access) if matches!(
                    &access.expr.kind,
                    ExprKind::Ident(h)
                        if h.path.len() == 1 && h.path[0].selects.is_empty()
                ) => {
                    let (inner, cls_id) = (&access.expr, &access.member);
                    let ExprKind::Ident(h) = &inner.kind else {
                        unreachable!()
                    };
                    if let Some(k) = self.pkg_class_static_coll_key(
                        &h.path[0].name.name.clone(),
                        &cls_id.name.clone(),
                        &member.name.clone(),
                    ) {
                        return Some(k);
                    }
                    let hnd = self.eval_expr(base).to_u64().unwrap_or(0) as usize;
                    if hnd != 0 {
                        self.handle_collection_name(hnd, &member.name)
                    } else {
                        None
                    }
                }
                // Nested member access: `a.b.c` where `a.b` is itself a
                // MemberAccess (e.g. `ctxt.obj_ref.queue_member`). Evaluate
                // the base to get the intermediate object handle, then resolve
                // the instance-scoped collection on it. This is critical for
                // nested queue property mutation (`c.obj.queue.push_back(c)`) —
                // without it, push_back on a nested queue property silently fails.
                ExprKind::MemberAccess(_bx_member_access8) => {
                    let h = self.eval_expr(base).to_u64().unwrap_or(0) as usize;
                    if h != 0 {
                        self.handle_collection_name(h, &member.name)
                    } else {
                        None
                    }
                }
                // A function-call base (`get_h().member`,
                // `factory.get().queue`): evaluate the call to the object
                // handle it returns and resolve the instance-scoped
                // collection on it. Without this, both the WRITE
                // (`f().member[k] = v`) and the READ (`f().member.exists(k)`)
                // resolved `member` to nothing, so writes were silently
                // dropped and reads came back empty.
                // (`indexed_coll_name` holds the handle such a call returned as
                // a number.)
                ExprKind::Call(_) | ExprKind::Number(_) => {
                    let h = self.eval_expr(base).to_u64().unwrap_or(0) as usize;
                    if h != 0 {
                        self.handle_collection_name(h, &member.name)
                    } else {
                        None
                    }
                }
                // `ClassName#(params)::static_coll` — a parameterized-class
                // static collection (queue/assoc/array) reached through a
                // class SPECIALIZATION receiver rather than `this`/an object.
                // Resolve the per-spec storage key exactly like
                // `spec_static_coll_key` does, so the assoc/queue store name
                // matches the one builtin ops (push_back/size/...) use and is
                // isolated per specialization. Without this the index/assoc
                // read AND write both resolved to None, so `C#(int)::m["a"]=v`
                // (and uvm_config_db's static per-component pool) was silently
                // dropped on write and read back empty.
                ExprKind::Specialization(_bx_specialization1) => {
                    let Some((b, s)) = self.resolve_call_spec_params(
                        Self::extract_call_spec(base),
                        &self.current_spec,
                    ) else {
                        return None;
                    };
                    if self.member_is_static_coll(&b, &member.name) {
                        self.ensure_spec_statics(&b, &s);
                        let saved = self.current_spec.take();
                        self.current_spec = Some((b.clone(), s.clone()));
                        let key = self.static_prop_key(&b, &member.name);
                        self.current_spec = saved;
                        return key;
                    }
                    let spec_pair = (b.clone(), s.clone());
                    if let Some(k) =
                        self.static_fixed_key_in_spec(&b, &member.name, Some(&spec_pair))
                    {
                        self.ensure_spec_statics(&b, &s);
                        return Some(k);
                    }
                    None
                }
                _ => None,
            } },
            ExprKind::Ident(h) if h.path.len() == 1 => {
                // §7.4.5: `foreach (q3[1][j])` names an element of a fixed
                // array of collections as one identifier carrying the select.
                if !h.path[0].selects.is_empty() && self.indexed_colls_live() {
                    return self.selected_ident_coll_name(expr);
                }
                let name = &h.path[0].name.name;
                // A conditional-aggregate result temp (`__xz_cond_aggregate_*`)
                // holds an associative-array value; resolve it as one so a
                // whole-collection copy clears the target's stale entries.
                if name.starts_with("__xz_cond_aggregate")
                    && self.module.associative_arrays.contains_key(name)
                {
                    return Some(name.clone());
                }
                self.instance_assoc_member(name)
            }
            // Flattened `obj.member` as a 2-segment hierarchical Ident.
            ExprKind::Ident(h) if h.path.len() == 2 => {
                // `foreach (s.sp[2][k])`: the same, through a struct member.
                if !h.path[1].selects.is_empty() && self.indexed_colls_live() {
                    return self.selected_ident_coll_name(expr);
                }
                // §8.25.1: a leading segment that is a TYPEDEF ALIAS of a
                // parameterized-class specialization (`typedef rt#(int) rt_i;`
                // then `rt_i::all.push_back(v)` — the call path strips the
                // specialization into `current_spec` and leaves a 2-segment
                // `rt_i.all`) resolves to the per-spec static-collection key,
                // like the `Specialization` and class-name arms above.
                if h.path[0].selects.is_empty()
                    && !self.module.classes.contains_key(&h.path[0].name.name)
                    && (h.path[1].scoped
                        || !self.enclosing_class_property_shadows(&h.path[0].name.name))
                    && !self
                        .signal_name_to_id
                        .contains_key(h.path[0].name.name.as_str())
                    && self
                        .current_spec
                        .as_ref()
                        .is_none_or(|(b, _)| b != &h.path[0].name.name)
                {
                    if let Some((base, sig)) = self.resolve_typedef_spec(&h.path[0].name.name) {
                        if self.member_is_static_coll(&base, &h.path[1].name.name) {
                            let saved = self.current_spec.take();
                            self.current_spec = Some((base.clone(), sig.clone()));
                            let key = self.static_prop_key(&base, &h.path[1].name.name);
                            self.current_spec = saved;
                            return key;
                        }
                        if let Some(k) =
                            self.typedef_static_fixed_key((base, sig), &h.path[1].name.name)
                        {
                            return Some(k);
                        }
                    } else if let Some(k) =
                        self.class_alias_static_key(&h.path[0].name.name, &h.path[1].name.name)
                    {
                        return Some(k);
                    }
                }
                // `arr[i].member` flattened to `Ident([arr[selects], member])` —
                // the parser keeps the index in `path[0].selects`. Evaluate
                // the indexed element to a handle and resolve its collection
                // (the bare `obj_member` path below only works for a plain
                // object name and would resolve `arr` itself, not `arr[i]`).
                if !h.path[0].selects.is_empty() {
                    // Build `arr[i]` (or `arr[i][j]`) as a nested Index
                    // expression — eval_expr resolves an Index base to the
                    // element HANDLE, whereas a flattened
                    // `Ident([seg(arr, selects=[i])])` reads 0 for a
                    // dynamic-array-of-handles element.
                    let arr_ident = Expression::new(
                        ExprKind::Ident(Box::new(HierarchicalIdentifier {
                            root: h.root.clone(),
                            module_scoped: h.module_scoped,
                            path: vec![HierPathSegment {
                                name: h.path[0].name.clone(),
                                selects: Vec::new(),
                                scoped: false,
                            }],
                            span: h.span,
                            cached_signal_id: crate::ast::cache::SignalCache::new(None),
                            cached_resolved_name: crate::ast::cache::NameCache::new(),
                            bound: crate::ast::binding::Bound::UNSET,
                        })),
                        h.span,
                    );
                    let mut base_expr = arr_ident;
                    for sel in &h.path[0].selects {
                        base_expr = Expression::new(
                            ExprKind::Index {
                                expr: Box::new(base_expr),
                                index: Box::new(sel.clone()),
                            },
                            h.span,
                        );
                    }
                    let hd = self.eval_expr(&base_expr).to_u64().unwrap_or(0) as usize;
                    return self.handle_collection_name(hd, &h.path[1].name.name);
                }
                if self.module.classes.contains_key(&h.path[0].name.name) {
                    self.ensure_bare_scope_statics(&h.path[0].name.name);
                    if let Some(k) =
                        self.static_fixed_key_in(&h.path[0].name.name, &h.path[1].name.name)
                    {
                        // As above: a first bare access initializes the
                        // named specialization (§8.25.1).
                        self.ensure_bare_class_scope_statics(&h.path[0].name.name.clone());
                        return Some(k);
                    }
                    if let Some(k) =
                        self.class_scoped_static_coll(&h.path[0].name.name, &h.path[1].name.name)
                    {
                        return Some(k);
                    }
                }
                obj_member(self, &h.path[0].name.name, &h.path[1].name.name)
            }
            // Flattened `pkg::Class::static_coll` (see
            // pkg_class_static_coll_key): the foreach spelling
            // `foreach (p::lib::seqs[i])` and whole-collection reads
            // arrive as this 3-segment Ident, which the object-chain arm
            // below took for a nested handle and resolved nowhere.
            // Gated on the package-class-static predicate itself, with no
            // selects on any segment: an ungated arm shadows the
            // `ClassName::static_handle.member` arm below (every
            // 3-segment singleton access resolved nowhere), and a select
            // on the last segment names an element/row
            // (`p::lib::q_of_q[1]`, `a.b.arr[0]`), whose key the
            // canonicalization and selected-row paths own — returning
            // the outer collection's key here would drop the select.
            ExprKind::Ident(h)
                if h.path.len() == 3
                    && h.path.iter().all(|seg| seg.selects.is_empty())
                    && self.pkg_class_static_member(
                        &h.path[0].name.name,
                        &h.path[1].name.name,
                        &h.path[2].name.name,
                    ) =>
            {
                self.pkg_class_static_coll_key(
                    &h.path[0].name.name.clone(),
                    &h.path[1].name.name.clone(),
                    &h.path[2].name.name.clone(),
                )
            }
            // Flattened `ClassName::static_handle.member` (3+ segments, e.g.
            // a singleton property reached through a static handle `m_inst`,
            // parsed as `Ident[svc, m_inst, m_children]`). The `len==2` arm only
            // covers a variable base; a static-handle head needs the static cell
            // resolved first, else this access keys to a stale/empty store and
            // reads as if unset.
            ExprKind::Ident(h)
                if h.path.len() >= 3 && self.module.classes.contains_key(&h.path[0].name.name) =>
            {
                let n = h.path.len();
                let mut handle = match self
                    .static_prop_key(&h.path[0].name.name, &h.path[1].name.name)
                    .and_then(|k| self.class_statics.get(&k))
                    .and_then(|v| v.to_u64())
                {
                    Some(x) => x as usize,
                    None => return None,
                };
                // Walk any intermediate object segments (`Class::h.a.b.member`).
                for seg in &h.path[2..n - 1] {
                    if handle == 0 {
                        return None;
                    }
                    handle = match self
                        .heap
                        .get(handle)
                        .and_then(|o| o.as_ref())
                        .and_then(|i| i.read_prop(&seg.name.name))
                        .and_then(|v| v.to_u64())
                    {
                        Some(x) => x as usize,
                        None => return None,
                    };
                }
                if handle == 0 {
                    return None;
                }
                self.handle_collection_name(handle, &h.path[n - 1].name.name)
            }
            // Flattened nested OBJECT handle: `a.mid.base` (path.len() >= 3).
            // The receiver is an object chain (`a.mid`), not a static handle.
            // Evaluate the complete receiver, including intermediate selects
            // (`sys.targets[i].ports`), and scope the leaf collection to it.
            // §12.7.3: foreach must use that collection's bounds, not the
            // bounds of an earlier array in the receiver chain.
            ExprKind::Ident(h)
                if h.path.len() >= 3
                    && !self.module.classes.contains_key(&h.path[0].name.name)
                    && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let n = h.path.len();
                let member = h.path[n - 1].name.name.clone();
                let recv = hier_prefix(h);
                let recv_expr = if recv.path.iter().any(|s| !s.selects.is_empty()) {
                    Self::hier_select_chain(&recv, h.span)
                } else {
                    Expression::new(ExprKind::Ident(Box::new(recv)), h.span)
                };
                let hh = self.eval_handle_expr(&recv_expr).unwrap_or(0);
                self.handle_collection_name(hh, &member)
            }
            // Gated by name first: resolving evaluates the selects.
            ExprKind::Index { .. } if self.indexed_colls_live() => {
                self.indexed_coll_name_gated(expr)
            }
            _ => None,
        }
    }

    /// §7.4.5: an ELEMENT of a fixed array of collections is a collection of
    /// its own — `q3[1]` of `int q3[3][$]`, `s.sp[1]` / `fa[i].sp[1]` of a
    /// struct member `T sp[4][$]`. The flattened element name is the store
    /// the element-wise paths (`push_back`, `size`, `q3[1][j]`) already use.
    pub(super) fn indexed_coll_roots(&self) -> &HashSet<String> {
        self.indexed_coll_roots.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            // §7.4.5, §12.7.3, §23.8: every declared collection of
            // collections whose rows are built row by row: queue or dynamic
            // rows, or any rows under a fixed, dynamic or queue outer
            // dimension. Hierarchical names add their leaf as a probe hint.
            for (n, shape) in &self.module.coll_shapes {
                if Self::has_queue_rows(shape) || !matches!(shape.dims[0], Dim::Assoc(_)) {
                    set.insert(n.clone());
                    if let Some((_, leaf)) = n.rsplit_once('.') {
                        set.insert(leaf.to_string());
                    }
                }
            }
            let mut work: Vec<DataType> = Vec::new();
            for cd in self.module.classes.values() {
                // A class property that is itself a fixed array of
                // collections (`int q[3][$]`): its elements are stored
                // per object (see `class_array_of_coll_key`).
                set.extend(cd.array_of_coll_properties.keys().cloned());
                set.extend(
                    (cd.prop_coll_shapes.iter())
                        .filter(|(_, shape)| Self::has_queue_rows(shape))
                        .map(|(n, _)| n.clone()),
                );
                work.extend(cd.property_types.values().cloned());
            }
            work.extend(self.module.typedef_types.values().cloned());
            work.extend(self.module.var_decl_types.values().cloned());
            let mut budget = 65536usize;
            while let Some(dt) = work.pop() {
                if budget == 0 {
                    break;
                }
                budget -= 1;
                if let Some(su) = self.unpacked_struct_of(&dt) {
                    for m in &su.members {
                        for d in &m.declarators {
                            if d.dimensions.len() >= 2
                                && d.dimensions.last().is_some_and(|l| {
                                    Self::coll_kind_of(std::slice::from_ref(l)).is_some()
                                })
                            {
                                set.insert(d.name.name.clone());
                            }
                        }
                        work.push(m.data_type.clone());
                    }
                }
            }
            let mask = set.iter().fold(0u64, |m, n| m | (1u64 << (n.len() & 63)));
            self.indexed_coll_mask.set(mask);
            set
        })
    }

    /// Whether any fixed array of collections exists (also before the
    /// lazily built root set is known): the one-load gate in front of
    /// every indexed-collection probe.
    #[inline(always)]
    pub(super) fn indexed_colls_live(&self) -> bool {
        self.indexed_coll_mask.get() != 0
            || self.indexed_coll_roots.get().is_none()
            || self.local_coll_rows_live
    }

    /// Whether `name` may be one of [`indexed_coll_roots`]: the length
    /// mask rejects most names before any hashing.
    #[inline]
    pub(super) fn indexed_coll_root(&self, name: &str) -> bool {
        let roots = match self.indexed_coll_roots.get() {
            Some(r) => r,
            None => self.indexed_coll_roots(),
        };
        self.indexed_coll_mask.get() & (1u64 << (name.len() & 63)) != 0 && roots.contains(name)
    }

    /// Whether the select `e` (`q3[0]`, `s.sp[1]`) may name an element of
    /// a fixed array of collections: the name it selects from is one
    /// [`indexed_coll_roots`] lists. Allocation-free.
    #[inline]
    pub(super) fn may_name_indexed_coll(&self, e: &Expression) -> bool {
        let ExprKind::Index { expr: base, .. } = &e.kind else {
            return false;
        };
        if self.indexed_coll_mask.get() == 0
            && self.indexed_coll_roots.get().is_some()
            && !self.local_coll_rows_live
        {
            return false;
        }
        let (mut cur, mut selects) = (base.as_ref(), 1);
        while let ExprKind::Index { expr, .. } = &cur.kind {
            cur = expr;
            selects += 1;
        }
        let name = match &cur.kind {
            ExprKind::Ident(h) => match h.path.last() {
                Some(seg) => seg.name.name.as_str(),
                None => return false,
            },
            ExprKind::MemberAccess(bx_member_access9) => { let member = &bx_member_access9.member; member.name.as_str() },
            _ => return false,
        };
        if self.local_coll_rows_live {
            return self.indexed_coll_root(name) || self.local_coll_root(name);
        }
        // A select as deep as a module-scope declaration's dimensions is an
        // element (or a bit of one), never a row: `d[i][j] = v` on
        // `int d[][]` is a plain element write.
        self.indexed_coll_root(name)
            && !(matches!(&cur.kind, ExprKind::Ident(h) if h.path.len() == 1)
                && self
                    .module
                    .coll_shapes
                    .get(name)
                    .is_some_and(|shape| selects >= shape.dims.len()))
    }

    /// Whether `bare` names a subroutine-local collection of collections,
    /// stored under its per-call key with a declared shape (§7.4.5).
    fn local_coll_root(&self, bare: &str) -> bool {
        let shape = match self.dyn_name_lookup(bare) {
            Some(key) if key.starts_with('@') => self.local_coll_shapes.get(key),
            _ => self.module.coll_shapes.get(bare),
        };
        shape.is_some_and(Self::has_queue_rows)
    }

    /// §7.4.5/§7.6/§7.10: `q3[0] = q3[1]`, `s.sp[3] = '{..}`, `r = q3[1]` —
    /// a whole-collection assignment whose target or source is an element
    /// of a fixed array of collections. The scalar element store paths
    /// would treat the element as one value. Returns whether it assigned.
    #[cold]
    #[inline(never)]
    pub(super) fn try_indexed_coll_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        if self.may_name_indexed_coll(lvalue) {
            let Some(name) = self.indexed_coll_name(lvalue) else {
                return false;
            };
            // §7.8.7, §7.4.5: create the target row, or ignore the write.
            if !self.ensure_row(&name) {
                return true;
            }
            let dt = self
                .struct_member_coll_of(&name)
                .map(|(_, dt, _)| dt)
                .or_else(|| {
                    let root = name.split_once('[').map_or(name.as_str(), |(r, _)| r);
                    self.module.var_decl_types.get(root).cloned()
                });
            // §7.12.1: a locator method's result queue.
            if let Some((arr, method, filter, iter)) = self.locator_call(rvalue) {
                let idxs =
                    self.locator_indices_named(&arr, &method, filter.as_ref(), iter.as_deref());
                self.materialize_locator(&name, &arr, &method, &idxs);
                return true;
            }
            return self.assign_whole_coll(&name, dt.as_ref(), rvalue);
        }
        if self.may_name_indexed_coll(rvalue)
            && let Some(dst) = self.expr_assoc_name(lvalue).or_else(|| match &lvalue.kind {
                ExprKind::Ident(h) => Some(self.resolve_hier_name(h).into_owned()),
                _ => None,
            })
            && (self.has_dynamic_array(&dst) || self.is_associative_array(&dst))
            && let Some(src) = self.indexed_coll_name(rvalue)
        {
            if src == dst {
                return true;
            }
            if self.is_associative_array(&dst) {
                self.copy_assoc_entries(&dst, &src);
            } else {
                self.copy_whole_queue(&dst, &src);
            }
            return true;
        }
        false
    }

    /// §7.9.9: the storage of the associative array that `e` selects as a
    /// whole below an associative root — the row `m[k]` of
    /// `int m[int][int]`, `m[i][j]` of `int m[int][$][string]`, `h.m[k]` of a
    /// class property, `t[k]` of a local. (The rows of a fixed, dynamic or
    /// queue root are [`indexed_coll_name`]'s.) The declared shape decides
    /// before any select is evaluated, so a select with a side effect runs
    /// once whichever path takes `e`.
    #[cold]
    #[inline(never)]
    pub(super) fn assoc_row_operand(&mut self, e: &Expression) -> Option<String> {
        let name = self.assoc_subcollection_operand(e, |dim| matches!(dim, Dim::Assoc(_)))?;
        self.is_associative_array(&name).then_some(name)
    }

    /// Resolve an indexed associative operand only after its declaration
    /// shows a collection of the requested kind at that depth.
    pub(super) fn assoc_subcollection_operand(
        &mut self,
        e: &Expression,
        kind: impl FnOnce(&Dim) -> bool,
    ) -> Option<String> {
        if !self.has_coll_rows || !matches!(e.kind, ExprKind::Index { .. }) {
            return None;
        }
        let mut selectors = Vec::new();
        let mut root = e;
        while let ExprKind::Index { expr, index } = &root.kind {
            selectors.push(index.as_ref());
            root = expr;
        }
        let root_name = match &root.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                self.assoc_array_storage_name(root)?
            }
            // A class property reached through a handle (`h.m`, `this.m`).
            ExprKind::MemberAccess(bx_member_access10)
                if self
                    .class_member_names()
                    .shaped_props
                    .contains(&bx_member_access10.member.name) =>
            {let _member = &bx_member_access10.member;
                self.expr_assoc_name(root)?
            }
            ExprKind::Ident(h)
                if h.path.len() >= 2
                    && h.path.last().is_some_and(|s| {
                        s.selects.is_empty()
                            && self
                                .class_member_names()
                                .shaped_props
                                .contains(&s.name.name)
                    }) =>
            {
                self.expr_assoc_name(root)?
            }
            _ => return None,
        };
        // A unique class static uses its bare storage name. Its declaration
        // shape still belongs to the class, including each index's key type.
        let shape = self
            .root_coll_shape(&root_name)
            .or_else(|| match &root.kind {
                ExprKind::MemberAccess(bx_member_access11) => match &bx_member_access11.expr.kind {
                    ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                        self.class_prop_shape(&h.path[0].name.name, &bx_member_access11.member.name)
                    }
                    _ => None,
                },
                ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty() => {
                    self.class_prop_shape(&h.path[0].name.name, &h.path[1].name.name)
                }
                _ => None,
            })?;
        if !shape.dims.get(selectors.len()).is_some_and(kind) {
            return None;
        }
        let mut name = root_name.clone();
        for index in selectors.into_iter().rev() {
            let key = self.nested_level_key_of(&name, &root_name, index)?;
            name = Self::name_with_key(&name, &key);
        }
        Some(name)
    }

    /// §7.9.9: `a = m[k]`, `m[k] = a`, `m[j] = m[k]` — a whole associative
    /// array assigned from or to a row of a multidimensional one (see
    /// [`assoc_row_operand`]). The target is emptied and takes each entry of
    /// the source; a row target is created first (§7.8.7), a missing source
    /// row reads as an empty array (§7.8.6). The scalar paths took the row
    /// as one value and copied no entries. Returns whether it assigned.
    #[cold]
    #[inline(never)]
    pub(super) fn try_assoc_row_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        if let Some(dst) = self.assoc_row_operand(lvalue) {
            if !self.ensure_row(&dst) {
                return true;
            }
            return self.assign_whole_coll(&dst, None, rvalue);
        }
        let Some(src) = self.assoc_row_operand(rvalue) else {
            return false;
        };
        let Some(dst) = self
            .expr_assoc_name(lvalue)
            .or_else(|| self.plain_assoc_operand(lvalue))
            .filter(|n| self.is_associative_array(n))
        else {
            return false;
        };
        if dst != src {
            self.copy_assoc_entries(&dst, &src);
        }
        true
    }

    /// [`indexed_coll_name`] behind the name gate (resolving evaluates the
    /// selects, so only a select of a listed root goes further).
    #[cold]
    #[inline(never)]
    pub(super) fn indexed_coll_name_gated(&mut self, e: &Expression) -> Option<String> {
        if !self.may_name_indexed_coll(e) {
            return None;
        }
        self.indexed_coll_name(e)
    }

    /// `q3[1]` / `s.sp[2]` written as one hierarchical identifier whose
    /// segments carry the selects (the `foreach` array shape).
    #[cold]
    #[inline(never)]
    pub(super) fn selected_ident_coll_name(&mut self, e: &Expression) -> Option<String> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if !self.indexed_coll_root(&h.path.last()?.name.name) {
            return None;
        }
        let chain = Self::hier_select_chain(h, e.span);
        self.indexed_coll_name(&chain)
    }

    #[cold]
    #[inline(never)]
    pub(super) fn indexed_coll_name(&mut self, e: &Expression) -> Option<String> {
        // §13.5.2 (#854): identify a fixed class-row actual before
        // flattening it. The bare flat name is not the object's store;
        // trying it and then resolving the class row evaluated every
        // selector twice (including function calls and increments).
        let mut indices = Vec::new();
        let mut root = e;
        while let ExprKind::Index { expr, index } = &root.kind {
            indices.push(index.as_ref());
            root = expr;
        }
        // The shape probes below may inspect a member receiver more than
        // once before finding its collection store. Capture a side-effectful
        // object receiver once, including for dynamic outer rows that do not
        // take the fixed-row fast path (§11.4.1 / §13.5.2, #854).
        if let ExprKind::MemberAccess(bx_member_access12) = &root.kind
            && !Self::cond_expr_is_effect_free(&bx_member_access12.expr, false)
        {let (recv, member) = (&bx_member_access12.expr, &bx_member_access12.member);
            let value = self.eval_expr(recv);
            let mut selected = Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(self.value_method_arg_expr(&value)),
                    member: member.clone(),
                    scoped: false,
                })),
                root.span,
            );
            for index in indices.iter().rev() {
                selected = Expression::new(
                    ExprKind::Index {
                        expr: Box::new(selected),
                        index: Box::new((**index).clone()),
                    },
                    e.span,
                );
            }
            return self.indexed_coll_name(&selected);
        }
        if let Some((mut key, bounds)) = self.class_fixed_array_of_coll_base(root)
            && bounds.len() == indices.len()
        {
            for (index, &(lo, hi)) in indices.into_iter().rev().zip(&bounds) {
                let value = self.eval_expr(index).to_i64()?;
                if !(lo.min(hi)..=lo.max(hi)).contains(&value) {
                    return None;
                }
                key.push('[');
                Self::push_i64(&mut key, value);
                key.push(']');
            }
            return Some(key);
        }
        if let Some(n) = self.flat_member_name(e)
            && (self.has_dynamic_array(&n)
                || self.has_assoc_entry(&n)
                || self.is_existing_row(&n)
                || (self.struct_colls_possible() && self.ensure_struct_member_coll(&n)))
        {
            return Some(n);
        }
        // An element of a class property that is a fixed array of
        // collections lives under the object-scoped key `<h>#q[i]`; a row
        // of any other collection property under `<h>#m[k]`.
        self.class_fixed_array_of_coll_key(e).or_else(|| {
            self.coll_elem_expr_key(e)
                .filter(|k| self.is_existing_row(k))
        })
    }

    /// A declared row (see [`is_declared_row`]) that exists — one past the
    /// size of a queue or dynamic array above it does not (§7.8.6) — or the
    /// `$+1` slot of a queue, which a write creates (§7.10.1).
    pub(super) fn is_existing_row(&self, name: &str) -> bool {
        self.is_declared_row(name)
            && (self.declared_dim(name).is_some() || self.is_queue_append_slot(name))
    }

    /// Whether `name` (`q[i]`) selects index `q.size()` of the queue of
    /// collections `q`.
    fn is_queue_append_slot(&self, name: &str) -> bool {
        let Some((shape, depth)) = self.coll_shape_at(name) else {
            return false;
        };
        let Some(p) = name.rfind('[') else {
            return false;
        };
        depth >= 1
            && shape.dims[depth - 1] == Dim::Queue
            && name[p + 1..name.len() - 1].parse::<u64>().ok()
                == Some(self.get_queue_size(&name[..p]))
    }

    /// §7.4.5: whether `name` is a row of a declared collection of
    /// collections — selected below its root, above its leaf elements —
    /// whether or not it exists yet.
    pub(super) fn is_declared_row(&self, name: &str) -> bool {
        self.coll_shape_at(name).is_some_and(|(shape, depth)| {
            depth >= 1
                && shape
                    .dims
                    .get(depth)
                    .is_some_and(|d| !matches!(d, Dim::Fixed(_)))
        })
    }

    /// Whether `shape` has a row that is a queue or dynamic array, which a
    /// whole assignment (`m[k] = q`) builds element by element. A fixed row
    /// is laid out by its bounds, and an associative row by the
    /// multidimensional associative paths.
    pub(super) fn has_queue_rows(shape: &CollShape) -> bool {
        shape
            .dims
            .iter()
            .skip(1)
            .any(|d| matches!(d, Dim::Queue | Dim::Dyn))
    }

    /// Evaluate a scalar expression to an i64 in a `&self` context (literals,
    /// const exprs, and simple loop/local/signal variables). Used to resolve
    /// array indices when computing instance-scoped member names.
    /// Immutable resolution of an array-index expression to a `Value` (for the
    /// `&self` handle path). Covers the forms that appear as assoc keys: a
    /// string literal, a local/signal variable (e.g. a `string name`), else a
    /// scalar. Used to key string-keyed assoc element handle reads.
    pub(super) fn eval_index_value_self(&self, e: &Expression) -> Option<Value> {
        match &e.kind {
            ExprKind::StringLiteral(s) => Some(Value::from_string(s)),
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let n = &h.path[0].name.name;
                self.local_stack
                    .last()
                    .and_then(|f| f.get(n).cloned())
                    .or_else(|| self.get_signal_value_by_name(n))
            }
            _ => self
                .eval_scalar_self(e)
                .map(|i| Value::from_u64(i as u64, 32)),
        }
    }

    /// True when `e` is built only from literals, plain names, and
    /// arithmetic — the shapes the elaboration-time constant folder can
    /// settle without any per-call setup. A call, system call, `$bits(type)`,
    /// or member access is left to the runtime paths: for those the folder
    /// clones the whole function table (or typedef table) into a throwaway
    /// elaboration shell on every attempt, and at runtime the attempt almost
    /// always fails anyway (the function needs `this` or a live argument).
    /// On the axi4 UVM base test that throwaway was 6.5 % of all samples.
    pub(super) fn const_fold_shape(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_) => true,
            ExprKind::Ident(h) => h.path.iter().all(|s| s.selects.is_empty()),
            ExprKind::Unary { operand, .. } => Self::const_fold_shape(operand),
            ExprKind::Paren(inner) => Self::const_fold_shape(inner),
            ExprKind::Binary { left, right, .. } => {
                Self::const_fold_shape(left) && Self::const_fold_shape(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::const_fold_shape(condition)
                    && Self::const_fold_shape(then_expr)
                    && Self::const_fold_shape(else_expr)
            }
            _ => false,
        }
    }

    pub(super) fn eval_scalar_self(&self, e: &Expression) -> Option<i64> {
        if Self::const_fold_shape(e) {
            if let Some(v) = super::elaborate::const_eval_i64_with_params(e, None) {
                return Some(v);
            }
        }
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => self
                .scalar_name_value_self(&h.path[0].name.name)?
                .to_u64()
                .map(|x| x as i64),
            // `cfg.idx`, `this.idx`: a property read through a handle.
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let recv = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), e.span);
                let oh = self.eval_handle_expr(&recv).filter(|&oh| oh != 0)?;
                let leaf = &h.path.last()?.name.name;
                self.read_member_value(oh, leaf)?.to_u64().map(|x| x as i64)
            }
            ExprKind::MemberAccess(bx_member_access13) => {let (recv, member) = (&bx_member_access13.expr, &bx_member_access13.member);
                let oh = self.eval_handle_expr(recv).filter(|&oh| oh != 0)?;
                self.read_member_value(oh, &member.name)?
                    .to_u64()
                    .map(|x| x as i64)
            }
            ExprKind::Paren(inner) => self.eval_scalar_self(inner),
            // §11.4: an index computed from such names (`q[n-1]`).
            ExprKind::Unary { op, operand } => {
                let v = self.eval_scalar_self(operand)?;
                match op {
                    UnaryOp::Plus => Some(v),
                    UnaryOp::Minus => Some(v.wrapping_neg()),
                    UnaryOp::BitNot => Some(!v),
                    _ => None,
                }
            }
            ExprKind::Binary { op, left, right } => {
                let (l, r) = (self.eval_scalar_self(left)?, self.eval_scalar_self(right)?);
                match op {
                    BinaryOp::Add => Some(l.wrapping_add(r)),
                    BinaryOp::Sub => Some(l.wrapping_sub(r)),
                    BinaryOp::Mul => Some(l.wrapping_mul(r)),
                    BinaryOp::Div if r != 0 => Some(l.wrapping_div(r)),
                    BinaryOp::Mod if r != 0 => Some(l.wrapping_rem(r)),
                    BinaryOp::BitAnd => Some(l & r),
                    BinaryOp::BitOr => Some(l | r),
                    BinaryOp::BitXor => Some(l ^ r),
                    BinaryOp::ShiftLeft | BinaryOp::ArithShiftLeft if (0..64).contains(&r) => {
                        Some(l << r)
                    }
                    BinaryOp::ShiftRight if (0..64).contains(&r) => Some(((l as u64) >> r) as i64),
                    BinaryOp::ArithShiftRight if (0..64).contains(&r) => Some(l >> r),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The value of a bare name in a `&self` context, resolved the way the
    /// running scope sees it: a local of the innermost frame, else — inside a
    /// class method — a property of `this` or a static property of the class
    /// (§8.11, a class member hides a module-scope name), else a signal or
    /// variable. Without the class tier an index naming a property
    /// (`dst[j] = src[j]` with `j` a property, `@(posedge vifs[idx].clk)`)
    /// read nothing, so the virtual-interface element it selected resolved
    /// to no instance.
    fn scalar_name_value_self(&self, name: &str) -> Option<Value> {
        if let Some(v) = self.local_stack.last().and_then(|l| l.get(name)) {
            return Some(v.clone());
        }
        if let Some(th) = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0)
            && let Some(inst) = self.heap.get(th).and_then(|o| o.as_ref())
        {
            let key = self.shadowed_prop_key(name, false);
            if let Some(v) = inst.read_prop(key.as_deref().unwrap_or(name)) {
                return Some(v.clone());
            }
        }
        if let Some(ctx) = self.class_context_stack.last().and_then(|c| c.as_deref())
            && let Some(key) = self.static_prop_key(ctx, name)
        {
            if let Some(v) = self.class_statics.get(&key) {
                return Some(v.clone());
            }
            // A static cell is materialized on its first `&mut` access; until
            // then it holds its declaration's constant initializer (§8.9).
            let head = key
                .strip_suffix(name)
                .and_then(|k| k.strip_suffix("::"))
                .unwrap_or(&key);
            let seed = self
                .module
                .classes
                .get(head.split('#').next().unwrap_or(head))
                .and_then(|cd| match cd.property_inits.get(name) {
                    Some(init) => super::elaborate::const_eval_i64_with_params(init, None)
                        .map(|v| Value::from_u64(v as u64, 64)),
                    None => cd.properties.get(name).map(|sig| sig.value.to_value()),
                });
            if seed.is_some() {
                return seed;
            }
        }
        self.get_signal_value_by_name(name)
    }

    /// §8.9: whether `member`, looked up from class `cn` up its chain, is a
    /// static property. The nearest declaration wins, so an instance
    /// property of a derived class hides a same-named static of its base.
    pub(super) fn member_is_static_prop(&self, cn: &str, member: &str) -> bool {
        if !self.class_member_names().statics.contains(member) {
            return false;
        }
        let mut cur: Option<&str> = Some(cn);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            let Some(cd) = self.module.classes.get(c) else {
                return false;
            };
            if cd.static_properties.contains(member) {
                return true;
            }
            if cd.properties.contains_key(member) || guard > 64 {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// The `#(...)` specialization signature of class `class_name` given
    /// its declared arguments (none: the default specialization), keyed the
    /// way an object constructed with those arguments keys its statics.
    /// None for a class without parameters or arguments it cannot spell.
    pub(super) fn spec_sig_for_args(
        &self,
        class_name: &str,
        type_args: Option<&[Expression]>,
    ) -> Option<String> {
        self.spec_sig_for_args_of(None, class_name, type_args)
    }

    /// `spec_sig_for_args` for a declaration made in the class of object
    /// `owner` (see `concrete_spec_frags_of`).
    pub(super) fn spec_sig_for_args_of(
        &self,
        owner: Option<usize>,
        class_name: &str,
        type_args: Option<&[Expression]>,
    ) -> Option<String> {
        if !self.class_is_parameterized(class_name) {
            return None;
        }
        let raw_sig = match type_args {
            Some(ta) if !ta.is_empty() => {
                // A bare parameter name stays a name here, for
                // `concrete_spec_frags_of` to bind in its own scope.
                let params = self.scope_params(owner);
                let frags: Vec<String> = ta
                    .iter()
                    .filter_map(|e| match &e.kind {
                        ExprKind::Ident(h)
                            if h.path.len() == 1
                                && params.iter().any(|(n, _)| *n == h.path[0].name.name) =>
                        {
                            Some(h.path[0].name.name.clone())
                        }
                        _ => self.expr_to_spec_fragment(e),
                    })
                    .collect();
                if frags.len() != ta.len() {
                    return None;
                }
                self.concrete_spec_frags_of(owner, frags)?.join(",")
            }
            _ => String::new(),
        };
        let sig = self.canonicalize_spec_sig(class_name, &raw_sig);
        let effective = if sig.is_empty() {
            self.module
                .classes
                .get(class_name)
                .map(|cd| {
                    cd.type_param_defaults
                        .iter()
                        .map(|(_, d)| d.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default()
        } else {
            sig
        };
        (!effective.is_empty()).then_some(effective)
    }

    /// Record a class-typed formal's declared `#(...)` arguments, as a local
    /// declaration records its own (§8.25: they name its specialization).
    pub(super) fn note_formal_type_args(&mut self, name: &str, type_args: &[Expression]) {
        if !type_args.is_empty() {
            class_metadata!(
                self.var_type_args,
                insert(name.to_string(), type_args.to_vec())
            );
        } else if !self.var_type_args.is_empty() {
            class_metadata!(self.var_type_args, remove(name));
        }
    }

    /// The `#(...)` arguments variable `var` was declared with: a procedural
    /// local or formal of the running frame, a module-scope variable, or a
    /// property of `this`.
    pub(super) fn declared_type_args(
        &self,
        var: &str,
        resolved: Option<&str>,
    ) -> Option<Vec<Expression>> {
        let in_frame = self.local_stack.last().is_some_and(|f| f.contains_key(var));
        if in_frame {
            if let Some(ta) = self.var_type_args.get(var) {
                return Some(ta.clone());
            }
        }
        if let Some(ta) = self.this_property_type_args(var) {
            return Some(ta);
        }
        if let Some(ta) = resolved.and_then(|r| self.module.class_type_args.get(r)) {
            return Some(ta.clone());
        }
        if let Some(ta) = self.module.class_type_args.get(var) {
            return Some(ta.clone());
        }
        // The arguments of a module variable declared through a typedef are
        // the typedef's; the ones below are another scope's local's.
        if self
            .module_var_type_name(var, resolved.unwrap_or(var))
            .is_some_and(|t| !self.module.classes.contains_key(t))
        {
            return None;
        }
        self.var_type_args.get(var).cloned()
    }

    /// The type name the module-level variable `var`, resolved to `resolved`,
    /// is declared with. None when `var` names a local or formal of the
    /// running subroutine or a property of its class, which hide a module
    /// variable of that name (§8.10, §23.9).
    fn module_var_type_name(&self, var: &str, resolved: &str) -> Option<&String> {
        let hidden = self.frame_scalar_shadows(var)
            || !self.method_local_base.is_empty() && self.method_local_shadows(var)
            || self.local_class_type_of(var).is_some()
            || self.local_typedef_type_of(var).is_some()
            || matches!(self.class_context_stack.last(), Some(Some(cls))
                if self.prop_owners(cls).contains_key(var));
        if hidden {
            return None;
        }
        self.signal_name_to_id
            .get(resolved)
            .or_else(|| self.signal_name_to_id.get(var))
            .and_then(|id| self.signal_type_names.get(id))
    }

    /// The class variable `var` is declared with, and the specialization
    /// that declaration names (§8.25), or None for a class without
    /// parameters. The specialization is spelled `(class, canonical sig)`.
    pub(super) fn declared_class_own_spec(
        &self,
        var: &str,
        resolved: Option<&str>,
    ) -> Option<(String, Option<(String, String)>)> {
        if let Some((b, spec, _)) = self.this_property_decl(var) {
            return Some((b, spec));
        }
        let c = match self.class_of_var(var).or_else(|| {
            resolved
                .filter(|r| *r != var)
                .and_then(|r| self.class_of_var(r))
        }) {
            Some(c) => c,
            None => {
                // A variable declared through a typedef of a specialization.
                let t = self.var_class_types.get(var).cloned().or_else(|| {
                    self.module_var_type_name(var, resolved.unwrap_or(var))
                        .cloned()
                })?;
                let (b, sig) = self.resolve_typedef_spec(&t)?;
                if !self.module.classes.contains_key(&b) {
                    return None;
                }
                let spec = self
                    .concrete_spec_sig(&sig)
                    .map(|s| (b.clone(), self.canonicalize_spec_sig(&b, &s)));
                return Some((b, spec));
            }
        };
        let (base, args) = Self::strip_class_specialization(&c);
        if !self.module.classes.contains_key(&base) {
            return None;
        }
        let sig = match args {
            Some(a) => self
                .concrete_spec_sig(&a)
                .map(|a| self.canonicalize_spec_sig(&base, &a)),
            None => {
                let ta = self.declared_type_args(var, resolved);
                if let Some(ta) = ta.as_deref().filter(|a| !a.is_empty()) {
                    self.spec_sig_for_args(&base, Some(ta))
                } else {
                    let typedef_sig = self
                        .local_typedef_type_of(var)
                        .or_else(|| {
                            self.module_var_type_name(var, resolved.unwrap_or(var))
                                .cloned()
                        })
                        .or_else(|| self.var_typedef_types.get(var).cloned())
                        .and_then(|t| self.resolve_typedef_spec(&t))
                        .filter(|(b, _)| b == &base)
                        .and_then(|(b, sig)| {
                            self.concrete_spec_sig(&sig)
                                .map(|s| self.canonicalize_spec_sig(&b, &s))
                        });
                    typedef_sig.or_else(|| self.spec_sig_for_args(&base, None))
                }
            }
        };
        let spec = sig.map(|s| (base.clone(), s));
        Some((base, spec))
    }

    /// A declared specialization's argument fragments with every parameter
    /// of the running class context (`this_type`, `C#(T)` inside `C`)
    /// replaced by its binding there. None when one cannot be resolved: the
    /// spelling then names no concrete specialization.
    pub(super) fn concrete_spec_frags(&self, frags: Vec<String>) -> Option<Vec<String>> {
        self.concrete_spec_frags_of(None, frags)
    }

    /// `concrete_spec_frags` for a declaration made in the class of object
    /// `owner` (a property's type): its parameters resolve through that
    /// object's bindings, or the running context's when it is `this`.
    pub(super) fn concrete_spec_frags_of(
        &self,
        owner: Option<usize>,
        frags: Vec<String>,
    ) -> Option<Vec<String>> {
        let this_h = self.this_stack.last().copied().flatten();
        let foreign = owner.filter(|o| Some(*o) != this_h);
        let params = self.scope_params(owner);
        frags
            .into_iter()
            .map(|f| {
                let t = f.trim();
                match params.iter().find(|(n, _)| *n == t) {
                    Some((_, true)) => match foreign {
                        Some(o) => self
                            .heap
                            .get(o)
                            .and_then(|i| i.as_ref())
                            .and_then(|i| i.type_bindings().get(t).cloned()),
                        None => self.resolve_type_param_binding(t),
                    },
                    Some((_, false)) => {
                        // A value parameter: the object's own value, held
                        // as a property of it.
                        let o = foreign.or(this_h)?;
                        let v = self.heap.get(o)?.as_ref()?.read_prop(t)?;
                        (!v.is_real && v.to_u64().is_some())
                            .then(|| v.to_u64().unwrap().to_string())
                    }
                    // §25.9: a virtual-interface argument names the parameters
                    // inside its own `#(...)` (`db#(virtual my_if#(T)) h;`).
                    None => match self.parse_vif_frag(t) {
                        Some((iname, args, modport)) => {
                            let args = self.concrete_spec_frags_of(owner, args)?;
                            Some(self.canonical_vif_frag(&iname, args, modport))
                        }
                        None => Some(f),
                    },
                }
            })
            .collect()
    }

    /// The parameters (name, is-type) in scope of a declaration made in the
    /// class of object `owner`, or in the running class context.
    pub(super) fn scope_params(&self, owner: Option<usize>) -> Vec<(String, bool)> {
        let this_h = self.this_stack.last().copied().flatten();
        let scope: Option<String> = match owner.filter(|o| Some(*o) != this_h) {
            Some(o) => self
                .heap
                .get(o)
                .and_then(|i| i.as_ref())
                .map(|i| i.class_name.to_string()),
            None => self.class_context_stack.last().cloned().flatten(),
        };
        let mut params: Vec<(String, bool)> = Vec::new();
        let mut cur: Option<&str> = scope.as_deref();
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            let Some(cd) = self.module.classes.get(c) else {
                break;
            };
            params.extend(cd.type_param_names.iter().map(|n| (n.clone(), true)));
            params.extend(cd.param_defaults.iter().map(|(n, _)| (n.clone(), false)));
            if guard > 64 {
                break;
            }
            cur = cd.extends.as_deref();
        }
        params
    }

    /// `concrete_spec_frags` over a comma-joined signature.
    pub(super) fn concrete_spec_sig(&self, sig: &str) -> Option<String> {
        let frags: Vec<String> = Self::split_spec_args(sig)
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        Some(self.concrete_spec_frags(frags)?.join(","))
    }

    /// `declared_class_own_spec`, where a class without parameters of its
    /// own that extends a specialization takes its inherited statics from
    /// that one: what a static member reached through `var` refers to.
    pub(super) fn declared_class_spec(
        &self,
        var: &str,
        resolved: Option<&str>,
    ) -> Option<(String, Option<(String, String)>)> {
        let (base, spec) = self.declared_class_own_spec(var, resolved)?;
        let spec = spec.or_else(|| self.inherited_param_spec(&base));
        Some((base, spec))
    }

    /// §8.25: the declared type of a `$cast` destination, spelled
    /// `Class#(sig)` when the class has parameters, for a variable declared
    /// anywhere: a local, a formal, a module-scope variable, a class property
    /// (`obj.p`, `this.p`, bare `p` in a method) or through a typedef. An
    /// unspecialized declaration names the default specialization, except
    /// inside the class's own declaration, where it is left unspecialized.
    /// None when the destination is not a recognized class variable.
    pub(super) fn cast_dest_declared_type(&self, dest: &Expression) -> Option<String> {
        let spelled =
            |sim: &Self, base: String, spec: Option<(String, String)>, explicit: bool| match spec {
                Some((_, sig)) if explicit || !sim.inside_class_decl_of(&base) => {
                    format!("{base}#({sig})")
                }
                _ => base,
            };
        let r = (|| {
        match &dest.kind {
            ExprKind::Ident(hh) if hh.path.len() == 1 => {
                let n = &hh.path[0].name.name;
                let dt = self.class_of_var(n);
                // A class without parameters, a type parameter or an
                // already-specialized spelling keeps the caller's handling.
                if let Some(c) = &dt {
                    if c.contains('#')
                        || !self.module.classes.contains_key(c)
                        || !self.class_is_parameterized(c)
                    {
                        return dt;
                    }
                }
                if let Some((b, spec, explicit)) = self.this_property_decl(n) {
                    return Some(spelled(self, b, spec, explicit));
                }
                let resolved = self.resolve_hier_name(hh);
                // §8.25.1: the declaration spelled a class-scope typedef of a
                // specialization (`Cn #(Leaf, 2)::self2_t v;`, `Fixed3::self_t
                // v;`). The elaborator's rewrite resolves the typedef but the
                // recorded class/arguments can lose the LEVEL the qualifier
                // named — a typedef of a typedef, a named-argument spelling,
                // or one inherited from the class a subclass extends — and
                // the destination then fell back to the origin's declared
                // DEFAULTS, rejecting a cast of exactly that specialization
                // (C-143, C-144, C-148). The declared type keeps the level
                // when the rewrite declines; recover it from the
                // ELABORATION-time copy, which no procedural local's
                // same-named recording can have overwritten. A local in any
                // open frame still wins first: its own declared type is the
                // destination then, and the flat recordings cover it.
                if self.local_stack.iter().all(|f| !f.contains_key(n.as_str())) {
                    let decl_dt = self
                        .module_var_decl_types_elab
                        .get(resolved.as_ref())
                        .or_else(|| self.module_var_decl_types_elab.get(n.as_str()));
                    if let Some((b, sig)) = decl_dt.and_then(|d| {
                        self.decl_type_qualifier_spec(d)
                            .or_else(|| self.decl_type_substituted_spec(d))
                    }) {
                        let sig = self.canonicalize_spec_sig(&b, &sig);
                        return Some(format!("{b}#({sig})"));
                    }
                }
                // A typedef of a specialization names its arguments too.
                let through_typedef = self
                    .module_var_type_name(n, n)
                    .is_some_and(|t| dt.as_ref() != Some(t));
                let explicit = self
                    .declared_type_args(n, Some(resolved.as_ref()))
                    .is_some()
                    || dt.is_none()
                    || through_typedef;
                match self.declared_class_own_spec(n, Some(resolved.as_ref())) {
                    Some((base, spec)) => Some(spelled(self, base, spec, explicit)),
                    None => dt,
                }
            }
            ExprKind::Ident(hh) if hh.path.len() == 2 && hh.path[0].selects.is_empty() => {
                let h = self.eval_ident_handle(&hh.path[0].name.name)?;
                self.cast_dest_property_type(h, &hh.path[1].name.name)
                    .map(|(b, spec, explicit)| spelled(self, b, spec, explicit))
            }
            // A DEEPER flattened path (`sq.p_sequencer.r0` parses as
            // Ident([sq, p_sequencer, r0])): walk every prefix segment to an
            // object handle, then resolve the leaf property like the 2-segment
            // arm. Without this such a dest resolved to nothing and the $cast
            // was permissive (§8.22).
            ExprKind::Ident(hh)
                if hh.path.len() > 2 && hh.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let mut handle: Option<usize> = None;
                for (i, seg) in hh.path[..hh.path.len() - 1].iter().enumerate() {
                    let name = &seg.name.name;
                    if i == 0 {
                        handle = self
                            .eval_ident_handle(name)
                            .map(|h| h as usize)
                            .filter(|&h| h != 0 && h < self.heap.len())
                            .or_else(|| {
                                self.local_stack
                                    .last()
                                    .and_then(|m| m.get(name.as_str()))
                                    .and_then(|v| v.to_u64())
                                    .map(|h| h as usize)
                                    .filter(|&h| h != 0 && h < self.heap.len())
                            });
                    } else if let Some(h) = handle {
                        handle = self
                            .heap
                            .get(h)
                            .and_then(|o| o.as_ref())
                            .and_then(|inst| inst.read_prop(name.as_str()))
                            .and_then(|v| v.to_u64())
                            .map(|h| h as usize)
                            .filter(|&h| h != 0 && h < self.heap.len());
                    }
                    if handle.is_none() {
                        return None;
                    }
                }
                let h = handle?;
                self.cast_dest_property_type(h, &hh.path.last().unwrap().name.name)
                    .map(|(b, spec, explicit)| spelled(self, b, spec, explicit))
            }
            ExprKind::MemberAccess(bx_member_access14) => {let (base, member) = (&bx_member_access14.expr, &bx_member_access14.member);
                let h = self.eval_handle_expr(base)?;
                self.cast_dest_property_type(h, &member.name)
                    .map(|(b, spec, explicit)| spelled(self, b, spec, explicit))
            }
            _ => None,
        }})();
        r
    }

    /// §8.25.1: the specialization LEVEL a variable's declared type names, as
    /// `(origin, sig)`. Two spellings:
    ///
    /// * a class-scope qualifier (`Cn #(Leaf, 2)::self2_t`, `Fixed3::self_t`):
    ///   the qualifier's own `#(...)` arguments name the level directly, and
    ///   a plain class qualifier names the level its `extends` clause binds
    ///   (a subclass inherits the typedefs of the specialization it
    ///   extends), which `typedef_qualifier_spec` walks;
    /// * the elaborator's rewritten form (`Cn #(Leaf, 2)` with the
    ///   qualifier's arguments substituted into the class reference): the
    ///   arguments resolve directly.
    ///
    /// None for a type without either shape.
    fn decl_type_qualifier_spec(
        &self,
        dt: &crate::ast::types::DataType,
    ) -> Option<(String, String)> {
        let crate::ast::types::DataType::TypeReference { name, .. } = dt else {
            return None;
        };
        if !name.scopes.is_empty() {
            let mut qualified = String::new();
            for scope in &name.scopes {
                if !qualified.is_empty() {
                    qualified.push_str("::");
                }
                qualified.push_str(&scope.name.name);
                if !scope.type_args.is_empty() {
                    let frags: Vec<String> = scope
                        .type_args
                        .iter()
                        .map(|a| self.expr_to_spec_fragment(a))
                        .collect::<Option<Vec<_>>>()?;
                    qualified.push_str(&format!("#({})", frags.join(",")));
                }
            }
            let spelled = format!("{qualified}::{}", name.name.name);
            return self.typedef_qualifier_spec(&spelled);
        }
        None
    }

    /// §8.25: the specialization a variable's declared type names in the
    /// elaborator's REWRITTEN form — the class reference with the
    /// specialization's arguments substituted in (`Cn #(Leaf, 2)` after
    /// resolving `Cn #(Leaf, 2)::self2_t`). The flat argument recordings can
    /// miss the rewrite (a typedef of a typedef, a named-argument spelling),
    /// so read the level off the declared type itself. None for any other
    /// shape. Only sound on the elaboration-time copy of the declared types:
    /// a procedural local's recording has this shape too.
    fn decl_type_substituted_spec(
        &self,
        dt: &crate::ast::types::DataType,
    ) -> Option<(String, String)> {
        let crate::ast::types::DataType::TypeReference {
            name, type_args, ..
        } = dt
        else {
            return None;
        };
        if !name.scopes.is_empty() || type_args.is_empty() {
            return None;
        }
        let base = name.name.name.rsplit("::").next()?.to_string();
        if !self.module.classes.contains_key(&base) {
            return None;
        }
        let raw = type_args
            .iter()
            .map(|a| self.expr_to_spec_fragment(a))
            .collect::<Option<Vec<_>>>()?
            .join(",");
        let sig = self
            .concrete_spec_sig(&raw)
            .map(|s| self.canonicalize_spec_sig(&base, &s))?;
        (!sig.is_empty()).then_some((base, sig))
    }

    /// The declared class, specialization and whether it was spelled out,
    /// of property `prop` of the object `handle`.
    pub(super) fn cast_dest_property_type(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<(String, Option<(String, String)>, bool)> {
        let inst = self.heap.get(handle)?.as_ref()?;
        let mut cur = Some(inst.class_name.as_str());
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            let cd = self.module.classes.get(cn)?;
            if let Some(sig) = cd.properties.get(prop) {
                let tn = sig.type_name.as_deref()?;
                // A typedef local to the owner's class (`this_type`) names
                // the owner's own specialization: bind its arguments there.
                if let Some(DataType::TypeReference {
                    name, type_args, ..
                }) = self.class_local_typedef(&inst.class_name, tn)
                {
                    let b = name.name.name.as_str();
                    if self.module.classes.contains_key(b) {
                        let spec = self
                            .spec_sig_for_args_of(Some(handle), b, Some(type_args.as_slice()))
                            .map(|s| (b.to_string(), s));
                        return Some((b.to_string(), spec, true));
                    }
                }
                if self.module.classes.contains_key(tn) {
                    let ta = cd.property_type_args.get(prop);
                    let spec = self
                        .spec_sig_for_args_of(Some(handle), tn, ta.map(|v| v.as_slice()))
                        .map(|s| (tn.to_string(), s));
                    return Some((tn.to_string(), spec, ta.is_some_and(|v| !v.is_empty())));
                }
                // The property's declared type is a TYPE PARAMETER of the
                // owning class (`RSP r0;` in `sqr_t#(type REQ, type RSP=REQ)`;
                // the `uvm_declare_p_sequencer`-style member's sibling). A
                // $cast INTO such a member must compare the source against
                // the parameter's CONCRETE binding on this instance —
                // without this the dest type stayed unresolved and the cast
                // was permissive, letting a wrong class slip through (§8.22).
                if cd.type_param_names.iter().any(|n| n == tn) {
                    if let Some(b) = inst.type_bindings().get(tn).cloned() {
                        if let Some((base, sig)) = self.extract_spec_from_string(&b) {
                            if self.module.classes.contains_key(&base) {
                                let b0 = base.clone();
                                return Some((base, Some((b0, sig)), true));
                            }
                        } else if self.module.classes.contains_key(&b) {
                            return Some((b, None, false));
                        }
                    }
                }
                let (b, s) = self.resolve_typedef_spec(tn)?;
                if !self.module.classes.contains_key(&b) {
                    return None;
                }
                let frags: Vec<String> = Self::split_spec_args(&s)
                    .into_iter()
                    .map(|a| a.trim().to_string())
                    .collect();
                let spec = self
                    .concrete_spec_frags_of(Some(handle), frags)
                    .map(|f| (b.clone(), self.canonicalize_spec_sig(&b, &f.join(","))));
                return Some((b, spec, true));
            }
            if guard > 64 {
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// The target of typedef `tn` declared in class `cn` or an ancestor.
    pub(super) fn class_local_typedef(&self, cn: &str, tn: &str) -> Option<&DataType> {
        self.class_local_typedef_decl(cn, tn).map(|(_, dt)| dt)
    }

    pub(super) fn class_local_typedef_decl(&self, cn: &str, tn: &str) -> Option<(&str, &DataType)> {
        let mut cur: Option<&str> = Some(cn);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            let cd = self.module.classes.get(c)?;
            if let Some(dt) = cd.typedef_targets.get(tn) {
                return Some((&cd.name, dt));
            }
            if guard > 64 {
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// `cast_dest_property_type` for a bare name inside a method that is a
    /// property of `this` and not a local or formal of the running frame.
    pub(super) fn this_property_decl(
        &self,
        var: &str,
    ) -> Option<(String, Option<(String, String)>, bool)> {
        let h = self.this_stack.last().copied().flatten()?;
        if self.local_stack.last().is_some_and(|f| f.contains_key(var)) {
            return None;
        }
        self.cast_dest_property_type(h, var)
    }

    /// Whether the running code is inside the declaration of class `base`
    /// or of a class derived from it, where the bare class name need not
    /// mean its default specialization.
    pub(super) fn inside_class_decl_of(&self, base: &str) -> bool {
        match self.class_context_stack.last() {
            Some(Some(ctx)) => self.class_is_a(ctx, base),
            _ => false,
        }
    }

    /// Whether the nearest declaration of `member` from class `cn` up is a
    /// class constant (a `localparam` or `parameter` in the class body).
    pub(super) fn nearest_decl_is_constant(&self, cn: &str, member: &str) -> bool {
        let mut cur: Option<&str> = Some(cn);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            let Some(cd) = self.module.classes.get(c) else {
                return false;
            };
            if cd.param_defaults.iter().any(|(p, _)| p == member) {
                return true;
            }
            if cd.properties.contains_key(member)
                || cd.static_properties.contains(member)
                || guard > 64
            {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// The nearest class from `cn` up that declares `member` as an INSTANCE
    /// property, passing over static and constant declarations.
    pub(super) fn nearest_instance_declarer(&self, cn: &str, member: &str) -> Option<String> {
        let mut cur: Option<&str> = Some(cn);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            let cd = self.module.classes.get(c)?;
            if guard > 64 {
                return None;
            }
            if cd.properties.contains_key(member)
                && !cd.static_properties.contains(member)
                && !cd.param_defaults.iter().any(|(p, _)| p == member)
            {
                return Some(c.to_string());
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// The class whose method is executing: the scope `this`, `super` and a
    /// bare member name resolve in (§8.14, §8.15, §8.23).
    pub(super) fn lexical_class(&self) -> Option<String> {
        self.class_context_stack.last().cloned().flatten()
    }

    /// §8.14/§8.23: the class a class-handle expression is DECLARED as, the
    /// scope its members resolve in, whatever class the object is: `this` is
    /// the class of the running method, `super` its base, and a variable, a
    /// property, a collection element or a member chain has its declared
    /// type. None when no declaration is at hand (a function result, a name
    /// whose type is not recorded); callers then keep the object's class.
    pub(super) fn ref_view_class(&self, e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::This => self.lexical_class(),
            ExprKind::Ident(h) if h.root.is_none() && !h.path.is_empty() => {
                self.path_view_class(&h.path)
            }
            // An element of a collection of handles has the collection's
            // declared element class, which is what the walk records for it.
            ExprKind::Index { expr, .. } => self.ref_view_class(expr),
            ExprKind::MemberAccess(bx_member_access15) => {let (expr, member) = (&bx_member_access15.expr, &bx_member_access15.member);
                let c = self.ref_view_class(expr)?;
                self.prop_class_type_from_class(&c, &member.name, None)
            }
            ExprKind::Paren(inner) => self.ref_view_class(inner),
            _ => None,
        }
    }

    /// `ref_view_class` of a flattened handle path (`this.child`, `q[0]`,
    /// `Box::slot.child`): the head's declared class, then each segment's
    /// declared property type.
    pub(super) fn path_view_class(&self, path: &[HierPathSegment]) -> Option<String> {
        let head = path.first()?.name.name.as_str();
        let mut rest = &path[1..];
        let mut cls = match head {
            "this" => self.lexical_class()?,
            "super" => {
                let ctx = self.lexical_class()?;
                self.module.classes.get(&ctx)?.extends.clone()?
            }
            _ if !rest.is_empty() && path[0].selects.is_empty() && self.class_scope_head(head) => {
                // `Class::static_prop...`: the class itself, through a
                // typedef of a specialization as well.
                let c = self
                    .resolve_typeref_class_name_str(head)
                    .filter(|c| self.module.classes.contains_key(c))
                    .unwrap_or_else(|| head.to_string());
                let c = self.class_origin(&c).to_string();
                let first = &rest[0].name.name;
                rest = &rest[1..];
                self.prop_class_type_from_class(&c, first, None)?
            }
            _ => self.var_view_class(head)?,
        };
        for seg in rest {
            cls = self.prop_class_type_from_class(&cls, &seg.name.name, None)?;
        }
        Some(cls)
    }

    /// The object a `Class::static_handle.member...` path (a flattened
    /// identifier, `Box::slot` or `Box::slot.next`) reaches: the static cell's
    /// handle, then each member's.
    pub(super) fn static_head_handle(&self, e: &Expression) -> Option<usize> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() < 2 || h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let head = h.path[0].name.name.as_str();
        if !self.class_scope_head(head) {
            return None;
        }
        let cls = self
            .resolve_typeref_class_name_str(head)
            .filter(|c| self.module.classes.contains_key(c))
            .unwrap_or_else(|| head.to_string());
        let key = self.static_prop_key(&cls, &h.path[1].name.name)?;
        let mut cur = self.class_statics.get(&key)?.to_u64()? as usize;
        for seg in &h.path[2..] {
            if cur == 0 {
                return None;
            }
            cur = self.member_handle(cur, &seg.name.name)?;
        }
        Some(cur)
    }

    /// §8.23: whether the path `h` is `C::...` for a class `C`, whatever
    /// variable has the name `C`.
    pub(super) fn starts_with_class(&self, h: &HierarchicalIdentifier) -> bool {
        h.path.get(1).is_some_and(|s| s.scoped)
            && self.module.classes.contains_key(&h.path[0].name.name)
    }

    /// Does `head` name a class (or a typedef of one) rather than a variable,
    /// as the head of `head::member`?
    fn class_scope_head(&self, head: &str) -> bool {
        if self
            .local_stack
            .last()
            .is_some_and(|m| m.contains_key(head))
        {
            return false;
        }
        self.module.classes.contains_key(head)
            || self
                .resolve_typeref_class_name_str(head)
                .is_some_and(|c| self.module.classes.contains_key(&c))
                && !self.signal_name_to_id.contains_key(head)
    }

    /// The declared class of a handle VARIABLE `name` (a local, a module
    /// variable, a formal or a property of the running method's class),
    /// collection variables giving their element class.
    pub(super) fn var_view_class(&self, name: &str) -> Option<String> {
        if let Some(ctx) = self.lexical_class() {
            let local = self
                .local_stack
                .last()
                .is_some_and(|m| m.contains_key(name));
            if !local && let Some(c) = self.prop_class_type_from_class(&ctx, name, None) {
                return Some(c);
            }
        }
        let c = self
            .class_of_var(name)
            .or_else(|| self.elem_class_of_arr(name))
            .or_else(|| self.declared_collection_elem_class(name))?;
        let base = c.split('#').next().unwrap_or(&c);
        // A package-qualified declaration (`pkg::base_c h`) names the class
        // by its own key.
        let leaf = base.rsplit("::").next().unwrap_or(base);
        [leaf, base]
            .into_iter()
            .find(|c| self.module.classes.contains_key(*c))
            .map(str::to_string)
    }

    /// §8.9: the class and specialization whose static `member` an object
    /// reference names. The reference's declared type decides (`var`, when
    /// the reference is a variable), so a static is reachable through a null
    /// handle; a live object of an unrelated recorded type, or an object
    /// reached through a chain, uses the object's own class. None when
    /// `member` is not a static property of that class.
    pub(super) fn static_member_target(
        &self,
        handle: usize,
        var: Option<&str>,
        resolved: Option<&str>,
        member: &str,
    ) -> Option<(String, Option<(String, String)>)> {
        if !self.class_member_names().statics.contains(member) {
            return None;
        }
        let live = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .filter(|_| handle != 0);
        // §8.9/§8.14: `this.s` names what the running method's class sees.
        // That differs from the object's class only when a derived class
        // hides a static of the method's class with an instance property.
        let decl = if var == Some("this") {
            live.and_then(|inst| {
                let ctx = self.lexical_class()?;
                (!self.member_is_static_prop(&inst.class_name, member)
                    && self.member_is_static_prop(&ctx, member))
                .then(|| {
                    let spec = self.inherited_param_spec(&ctx);
                    (ctx, spec)
                })
            })
        } else {
            var.and_then(|v| self.declared_class_spec(v, resolved))
        };
        let (cn, spec) = match (live, decl) {
            (Some(inst), Some((dc, dspec))) if self.class_is_a(&inst.class_name, &dc) => {
                // The object knows its specialization; the declaration's
                // spelling may still name type parameters (`this_type h;`).
                let from_obj = match inst.spec() {
                    Some((b, sig)) if *b == dc => Some((b.clone(), sig.clone())),
                    Some((b, sig)) => self
                        .ancestor_spec(b, sig, &dc)
                        .map(|a| (dc.clone(), self.canonicalize_spec_sig(&dc, &a))),
                    None => None,
                };
                let spec = from_obj.or(dspec);
                // The object's own entry for the declared class: a class
                // whose base is a type parameter has one per specialization
                // (`wrap_c<derived_c>`), each with its own base chain.
                let entry = self.chain_entry_of(&inst.class_name, &dc).unwrap_or(dc);
                (entry, spec)
            }
            (Some(inst), _) => (inst.class_name.to_string(), inst.spec().cloned()),
            (None, Some((dc, spec))) => {
                // A class whose base is a type parameter: the declared
                // specialization's own entry carries its base chain.
                let entry = match &spec {
                    Some((_, sig)) if self.is_dep_class(&dc) => {
                        let args: Vec<String> = Self::split_spec_args(sig)
                            .into_iter()
                            .map(|a| a.trim().to_string())
                            .collect();
                        let e = self.spec_class_name(&dc, &args);
                        if self.module.classes.contains_key(&e) {
                            e
                        } else {
                            dc
                        }
                    }
                    _ => dc,
                };
                (entry, spec)
            }
            (None, None) => return None,
        };
        self.member_is_static_prop(&cn, member)
            .then_some((cn, spec))
    }

    /// The nearest class entry on `start`'s chain made from class `origin`.
    pub(super) fn chain_entry_of(&self, start: &str, origin: &str) -> Option<String> {
        let mut cur: Option<&str> = Some(start);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            if self.class_origin(c) == origin {
                return Some(c.to_string());
            }
            cur = self
                .module
                .classes
                .get(c)
                .and_then(|cd| cd.extends.as_deref());
        }
        None
    }

    /// §8.9: read static property `member` through an object reference (see
    /// `static_member_target`).
    pub(super) fn static_read_via_handle(
        &mut self,
        handle: usize,
        var: Option<&str>,
        resolved: Option<&str>,
        member: &str,
    ) -> Option<Value> {
        let (cn, spec) = self.static_member_target(handle, var, resolved, member)?;
        self.static_read_in(&cn, spec, member)
    }

    /// Read static `member` of class `cn` in specialization `spec`.
    pub(super) fn static_read_in(
        &mut self,
        cn: &str,
        spec: Option<(String, String)>,
        member: &str,
    ) -> Option<Value> {
        let saved = spec.map(|s| std::mem::replace(&mut self.current_spec, Some(s)));
        let v = self.class_static_get(cn, member);
        if let Some(s) = saved {
            self.current_spec = s;
        }
        v
    }

    /// §8.9, §7.2.1: a member of a class STATIC property whose declared type
    /// is a PACKED struct — `Cls::sp.m`, `h.sp.m` through a handle of the
    /// class, or `sp.m` inside the class, at any member depth, in either parse
    /// shape (a flat dotted identifier, or the `MemberAccess` chain inside a
    /// subroutine body). The whole property resolves through
    /// `class_static_get`; the member slices that shared cell by the packed
    /// layout. Without this the reference fell through every read arm and
    /// returned a 32-bit 0 while the whole-property read was correct.
    /// Unpacked-struct statics keep their holder-object storage
    /// (`static_struct_names`) and are not claimed here.
    pub(super) fn static_packed_member_value(&mut self, e: &Expression) -> Option<Value> {
        // Cheap gate: some name before the last must be a static property
        // that can be a struct (`static_struct_props`).
        if self.static_struct_props.is_empty() {
            return None;
        }
        let statics = &self.static_struct_props;
        let candidate = match &e.kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                h.path.iter().all(|s| s.selects.is_empty())
                    && h.path[..h.path.len() - 1]
                        .iter()
                        .any(|s| statics.contains(s.name.name.as_str()))
            }
            ExprKind::MemberAccess(bx_member_access16) => {let expr = &bx_member_access16.expr;
                let mut cur: &Expression = expr;
                let mut hit = false;
                loop {
                    match &cur.kind {
                        ExprKind::MemberAccess(bx_member_access17) => {let (expr, member) = (&bx_member_access17.expr, &bx_member_access17.member);
                            hit |= statics.contains(member.name.as_str());
                            cur = expr;
                        }
                        ExprKind::Ident(h) if h.root.is_none() => {
                            break hit
                                || (h.path.iter().all(|s| s.selects.is_empty())
                                    && h.path
                                        .iter()
                                        .any(|s| statics.contains(s.name.name.as_str())));
                        }
                        // `this.sp.m` in a method of the class.
                        ExprKind::This => break hit,
                        _ => return None,
                    }
                }
            }
            _ => false,
        };
        if !candidate {
            return None;
        }
        // The dotted spelling, outermost name first.
        let mut names: Vec<&str> = Vec::new();
        match &e.kind {
            ExprKind::Ident(h) => names.extend(h.path.iter().map(|s| s.name.name.as_str())),
            _ => {
                let mut cur = e;
                while let ExprKind::MemberAccess(bx_member_access18) = &cur.kind {let (expr, member) = (&bx_member_access18.expr, &bx_member_access18.member);
                    names.push(member.name.as_str());
                    cur = expr;
                }
                if let ExprKind::Ident(h) = &cur.kind {
                    names.extend(h.path.iter().rev().map(|s| s.name.name.as_str()));
                } else if !matches!(cur.kind, ExprKind::This) {
                    return None;
                }
                names.reverse();
            }
        }
        // `this.sp.m` names the running object's class's static.
        if names.first() == Some(&"this") {
            names.remove(0);
        }
        if names.len() < 2 {
            return None;
        }
        let shadowed = |sim: &Self, n: &str| {
            sim.signal_name_to_id.contains_key(n)
                || sim.local_stack.last().is_some_and(|l| l.contains_key(n))
        };
        // The class whose static `prop` is named, and the member path below it.
        let (cls, prop, members): (String, &str, &[&str]) = if names.len() >= 3
            && let Some(cls) =
                (if self.module.classes.contains_key(names[0]) && !shadowed(self, names[0]) {
                    Some(names[0].to_string())
                } else {
                    self.class_of_var(names[0])
                })
            && self.static_prop_key(&cls, names[1]).is_some()
        {
            // `Cls::sp.m`, or `h.sp.m` through a handle of the class.
            (cls, names[1], &names[2..])
        } else if !shadowed(self, names[0])
            && let Some(cls) = self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
                .map(|o| o.class_name.to_string())
                .or_else(|| self.class_context_stack.last().cloned().flatten())
            && self.static_prop_key(&cls, names[0]).is_some()
        {
            // `sp.m` inside a method of the class.
            (cls, names[0], &names[1..])
        } else {
            return None;
        };
        // The declaring class on the chain owns the property's type (an
        // inherited static's declaration lives there).
        let mut dt = {
            let mut cur = self.module.classes.get(&cls);
            let mut found = None;
            for _ in 0..64 {
                let Some(c) = cur else { break };
                if let Some(dt) = self.class_prop_decl_type(c, prop) {
                    found = Some(dt.clone());
                    break;
                }
                cur = c
                    .extends
                    .as_deref()
                    .and_then(|x| self.module.classes.get(x));
            }
            found?
        };
        // §6.20.3/§8.25: a static declared through a class type parameter
        // (`static T sp;`) has the type its binding names.
        if let Some(bound) = self
            .type_param_concrete_in(&dt, &cls)
            .and_then(|c| self.bound_typedef_dt(&c))
        {
            dt = bound;
        }
        // Walk the member path through the packed layouts: each level's
        // offset is relative to the enclosing member's least significant bit.
        let (mut off, mut w) = (0u32, 0u32);
        for m in members {
            let DataType::Struct(su) = self.resolve_dt(&dt) else {
                return None;
            };
            if Self::spreads_member_wise(&su) {
                return None;
            }
            let (fields, _) = self.packed_agg_layout_with(&su, &self.module.parameters);
            let &(_, o, fw) = fields.iter().find(|(n, _, _)| n == m)?;
            off += o;
            w = fw;
            dt = su
                .members
                .iter()
                .find(|sm| sm.declarators.iter().any(|d| d.name.name == *m))?
                .data_type
                .clone();
        }
        let whole = self.class_static_get(&cls, prop)?;
        if w == 0 || (off + w) as usize > whole.width as usize {
            return None;
        }
        Some(whole.range_select((off + w - 1) as usize, off as usize))
    }

    /// The static class properties declared with a struct or a named type
    /// (a typedef can name a packed struct): the names
    /// `static_packed_member_value` can claim.
    pub(super) fn collect_static_struct_props(module: &ElaboratedModule) -> HashSet<String> {
        let mut out = HashSet::default();
        for cd in module.classes.values() {
            for name in cd.static_properties.iter() {
                if matches!(
                    cd.property_types.get(name),
                    Some(DataType::Struct(_) | DataType::TypeReference { .. })
                ) {
                    out.insert(name.clone());
                }
            }
        }
        out
    }

    /// §8.9: the class and specialization of the static `member` reached
    /// through property `prop` of object `owner` when that property holds
    /// null: the property's declared type decides.
    pub(super) fn null_property_static_target(
        &self,
        owner: usize,
        prop: &str,
        member: &str,
    ) -> Option<(String, Option<(String, String)>)> {
        let (b, spec, _) = self.cast_dest_property_type(owner, prop)?;
        if !self.member_is_static_prop(&b, member) {
            return None;
        }
        let spec = spec.or_else(|| self.inherited_param_spec(&b));
        Some((b, spec))
    }

    /// For a handle-chain expression `a.b.p` (either parse shape), the live
    /// object `a.b` and the property name `p`.
    pub(super) fn handle_chain_owner(&self, e: &Expression) -> Option<(usize, String)> {
        let live = |h: usize| h != 0 && self.heap.get(h).is_some_and(|o| o.is_some());
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access19) => {let (owner, member) = (&bx_member_access19.expr, &bx_member_access19.member);
                let o = self.eval_handle_expr(owner).filter(|&h| live(h))?;
                Some((o, member.name.clone()))
            }
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let n = h.path.len();
                let mut o = self.eval_ident_handle(&h.path[0].name.name)?;
                for seg in &h.path[1..n - 1] {
                    if !live(o) {
                        return None;
                    }
                    o = self.member_handle(o, &seg.name.name)?;
                }
                live(o).then(|| (o, h.path[n - 1].name.name.clone()))
            }
            _ => None,
        }
    }

    /// §8.9: `a.b.s = v` / `f.g.s = v` — a static property at the end of a
    /// chain of handles is the shared cell of the last object's class. A
    /// single-variable receiver (`h.s`) resolves by its declared type in the
    /// `assign_value` arm instead. None when `lhs` is not such a write.
    pub(super) fn assign_static_through_chain(
        &mut self,
        lhs: &Expression,
        val: &Value,
    ) -> Option<bool> {
        let statics = &self.class_member_names().statics;
        if statics.is_empty() {
            return None;
        }
        let live = |sim: &Self, h: usize| h != 0 && sim.heap.get(h).is_some_and(|o| o.is_some());
        // (receiver handle, or the live owner and property holding null)
        let (h, null_in, member) = match &lhs.kind {
            ExprKind::MemberAccess(bx_member_access20) => {let (recv, member) = (&bx_member_access20.expr, &bx_member_access20.member);
                if !statics.contains(member.name.as_str())
                    || matches!(&recv.kind, ExprKind::Ident(rh) if rh.path.len() == 1)
                {
                    return None;
                }
                match self.eval_handle_expr(recv).filter(|&h| live(self, h)) {
                    Some(h) => (h, None, &member.name),
                    None => {
                        let (o, p) = self.handle_chain_owner(recv)?;
                        (0, Some((o, p)), &member.name)
                    }
                }
            }
            ExprKind::Ident(hier)
                if hier.path.len() >= 3 && hier.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let n = hier.path.len();
                if !statics.contains(hier.path[n - 1].name.name.as_str())
                    || self.module.classes.contains_key(&hier.path[0].name.name)
                {
                    return None;
                }
                let mut h = self.eval_ident_handle(&hier.path[0].name.name)?;
                let mut null_in = None;
                for (k, seg) in hier.path[1..n - 1].iter().enumerate() {
                    if !live(self, h) {
                        return None;
                    }
                    let next = self.member_handle(h, &seg.name.name).unwrap_or(0);
                    if !live(self, next) && k == n - 3 {
                        null_in = Some((h, seg.name.name.clone()));
                    }
                    h = next;
                }
                (h, null_in, &hier.path[n - 1].name.name)
            }
            _ => return None,
        };
        if live(self, h) {
            let via = match &lhs.kind {
                ExprKind::MemberAccess(bx_member_access21)
                    if matches!(bx_member_access21.expr.kind, ExprKind::This) =>
                {let _recv = &bx_member_access21.expr;
                    Some("this")
                }
                _ => None,
            };
            return self.static_write_via_handle(h, via, None, member, val.clone());
        }
        let (owner, prop) = null_in?;
        let (cn, spec) = self.null_property_static_target(owner, &prop, member)?;
        Some(self.static_write_in(&cn, spec, member, val.clone()))
    }

    /// §8.9: write static property `member` through an object reference
    /// (see `static_member_target`). None when it is not a static.
    pub(super) fn static_write_via_handle(
        &mut self,
        handle: usize,
        var: Option<&str>,
        resolved: Option<&str>,
        member: &str,
        val: Value,
    ) -> Option<bool> {
        let (cn, spec) = self.static_member_target(handle, var, resolved, member)?;
        Some(self.static_write_in(&cn, spec, member, val))
    }

    /// Write static `member` of class `cn` in specialization `spec`.
    pub(super) fn static_write_in(
        &mut self,
        cn: &str,
        spec: Option<(String, String)>,
        member: &str,
        val: Value,
    ) -> bool {
        let cn = cn.to_string();
        let mut v = val;
        if let Some(w) = self.class_prop_width(&cn, member) {
            if w != v.width && !v.is_real {
                v = v.resize_for_assign(w);
            }
        }
        let saved = spec.map(|s| std::mem::replace(&mut self.current_spec, Some(s)));
        let ok = self.class_static_set(&cn, member, v);
        if let Some(s) = saved {
            self.current_spec = s;
        }
        ok
    }

    /// Read `handle.member` as a VALUE (handle or scalar): instance property
    /// first, then the instance's CLASS static cell. Mirrors `member_handle`
    /// for the value-reading path used by `eval_expr`.
    pub(super) fn read_member_value(&self, handle: usize, member: &str) -> Option<Value> {
        let inst = self.heap.get(handle).and_then(|o| o.as_ref());
        if let Some(v) = inst.and_then(|i| i.read_prop(member).cloned()) {
            return Some(v);
        }
        let cn = inst.map(|i| i.class_name.to_string())?;
        let spec = inst.and_then(|i| i.spec());
        let key = self.static_prop_key_spec(&cn, member, spec)?;
        self.class_statics.get(&key).cloned()
    }

    /// §8.4: a non-virtual method invoked through a null handle still runs
    /// (bound to the receiver's declared class), but a bare or `this.`
    /// non-static property access inside its body dereferences the null `this`.
    /// The reference simulator faults; we report and abort. Returns true when
    /// `handle` is 0 while `this` is the null receiver (`this_stack` top is
    /// `Some(0)`) and `name` is a declared non-static instance property of the
    /// class in scope — the access must not silently succeed or drop.
    pub(super) fn null_this_property_fault(&mut self, handle: usize, name: &str) -> bool {
        if handle != 0 || self.this_stack.last().copied().flatten() != Some(0) {
            return false;
        }
        let Some(Some(cn)) = self.class_context_stack.last().cloned() else {
            return false;
        };
        if !self.class_declares_instance_prop(&cn, name) {
            return false;
        }
        let key = format!("{}.{}", cn, name);
        if self.reported_null_derefs.insert(key.clone()) {
            let m = format!(
                "[xezim][fatal] null object dereference: '{}' accessed through a \
                 null handle (t={})",
                key, self.time
            );
            self.record_output(m.clone());
            self.stdout_writeln(&m);
        }
        self.abort_run();
        true
    }

    /// Whether `name`'s nearest declaration up `cn`'s `extends` chain is a
    /// non-static instance property (not a static property or class parameter).
    fn class_declares_instance_prop(&self, cn: &str, name: &str) -> bool {
        let base = cn.split('#').next().unwrap_or(cn).to_string();
        let mut cur = Some(base);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(&c) else {
                break;
            };
            if cd.static_properties.contains(name)
                || cd.param_defaults.iter().any(|(pn, _)| pn == name)
            {
                return false;
            }
            if cd.properties.contains_key(name) {
                return true;
            }
            cur = cd.extends.clone();
        }
        false
    }

    /// Resolve a handle for `handle.member`: try the instance property first,
    /// then fall back to the instance's CLASS static cell (§8.25: a static
    /// property accessed through an instance handle refers to the class's
    /// shared static). Returns None if neither holds a handle.
    pub(super) fn member_handle(&self, handle: usize, member: &str) -> Option<usize> {
        let inst = self.heap.get(handle).and_then(|o| o.as_ref());
        if let Some(h) = inst
            .and_then(|i| i.read_prop(member))
            .and_then(|v| v.to_u64())
            .map(|h| h as usize)
        {
            return Some(h);
        }
        let cn = inst.map(|i| i.class_name.to_string())?;
        let spec = inst.and_then(|i| i.spec());
        let key = self.static_prop_key_spec(&cn, member, spec)?;
        self.class_statics
            .get(&key)
            .and_then(|v| v.to_u64())
            .map(|h| h as usize)
    }

    /// `member_handle` of `handle.member` read through a reference whose
    /// declared class is `view` (§8.14): a member a derived class redeclares
    /// is the copy `view` sees, not the object's leaf copy.
    pub(super) fn member_handle_viewed(
        &self,
        handle: usize,
        member: &str,
        view: Option<&str>,
    ) -> Option<usize> {
        if let Some(v) = view {
            // The declaration `view` sees is a static: its class's cell.
            if self.member_is_static_prop(v, member) {
                return self
                    .static_prop_key(v, member)
                    .and_then(|k| self.class_statics.get(&k))
                    .and_then(|x| x.to_u64())
                    .map(|h| h as usize);
            }
            if let Some(key) = self.shadowed_prop_key_in(v, handle, member) {
                return self
                    .heap
                    .get(handle)?
                    .as_ref()?
                    .read_prop(&key)?
                    .to_u64()
                    .map(|h| h as usize);
            }
        }
        self.member_handle(handle, member)
    }

    /// §13.3: selected object receivers must enter the suspend-aware task
    /// path, not execute a blocking task through the synchronous fallback.
    pub(super) fn eval_live_object_receiver(&mut self, expr: &Expression) -> Option<usize> {
        // §8.15: `super.m` names `m` through the current object, as `this.m`
        // does; `super` has no value of its own to evaluate.
        let handle = match &expr.kind {
            ExprKind::This => self.this_stack.last().copied().flatten()?,
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && h.path[0].name.name == "super" =>
            {
                self.this_stack.last().copied().flatten()?
            }
            _ => self.eval_expr(expr).to_u64()? as usize,
        };
        (handle != 0
            && self.heap.get(handle).is_some_and(|o| o.is_some())
            && !self.mailboxes.contains_key(&handle)
            && !self.semaphores.contains_key(&handle))
        .then_some(handle)
    }

    /// Resolve a handle-valued expression (`h`, `arr[i]`) to its heap handle in
    /// a `&self` context, applying instance scoping for member-array bases.
    /// The object handle held by the variable a dotted name denotes, when
    /// the name is one of the simulator's flat keys: as written (absolute),
    /// under the current resolve or process scope hint, or with the top
    /// module's name stripped (§23.6). A name the heuristics would have to
    /// guess at is not a handle here.
    pub(super) fn hier_var_handle(&self, name: &str) -> Option<usize> {
        let read = |key: &str| -> Option<usize> {
            if let Some(&id) = self.signal_name_to_id.get(key) {
                return self.signal_table[id].to_u64().map(|h| h as usize);
            }
            self.sig_get(key)
                .and_then(|v| v.to_u64())
                .map(|h| h as usize)
        };
        if let Some(h) = read(name) {
            return Some(h);
        }
        if let Some(scoped) = self.hint_scoped(name) {
            if let Some(h) = read(&scoped) {
                return Some(h);
            }
        }
        if let Some(scope) = self.process_scope_hint.get(&self.current_pid) {
            if !scope.is_empty() {
                if let Some(h) = read(&format!("{scope}.{name}")) {
                    return Some(h);
                }
            }
        }
        name.strip_prefix(self.module.name.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .and_then(read)
    }

    /// §8.25: identify a static property through an explicit specialization
    /// or a typedef, preserving the specialization for type and value lookup.
    pub(super) fn specialized_static_member<'a>(
        &self,
        e: &'a Expression,
    ) -> Option<((String, String), &'a str)> {
        let (spec, prop) = match &e.kind {
            ExprKind::MemberAccess(m) => {
                let spec = match &m.expr.kind {
                    ExprKind::Specialization(_) => self.resolve_call_spec_params(
                        Self::extract_call_spec(&m.expr), &self.current_spec,
                    )?,
                    ExprKind::Ident(h) if m.scoped && h.path.len() == 1 =>
                        self.scope_prefix_spec(&h.path[0].name.name)?,
                    _ => return None,
                };
                (spec, m.member.name.as_str())
            }
            ExprKind::Ident(h) if h.path.len() == 2 && h.path[1].scoped =>
                (self.scope_prefix_spec(&h.path[0].name.name)?, h.path[1].name.name.as_str()),
            _ => return None,
        };
        self.class_declares_static_scalar(&spec.0, prop).then_some((spec, prop))
    }

    /// §8.9, §8.25: the handle in static property `prop` of the class that
    /// `head` names, itself or as a typedef of a specialization. None when
    /// `head` is a variable or `prop` no such property.
    pub(super) fn scoped_static_handle(&self, head: &str, prop: &str) -> Option<usize> {
        if !self.class_member_names().static_or_param.contains(prop)
            || !self.class_member_names().scope_prefixes.contains(head)
            || self.frame_declares(head)
        {
            return None;
        }
        let (base, sig) = self.resolve_class_scope_prefix(head)?;
        let spec = sig.map(|s| (base.clone(), s));
        let key = self.static_prop_key_spec(&base, prop, spec.as_ref())?;
        self.class_statics.get(&key)?.to_u64().and_then(|h| usize::try_from(h).ok())
    }

    pub(super) fn eval_handle_expr(&self, expr: &Expression) -> Option<usize> {
        if let Some((spec, prop)) = self.specialized_static_member(expr) {
            let key = self.static_prop_key_spec(&spec.0, prop, Some(&spec))?;
            return self.class_statics.get(&key)?.to_u64().map(|h| h as usize);
        }
        self.eval_handle_chain(expr).or_else(|| self.instance_handle(expr))
    }

    /// §23.6: the object that a member chain names through an instance
    /// (`u.cfg`, `g[1].u.cfgs[0].sub`): the longest start that names a
    /// variable is a handle, and the names after it are properties.
    pub(super) fn instance_handle(&self, expr: &Expression) -> Option<usize> {
        if self.no_class_objects() {
            return None;
        }
        let mut head = expr;
        let head = loop {
            match &head.kind {
                ExprKind::MemberAccess(m) => head = &m.expr,
                ExprKind::Index { expr, .. } => head = expr,
                ExprKind::Ident(h) if h.path.len() > 1 || !std::ptr::eq(head, expr) => {
                    break h.path[0].name.name.as_str();
                }
                _ => return None,
            }
        };
        if self.frame_declares(head) || self.module.var_decl_types.contains_key(head) {
            return None;
        }
        let segs = self.hier_segments(expr)?;
        (2..=segs.len()).rev().find_map(|k| {
            let handle = self.hier_var_handle(&segs[..k].join("."))?;
            segs[k..].iter().try_fold(handle, |handle, seg| match seg.split_once('[') {
                _ if handle == 0 => None,
                None => self.member_handle(handle, seg),
                Some((name, index)) => {
                    let coll = self.handle_collection_name(handle, name)?;
                    let elem = self.get_signal_value_by_name(&format!("{coll}[{index}"))?;
                    elem.to_u64().map(|h| h as usize)
                }
            })
        })
    }

    fn eval_handle_chain(&self, expr: &Expression) -> Option<usize> {
        match &expr.kind {
            // `this` resolves to the current object handle. Needed so
            // `this.member` selects/associative-writes resolve to
            // `<handle>#member` (e.g. `this.m_successors[k]=1`).
            ExprKind::This => self.this_stack.last().copied().flatten(),
            ExprKind::Ident(h) if h.path.len() == 1 => self.eval_ident_handle(&h.path[0].name.name),
            // Flattened multi-segment handle path (`a.b.c`): resolve the head
            // handle, then walk the remaining segments as property reads.
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let walk = |mut handle: usize, rest: &[HierPathSegment]| -> Option<usize> {
                    let mut i = 0;
                    while i < rest.len() {
                        if handle == 0 {
                            return None;
                        }
                        // §7.2, §8.4: through a class-handle member of an
                        // unpacked-struct property (`o.r.h`).
                        if self.struct_prop_name_possible(&rest[i].name.name) {
                            let names: Vec<&str> =
                                rest[i..].iter().map(|s| s.name.name.as_str()).collect();
                            if let Some((next, used)) = self.struct_prop_handle_walk(handle, &names)
                            {
                                handle = next;
                                i += used;
                                continue;
                            }
                        }
                        handle = self.member_handle(handle, &rest[i].name.name)?;
                        i += 1;
                    }
                    Some(handle)
                };
                // The same member reached with an implicit `this` (`r.h`).
                if self.struct_prop_name_possible(&h.path[0].name.name)
                    && h.path.iter().all(|s| s.selects.is_empty())
                    && let Some(this) = self.this_stack.last().copied().flatten()
                    && !self
                        .local_stack
                        .last()
                        .is_some_and(|l| l.contains_key(&h.path[0].name.name))
                {
                    let names: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
                    if let Some((mut handle, used)) = self.struct_prop_handle_walk(this, &names) {
                        for seg in &h.path[used..] {
                            handle = self.member_handle(handle, &seg.name.name)?;
                        }
                        return Some(handle);
                    }
                }
                // §8.14: a member some class redeclares is the copy the
                // declared class of the chain up to it sees.
                if self.shadowed_prop_mask != 0
                    && h.path[1..]
                        .iter()
                        .any(|s| self.prop_maybe_shadowed(&s.name.name))
                {
                    let mut handle = self.eval_ident_handle(&h.path[0].name.name);
                    for k in 1..h.path.len() {
                        handle = handle.filter(|&x| x != 0).and_then(|x| {
                            let view = self.path_view_class(&h.path[..k]);
                            self.member_handle_viewed(x, &h.path[k].name.name, view.as_deref())
                        });
                    }
                    if handle.is_some() {
                        return handle;
                    }
                }
                if let Some(found) = self
                    .eval_ident_handle(&h.path[0].name.name)
                    .and_then(|handle| walk(handle, &h.path[1..]))
                {
                    return Some(found);
                }
                // §8.9, §8.23: the head names a class, so the next segment is
                // a static property of it (`nl::st.next`, `nl` a typedef of
                // `node #(leaf)`).
                if let Some(handle) =
                    self.scoped_static_handle(&h.path[0].name.name, &h.path[1].name.name)
                {
                    return walk(handle, &h.path[2..]);
                }
                // §23.6 / §23.8: the head is an INSTANCE, not a variable — a
                // hierarchical handle (`u_n.obj`, or an upward name the
                // elaborator rewrote to its absolute path). An instance name
                // has a placeholder signal, so the head-first walk above
                // starts from a null handle and finds nothing. The longest
                // prefix that names a declared variable is the handle, the
                // remaining segments are property reads. Without this every
                // collection reached through such a handle (`u_n.obj.arr[k]`)
                // read x and dropped its stores (#890).
                (2..=h.path.len()).rev().find_map(|k| {
                    let name = h.path[..k]
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".");
                    let handle = self.hier_var_handle(&name)?;
                    walk(handle, &h.path[k..])
                })
            }
            // `<expr>.member` — resolve the base to a handle, then read the
            // member property (also a handle). Enables deep object chains
            // like `obj.sub_obj.queue`.
            ExprKind::MemberAccess(bx_member_access22) => {let (base, member) = (&bx_member_access22.expr, &bx_member_access22.member);
                // `ClassName::static_handle` base — the static property holds
                // an object handle. The recursive `eval_handle_expr(base)`
                // below would treat the class name as a variable (via
                // `eval_ident_handle`) and fail. Resolve the static cell here
                // so that `ClassName::h.assoc_member` (e.g. a singleton
                // reached through a static `m_inst`) yields the same
                // handle a local copy of that handle would, and the assoc
                // store keys to `<handle>#member` consistently.
                if let ExprKind::Ident(bh) = &base.kind {
                    if bh.path.len() == 1 && self.module.classes.contains_key(&bh.path[0].name.name)
                    {
                        return self
                            .static_prop_key(&bh.path[0].name.name, &member.name)
                            .and_then(|key| self.class_statics.get(&key))
                            .and_then(|v| v.to_u64())
                            .map(|h| h as usize);
                    }
                    if bh.path.len() == 1
                        && let Some(handle) =
                            self.scoped_static_handle(&bh.path[0].name.name, &member.name)
                    {
                        return Some(handle);
                    }
                }
                // §8.25: a static property of the class `C#(args)` names.
                if matches!(base.kind, ExprKind::Specialization(_))
                    && let Some(spec) = self
                        .resolve_call_spec_params(Self::extract_call_spec(base), &self.lexical_spec())
                {
                    let key = self.static_prop_key_spec(&spec.0, &member.name, Some(&spec))?;
                    let handle = self.class_statics.get(&key)?.to_u64()?;
                    return usize::try_from(handle).ok();
                }
                // §7.2, §8.4: a class-handle member of an unpacked-struct
                // property (`r.h`, `this.r.h`, `o.r.in.h`): the struct is no
                // handle, its member's cell is.
                if !self.no_class_objects()
                    && self.chain_may_name_struct_prop(expr)
                    && let Some(h) = self.struct_member_chain_handle(expr)
                {
                    return Some(h);
                }
                let bh = self.eval_handle_expr(base)?;
                if bh == 0 {
                    return None;
                }
                if self.shadowed_prop_mask != 0 && self.prop_maybe_shadowed(&member.name) {
                    let view = self.ref_view_class(base);
                    return self.member_handle_viewed(bh, &member.name, view.as_deref());
                }
                self.member_handle(bh, &member.name)
            }
            ExprKind::Index { expr: base, index } => match &base.kind {
                ExprKind::Ident(bh) if bh.path.len() == 1 => {
                    let bname = bh.path[0].name.name.as_str();
                    let scoped = self
                        .dyn_name_lookup_innermost(bname)
                        .map(str::to_string)
                        .or_else(|| self.instance_assoc_member(bname))
                        .or_else(|| self.dyn_name_lookup_enclosing(bname).map(str::to_string))
                        .unwrap_or_else(|| bname.to_string());
                    self.coll_elem_handle(&scoped, bname, index)
                }
                // An element of a collection PROPERTY reached through a
                // handle — `e.ag[0]`, `a.b.ag[i]` (either parse shape).
                _ if self.shadowed_prop_mask != 0
                    && let Some(seen) = self.shadowed_coll_rewrite(base) =>
                {
                    self.eval_handle_expr(&Expression::new(
                        ExprKind::Index {
                            expr: Box::new(seen),
                            index: index.clone(),
                        },
                        expr.span,
                    ))
                }
                ExprKind::MemberAccess(bx_member_access23) => {let (ob, member) = (&bx_member_access23.expr, &bx_member_access23.member);
                    let oh = self.eval_handle_expr(ob).filter(|&h| h != 0)?;
                    let coll = self.handle_collection_name(oh, &member.name)?;
                    self.coll_elem_handle(&coll, &member.name, index)
                }
                ExprKind::Ident(bh)
                    if bh.path.len() >= 2 && bh.path.iter().all(|s| s.selects.is_empty()) =>
                {
                    let mut oh = self.eval_ident_handle(&bh.path[0].name.name)?;
                    let n = bh.path.len();
                    for seg in &bh.path[1..n - 1] {
                        oh = self.member_handle(oh, &seg.name.name).filter(|&h| h != 0)?;
                    }
                    let member = &bh.path[n - 1].name.name;
                    let coll = self.handle_collection_name(oh, member)?;
                    self.coll_elem_handle(&coll, member, index)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The object a member chain ENDING at a class-handle member of an
    /// unpacked-struct class property refers to: `r.h` and `this.r.h` in a
    /// method, `o.r.h` / `o.sub.r.in.h` through handles. `None` for any other
    /// chain or a null member.
    fn struct_member_chain_handle(&self, expr: &Expression) -> Option<usize> {
        let mut names: Vec<&str> = Vec::new();
        let mut cur = expr;
        let start = loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access24) => {let (expr, member) = (&bx_member_access24.expr, &bx_member_access24.member);
                    names.push(member.name.as_str());
                    cur = expr;
                }
                ExprKind::This => break self.this_stack.last().copied().flatten(),
                ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                    names.extend(h.path.iter().rev().map(|s| s.name.name.as_str()));
                    break None;
                }
                _ => return None,
            }
        };
        names.reverse();
        // `(object, first member)` candidates: an explicit `this`, an
        // implicit one, then a handle variable at the head.
        let mut starts: Vec<(usize, usize)> = Vec::new();
        match start {
            Some(this) => starts.push((this, 0)),
            None => {
                let head = *names.first()?;
                let local = self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(head));
                if !local && let Some(this) = self.this_stack.last().copied().flatten() {
                    starts.push((this, 0));
                }
                if let Some(h) = self.eval_ident_handle(head).filter(|&h| h != 0) {
                    starts.push((h, 1));
                }
            }
        }
        'next: for (mut handle, mut i) in starts {
            let mut stepped = false;
            while i < names.len() {
                if let Some((next, used)) = self.struct_prop_handle_walk(handle, &names[i..]) {
                    handle = next;
                    i += used;
                    stepped = true;
                    continue;
                }
                match self
                    .member_handle(handle, names[i])
                    .filter(|&h| h != 0 && self.heap.get(h).is_some_and(|o| o.is_some()))
                {
                    Some(h) => handle = h,
                    None => continue 'next,
                }
                i += 1;
            }
            if stepped {
                return Some(handle);
            }
        }
        None
    }

    /// The handle held by element `index` of the collection stored as `coll`
    /// (`bare` is its declared name, which fixes the key type).
    pub(super) fn coll_elem_handle(
        &self,
        coll: &str,
        bare: &str,
        index: &Expression,
    ) -> Option<usize> {
        // A STRING-keyed assoc element (`rtab[string]`) must key by the
        // string, not a truncated scalar — otherwise `assoc[key].method()`
        // (a method on the element class handle) resolves to the wrong/empty
        // slot → handle 0 → null receiver. This is string-keyed resource
        // table lookup (`rtab[name].get(i)`).
        let string_keyed = self.is_string_keyed_array(coll) || self.is_string_keyed_array(bare);
        let key_str = if string_keyed {
            let s = self
                .eval_index_value_self(index)
                .map(|v| v.to_sv_string())
                .unwrap_or_default();
            encode_name_key(&s).into_owned()
        } else {
            self.eval_scalar_self(index)?.to_string()
        };
        let key = format!("{}[{}]", coll, key_str);
        self.get_signal_value_by_name(&key)
            .and_then(|v| v.to_u64())
            .map(|h| h as usize)
    }

    /// Does `class_name` or any ancestor declare a method `name`?
    /// SV §13.4.1: a function with no arguments may be invoked without
    /// parentheses (`port.size`, `obj.num`). True iff `class_name` or an
    /// ancestor declares a FUNCTION `name` with no formal args — so a
    /// member read `obj.name` that matches no property should dispatch to
    /// it. Tasks and arg-bearing functions are excluded (a bare read can't
    /// supply arguments and a task yields no value). Port checks rely on this
    /// (`if (port.size < 1)`).
    pub(super) fn class_parameterless_function(&self, class_name: &str, name: &str) -> bool {
        use crate::ast::decl::ClassMethodKind;
        let mut cur = Some(class_name.to_string());
        while let Some(cname) = cur {
            if let Some(cd) = self.module.classes.get(&cname) {
                if let Some(m) = cd.methods.get(name) {
                    return matches!(&m.kind, ClassMethodKind::Function(f) if f.ports.is_empty() || f.ports.iter().all(|p| p.default.is_some()));
                }
                cur = cd.extends.clone();
            } else {
                break;
            }
        }
        false
    }

    /// Does `obj.name` (a parenthesless member reference) denote a CLASS-
    /// method invocation per LRM §13.4.1/§18.11? This is true when the class
    /// declares a parameterless function `name`, OR when `name` is a built-in
    /// no-arg method of every class OBJECT.
    ///
    /// UVM relies on the latter for `assert(t1.randomize & t2.randomize)`.
    /// `randomize` is NOT a declared class method (the source never lists the
    /// implicit built-in from `class_object`), so `class_parameterless_function`
    /// correctly returns false for it — but a bare `obj.randomize` must still
    /// dispatch to `exec_method_call(.., "randomize", [])`, which routes to
    /// the §18.11 solver, so both operands of the `&` actually randomize.
    pub(super) fn class_bare_method(&self, class_name: &str, name: &str) -> bool {
        self.class_parameterless_function(class_name, name) || matches!(name, "randomize")
    }

    pub(super) fn class_has_method(&self, class_name: &str, name: &str) -> bool {
        if let Some(cached) = self
            .class_has_method_memo
            .borrow()
            .get(class_name)
            .and_then(|methods| methods.get(name))
        {
            return *cached;
        }
        // Whole-chain member-name set (frozen after elaboration): a miss
        // answers definitively, so cache the negative like the walk does.
        if !self.class_member_names().methods.contains(name) {
            self.class_has_method_memo
                .borrow_mut()
                .entry(class_name.to_string())
                .or_default()
                .insert(name.to_string(), false);
            return false;
        }
        self.class_has_method_walk(class_name, name)
    }

    pub(super) fn class_has_method_walk(&self, class_name: &str, name: &str) -> bool {
        let mut queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();
        let mut seen: HashSet<String> = HashSet::default();
        queue.push_back(class_name.to_string());
        let mut found = false;
        while let Some(cname) = queue.pop_front() {
            if !seen.insert(cname.clone()) {
                continue;
            }
            if let Some(cd) = self.module.classes.get(&cname) {
                if cd.methods.contains_key(name) {
                    found = true;
                    break;
                }
                if let Some(ext) = cd.extends.as_deref() {
                    queue.push_back(ext.to_string());
                }
                for imp in cd.implements.iter() {
                    queue.push_back(imp.clone());
                }
            }
        }
        self.class_has_method_memo
            .borrow_mut()
            .entry(class_name.to_string())
            .or_default()
            .insert(name.to_string(), found);
        found
    }

    /// Does receiver expression `recv` denote a class handle whose type — or
    /// any ancestor via `extends` — declares a method named `mname`?
    ///
    /// Used to keep the §6.16 built-in *string* methods (`compare`,
    /// `icompare`, `putc`, `itoa`, `tolower`, `atoi`, …) from shadowing a
    /// USER-DEFINED class method of the same name (IEEE 1800-2023 §8.4/§6.16).
    /// Without this guard `obj.compare(other)` on a class declaring `compare`
    /// would silently run the lexicographic `string::compare` builtin
    /// (returning -1/0/1) instead of the user-defined class method.
    /// Walks the inheritance chain (`class_has_method`) so inherited methods
    /// are detected.
    pub(super) fn class_expr_has_method(&self, recv: &Expression, mname: &str) -> bool {
        self.get_expr_type_name(recv)
            .as_deref()
            .map(|tn| self.class_has_method(tn, mname))
            .unwrap_or(false)
    }

    /// Base name of a class, dropping one specialization.
    ///
    /// Entries made for a virtual-interface type argument are `base<sig>`
    /// and `sig` may itself contain `#(...)`
    /// (`uvm_resource<virtual mon_if#(32)>`). A split on `#` stops inside
    /// that signature and the hierarchy walk no longer sees `base`.
    fn class_key_base(s: &str) -> &str {
        if let Some(i) = s.find('<') {
            if s.ends_with('>') && i > 0 {
                let head = &s[..i];
                if head
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
                {
                    return head;
                }
            }
        }
        if let Some(i) = s.find("#(") {
            return &s[..i];
        }
        s.split('#').next().unwrap_or(s)
    }

    /// Is class `derived` the same as, or a subclass of, `base`? Walks the
    /// `extends` chain; compares parameter-stripped names (IEEE 1800-2023 §8.25).
    pub(super) fn typedef_unroll(&self, name: &str) -> String {
        // Follow an `extends` target / derived class name through any typedef
        // indirection to a real class base (specialization-stripped). e.g.
        // `class seqA extends simple_seq;` where
        // `typedef uvm_sequence #(simple_item) simple_seq;` — the heritage
        // walk must continue from `uvm_sequence` (whose `extends` is
        // `uvm_sequence_base`). Without this, a sequence declared through a
        // typedef base was never recognized as a uvm_sequence_base and every
        // sequence-library add failed `$cast` ([BAD_SEQ_TYPE]).
        use crate::ast::types::DataType;
        let mut cur = name;
        let mut guard = 0;
        while guard < 16 {
            guard += 1;
            // A specialized entry (`base<sig>`) is itself a class. Keep
            // that name so `class_origin` can map it back; splitting on
            // `#` inside `sig` produces a key that is not a class.
            if self.module.classes.contains_key(cur) {
                return cur.to_string();
            }
            let stripped = Self::class_key_base(cur);
            if self.module.classes.contains_key(stripped) {
                return stripped.to_string();
            }
            match self.module.typedef_types.get(cur) {
                Some(DataType::TypeReference { name, .. }) => {
                    let base = Self::class_key_base(&name.name.name);
                    if self.module.classes.contains_key(base) {
                        return base.to_string();
                    }
                    cur = base;
                }
                _ => return stripped.to_string(),
            }
        }
        cur.to_string()
    }

    /// Class key for a property's declared type, through a typedef such as
    /// `typedef inner#(.W(194)) inner_t`, which is not itself a key in
    /// `classes`. A specialization (`P#(7)`) is not a typedef: it gets no key.
    pub(super) fn resolved_class_key(&self, tn: &str) -> Option<String> {
        if self.module.classes.contains_key(tn) {
            return Some(tn.to_string());
        }
        if !self.module.typedef_types.contains_key(tn) {
            return None;
        }
        let unrolled = self.typedef_unroll(tn);
        self.module.classes.contains_key(&unrolled).then_some(unrolled)
    }

    pub(super) fn class_is_a(&self, derived: &str, base: &str) -> bool {
        if derived == base {
            return true;
        }
        if let (Some(sub_id), Some(sup_id)) = (
            self.resolve_class_meta_id(derived),
            self.resolve_class_meta_id(base),
        ) {
            let ans = self.class_meta.borrow().is_a_ids(sub_id, sup_id);
            debug_assert_eq!(
                ans,
                self.class_is_a_uncached(derived, base),
                "ClassMeta mismatch for derived='{}' base='{}'",
                derived,
                base
            );
            return ans;
        }
        // Fallback when either name does not resolve to a registered class entry.
        let key = (derived.to_string(), base.to_string());
        if let Some(&ans) = self.class_is_a_cache.borrow().get(&key) {
            return ans;
        }
        let ans = self.class_is_a_uncached(derived, base);
        self.class_is_a_cache.borrow_mut().insert(key, ans);
        ans
    }

    fn class_is_a_uncached(&self, derived: &str, base: &str) -> bool {
        // Class names are keyed bare (the parser keeps only the leaf segment
        // of a scoped name), so the comparison strips just the `#(params)`
        // specialization suffix, not a package prefix. An object built from a
        // class declared inside a scoped unit can record its `class_name`
        // under a DIFFERENT spelling than a `$cast` destination resolves to
        // (e.g. object `test.reg_rw` vs dest `reg_rw`, or a nested
        // `transaction` vs `UVC::transaction`). Those are the SAME class, but
        // the ancestor walk below (which only follows `extends`) can never
        // join a class to its own other-spelled name.
        //
        // Detect that sameness from the DECLARATION NAME: every registry key
        // that aliases one class (the dual bare/scoped keys the elaborator
        // inserts) resolves to an `ElaboratedClass` whose canonical `name`
        // string is the SAME, even when the entries are separate Arc copies.
        // Two genuinely different same-named classes in different scopes
        // (`pkg1::Foo` / `pkg2::Foo`) resolve to entries whose `name` strings
        // differ, so they stay distinct (a legal downcast must not conflate
        // cross-scope classes). This joins only declaration-identical
        // classes, never coincidentally same-named ones.
        let canon = |s: &str| {
            self.module
                .classes
                .get(s.split('#').next().unwrap_or(s))
                .map(|a| a.name.clone())
        };
        let strip = |s: &str| s.split('#').next().unwrap_or(s).to_string();
        let base_d = self.typedef_unroll(&base);
        let base = strip(base_d.as_str());
        let base_canon = canon(&base).or_else(|| canon(&base_d));
        let mut cur = Some(self.typedef_unroll(derived));
        let mut guard = 0;
        // §8.26: a class is also every interface class it or a base class
        // implements, and every one those extend.
        let mut ifaces: Vec<String> = Vec::new();
        while let Some(c) = cur {
            guard += 1;
            if guard > 128 {
                break;
            }
            let c_stripped = strip(&c);
            let same_entry = base_canon.is_some()
                && (canon(&c) == base_canon
                    || canon(&c_stripped) == base_canon
                    || canon(&self.typedef_unroll(&c)) == base_canon);
            if c_stripped == base || self.class_origin(&c) == base || same_entry {
                return true;
            }
            let cd = self
                .module
                .classes
                .get(&c)
                .or_else(|| self.module.classes.get(&c_stripped));
            if let Some(cd) = cd {
                ifaces.extend(cd.implements.iter().cloned());
            }
            cur = cd
                .and_then(|cd| cd.extends.clone())
                .map(|e| self.typedef_unroll(&e));
        }
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(i) = ifaces.pop() {
            if seen.len() > 128 || !seen.insert(i.clone()) {
                continue;
            }
            let i = self.typedef_unroll(&i);
            if strip(&i) == base {
                return true;
            }
            if let Some(cd) = self
                .module
                .classes
                .get(&i)
                .or_else(|| self.module.classes.get(&strip(&i)))
            {
                ifaces.extend(cd.extends.iter().chain(cd.implements.iter()).cloned());
            }
        }
        false
    }

    fn expr_is_null_literal(mut e: &Expression) -> bool {
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        matches!(e.kind, ExprKind::Null)
    }

    /// Resolve a class type spelling (including a type parameter bound in the
    /// current object) into `(base_class_name, optional_spec_args)` if it maps
    /// to a known class in `self.module.classes`.
    fn resolve_cast_class_base_and_spec(
        &self,
        decl_type: &str,
    ) -> Option<(String, Option<String>)> {
        let raw = if self.module.classes.contains_key(decl_type) || decl_type.contains('#') {
            decl_type.to_string()
        } else {
            self.resolve_type_param_binding(decl_type)?
        };
        let (base, spec) = Self::strip_class_specialization(&raw);
        if self.module.classes.contains_key(&base) {
            Some((base, spec))
        } else {
            None
        }
    }

    /// `$cast(dest, src)` dynamic type check: succeeds if `src`'s object class
    /// is assignment-compatible with `dest`'s declared class type, or (when `src`
    /// evaluates to `null`) when `src_expr` is literal `null` or `src` and `dest`
    /// have cast-compatible declared class types (§8.16). Permissive when types
    /// are unknown so only a definite type mismatch fails (IEEE 1800-2023 §8.16).
    pub(super) fn cast_type_ok(
        &mut self,
        dest: &Expression,
        src_expr: Option<&Expression>,
        src: &Value,
    ) -> bool {
        self.cast_type_ok_ex(dest, src_expr, src, None, None)
    }

    /// class-perf P2: `ovr` / `src_ovr` are the dest / src locals' compile-time
    /// DECLARED classes (threaded through `CastInsn` for nested-block handle
    /// locals the runtime overlay never typed). Replaces the overlay lookup in
    /// the Ident arm; all downstream checks are unchanged.
    pub(super) fn cast_type_ok_ex(
        &mut self,
        dest: &Expression,
        src_expr: Option<&Expression>,
        src: &Value,
        ovr: Option<&str>,
        src_ovr: Option<&str>,
    ) -> bool {
        // §6.24.2: casting to an ENUM succeeds only when the value matches one
        // of its members. Resolve `dest`'s declared type through scalar vars,
        // struct/class fields, array elements, and typedef aliases (avoiding
        // stale overlay lookups when `ovr` names a known class handle local).
        let ovr_is_class = ovr.is_some_and(|c| {
            let base = c.split('#').next().unwrap_or(c);
            self.module.classes.contains_key(base) && !self.module.enum_members.contains_key(c)
        });
        if !ovr_is_class && let Some(ty) = self.enum_receiver_type(dest) {
            return ty.matches_cast_src(src);
        }
        let decl_of = |expr: &Expression, hint: Option<&str>| -> Option<String> {
            match &expr.kind {
                ExprKind::Ident(hh) if hh.path.len() == 1 => match hint {
                    Some(c) => Some(c.to_string()),
                    None => self.cast_dest_declared_type(expr),
                },
                _ => self.cast_dest_declared_type(expr),
            }
        };
        let h = src.to_u64().unwrap_or(0) as usize;
        if h == 0 {
            if src_expr.is_some_and(Self::expr_is_null_literal) {
                return true;
            }
            let Some(src_dt) = src_expr.and_then(|e| decl_of(e, src_ovr)) else {
                return true;
            };
            let Some(dst_dt) = decl_of(dest, ovr) else {
                return true;
            };
            let Some((src_base, src_spec)) = self.resolve_cast_class_base_and_spec(&src_dt) else {
                return true;
            };
            let Some((dst_base, dst_spec)) = self.resolve_cast_class_base_and_spec(&dst_dt) else {
                return true;
            };
            if self.class_is_a(&src_base, &dst_base) || self.class_is_a(&dst_base, &src_base) {
                if self.same_class_id(&src_base, &dst_base)
                    && let (Some(sa), Some(sb)) = (src_spec.as_deref(), dst_spec.as_deref())
                {
                    let ca = self.concrete_spec_sig(sa).unwrap_or_else(|| sa.to_string());
                    let cb = self.concrete_spec_sig(sb).unwrap_or_else(|| sb.to_string());
                    if ca != cb {
                        return false;
                    }
                }
                return true;
            }
            let src_cd = self.module.classes.get(&src_base);
            let dst_cd = self.module.classes.get(&dst_base);
            let src_is_iface = src_cd.is_some_and(|c| c.is_interface);
            let dst_is_iface = dst_cd.is_some_and(|c| c.is_interface);
            if src_is_iface || dst_is_iface {
                if src_is_iface
                    && dst_cd.is_some_and(|c| c.is_final && !c.is_interface)
                    && !self.class_is_a(&dst_base, &src_base)
                {
                    return false;
                }
                if dst_is_iface
                    && src_cd.is_some_and(|c| c.is_final && !c.is_interface)
                    && !self.class_is_a(&src_base, &dst_base)
                {
                    return false;
                }
                return true;
            }
            return false;
        }
        let (src_class, src_meta_id) = match self.heap.get(h).and_then(|o| o.as_ref()) {
            Some(i) => (i.class_name.as_str(), self.instance_meta_id(i)),
            None => return true, // not a live class object — don't enforce
        };
        // A module-scope class handle is not in `var_class_types` (only
        // procedural locals are), so it used to fall into the permissive
        // `None` branch and EVERY downcast reported success.
        let dest_type = decl_of(dest, ovr);
        match dest_type {
            Some(dt) => {
                // The dest may be a TYPE PARAMETER (e.g. `REQ param_t;` inside
                // uvm_sequencer_param_base::send_request's `$cast(param_t, t)`).
                // "REQ" is not a real class, so class_is_a would spuriously fail
                // (SQRSNDREQCAST). Resolve it to the concrete class via the
                // current instance's bindings; if it can't be resolved to a known
                // class, don't enforce (stay permissive like the None case).
                //
                // When the resolved type is ALREADY a value-parameterized
                // specialization form (e.g. `special_comp#(1)` — produced by
                // class_of_var resolving a type param bound to a
                // value-parameterized class), it is NOT a type-param name and
                // resolve_type_param_binding returns None. Detect the `#` and
                // pass it through directly; strip_class_specialization below
                // extracts the base class for the hierarchy check and retains
                // the args for the value-param comparison. Without this, the
                // `None` fallback made `$cast` permissive and accepted an
                // object of `special_comp#(2)` as a `special_comp#(1)`.
                let raw = if self.module.classes.contains_key(&dt) || dt.contains('#') {
                    dt
                } else {
                    match self.resolve_type_param_binding(&dt) {
                        Some(c) => c,
                        None => return true,
                    }
                };
                // The resolved type may be a VALUE-PARAMETERIZED
                // specialization like `special_comp#(2)` (a type param bound
                // to a parameterized class). Strip the `#(args)` to get the
                // base class for the hierarchy check, and retain the args
                // text for the value-param comparison below. Without this,
                // `special_comp#(2)` is not in `module.classes`, so the dest
                // type is unknown and `$cast` falls back to permissive —
                // leaking a `special_comp#(2)` typewide callback onto a
                // `special_comp#(1)` instance (a UVM callbacks specialization case).
                let (base, spec_args_from_name) = if raw.contains('#') {
                    Self::strip_class_specialization(&raw)
                } else {
                    (raw, None)
                };
                // If the dest's base class is genuinely unknown, stay
                // permissive like the None case.
                if !self.module.classes.contains_key(&base) {
                    return true;
                }
                let resolved = base;
                // Hierarchy check: the src instance must be `resolved` or a
                // subclass of it, else the downcast must fail.
                let dst_meta_id = self.resolve_class_meta_id(&resolved);
                let is_a = if let (Some(sid), Some(did)) = (src_meta_id, dst_meta_id) {
                    let fast = self.class_meta.borrow().is_a_ids(sid, did);
                    debug_assert_eq!(fast, self.class_is_a(src_class, &resolved));
                    fast
                } else {
                    self.class_is_a(src_class, &resolved)
                };
                if !is_a {
                    return false;
                }
                if spec_args_from_name.is_none()
                    && let Some(did) = dst_meta_id
                {
                    let (has_params, is_dep) = self.class_meta_flags(did);
                    if !has_params && !is_dep {
                        return true;
                    }
                }
                // §8.25: specializations of a class whose base is a type
                // parameter are distinct class entries; the source must
                // derive from the destination's own specialization.
                // §8.15: the origin doubles as its own default level, so the
                // entry chain cannot tell a legal upcast between two levels
                // of one generic class from an unrelated sibling; walk the
                // levels with each hop's arguments substituted into
                // `extends` first, and fall back to the entry walk only when
                // a hop cannot be spelled.
                let mut level_matched = false;
                if self.is_dep_class(&resolved) {
                    match self.cast_dep_spec_level(
                        src_class,
                        h,
                        &resolved,
                        spec_args_from_name.as_deref(),
                        dest,
                    ) {
                        Some(true) => level_matched = true,
                        Some(false) => return false,
                        None => {
                            if !self.cast_dep_spec_ok(
                                src_class,
                                &resolved,
                                spec_args_from_name.as_deref(),
                                dest,
                            ) {
                                return false;
                            }
                        }
                    }
                }
                // Value-parameter specialization check: if the dest class
                // has value parameters, src and dest must agree on every
                // one (e.g. $cast(me[special_comp#(2)], a1[#1]) must fail).
                // Dest value bindings come from the resolved name's `#(...)`
                // (type-param-dest case) or the dest var's declared
                // `#(...)` type_args (direct-decl case). When the level walk
                // already matched, it compared the destination's arguments
                // against the object's chain, and the object's OWN
                // parameters (the most-derived level's) must not be compared
                // against an intermediate level's.
                let vp_ok = if level_matched {
                    true
                } else {
                    self.cast_value_params_ok(
                        &resolved,
                        spec_args_from_name.as_deref(),
                        dest,
                        h,
                    )
                };
                let tp_ok = if level_matched {
                    true
                } else {
                    self.cast_type_params_ok(
                        &resolved,
                        spec_args_from_name.as_deref(),
                        dest,
                        h,
                    )
                };
                vp_ok && tp_ok
            }
            None => {
                // §8.25: a destination declared through a typedef of a
                // specialization of a class whose base is a type parameter
                // (`typedef wrap_c #(derived_c) wd_t; wd_t t;`) takes only
                // that specialization; any other unknown type stays
                // permissive.
                self.dep_typedefs.is_empty()
                    || self.cast_dep_typedef_ok(src_class, dest).unwrap_or(true)
            }
        }
    }
    /// §8.25 / §8.15: does the object at `src_handle` reach the destination's
    /// LEVEL of the `dep_base` class `resolved`?
    ///
    /// The entry walk in `cast_dep_spec_ok` compares entry names, but the
    /// origin doubles as its own default level: `Cn#(Leaf,2)` and
    /// `Cn#(Leaf,3)` share entry `Cn`, so the walk accepts a sibling cast
    /// (C-159) and, once value arguments are compared against the object's
    /// most-derived level, rejects a legal upcast. Compare the `(origin, sig)`
    /// levels instead, substituting each hop's arguments into `extends`.
    ///
    /// `None` when a hop cannot be spelled, leaving the entry walk in charge.
    #[cold]
    #[inline(never)]
    pub(super) fn cast_dep_spec_level(
        &self,
        src_class: &str,
        src_handle: usize,
        resolved: &str,
        from_name: Option<&str>,
        dest: &Expression,
    ) -> Option<bool> {
        let want = self.cast_dest_spec_args(from_name, dest).join(",");
        let inst = self.heap.get(src_handle).and_then(|o| o.as_ref())?;
        let (sub, sub_sig): (&str, &str) = match inst.spec() {
            Some((b, s)) => (b.as_ref(), s.as_ref()),
            None => (src_class, ""),
        };
        self.spec_level_is_a(sub, sub_sig, resolved, &want)
    }

    /// §8.25: `src_class` derives from the destination's own specialization
    /// of `dep_base` class `resolved` (each is a distinct class entry).
    #[cold]
    #[inline(never)]
    pub(super) fn cast_dep_spec_ok(
        &self,
        src_class: &str,
        resolved: &str,
        from_name: Option<&str>,
        dest: &Expression,
    ) -> bool {
        let want = self.spec_class_name(resolved, &self.cast_dest_spec_args(from_name, dest));
        self.class_chain_has_entry(src_class, &want)
    }

    /// `$cast` to a destination declared through a typedef of a `dep_base`
    /// specialization; None when the destination is not one.
    #[cold]
    #[inline(never)]
    pub(super) fn cast_dep_typedef_ok(&self, src_class: &str, dest: &Expression) -> Option<bool> {
        let ExprKind::Ident(hh) = &dest.kind else {
            return None;
        };
        if hh.path.len() != 1 {
            return None;
        }
        let v = &hh.path[0].name.name;
        let t = self.var_class_types.get(v).cloned().or_else(|| {
            self.signal_name_to_id
                .get(v)
                .and_then(|id| self.signal_type_names.get(id))
                .cloned()
        })?;
        if !self.dep_typedefs.contains(&t) {
            return None;
        }
        let (b, sig) = self.resolve_typedef_spec(&t)?;
        if !self.dep_base.contains_key(&b) {
            return None;
        }
        let args: Vec<String> = Self::split_spec_args(&sig)
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        let want = self.spec_class_name(&b, &args);
        Some(self.class_chain_has_entry(src_class, &want))
    }

    /// The `#(...)` arguments a `$cast` destination's type carries: the
    /// resolved type name's, else the variable's declared ones (none for an
    /// unspecialized declaration, which is the default specialization).
    pub(super) fn cast_dest_spec_args(
        &self,
        from_name: Option<&str>,
        dest: &Expression,
    ) -> Vec<String> {
        let text = match from_name {
            Some(a) => Some(a.to_string()),
            None => match &dest.kind {
                ExprKind::Ident(h) if h.path.len() == 1 => {
                    let dvar = &h.path[0].name.name;
                    self.var_type_args
                        .get(dvar)
                        .or_else(|| self.module.class_type_args.get(dvar))
                        .and_then(|ta| {
                            let frags: Vec<String> = ta
                                .iter()
                                .filter_map(|e| self.expr_to_spec_fragment(e))
                                .collect();
                            (frags.len() == ta.len()).then(|| frags.join(","))
                        })
                }
                _ => None,
            },
        };
        text.map(|t| {
            Self::split_spec_args(&t)
                .into_iter()
                .map(|a| a.trim().to_string())
                .collect()
        })
        .unwrap_or_default()
    }

    /// Whether class entry `entry` is `start` or one of its ancestors, by
    /// exact entry name.
    pub(super) fn class_chain_has_entry(&self, start: &str, entry: &str) -> bool {
        let mut cur: Option<&str> = Some(start);
        let mut guard = 0;
        while let Some(c) = cur {
            guard += 1;
            if guard > 128 {
                break;
            }
            if c == entry || self.same_class_id(c, entry) {
                return true;
            }
            cur = self
                .module
                .classes
                .get(c)
                .and_then(|cd| cd.extends.as_deref());
        }
        false
    }

    /// Do `a` and `b` name the SAME class declaration (under possibly
    /// different scoped spellings) with the SAME specialization suffix?
    ///
    /// A class declared inside a scoped unit can be referred to as its scoped
    /// name (`test.wrap_c`) or its bare leaf (`wrap_c`), and the elaborator
    /// dually-keys both to an `ElaboratedClass` whose canonical `name` is the
    /// same. This node check lets a specialization-identity walk (used by the
    /// `$cast` dep-class and dep-typedef checks) join those spellings the way
    /// `class_is_a` already does, while preserving the specialization
    /// distinction: names with different `#(...)`/`<...>` suffixes stay
    /// distinct (a `wrap_c#(1)` is never the same class as `wrap_c#(2)`).
    fn same_class_id(&self, a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        let split = |s: &str| {
            if let Some(i) = s.find('#') {
                (s[..i].to_string(), Some(s[i..].to_string()))
            } else if let Some(i) = s.find('<') {
                let rest = &s[i..];
                let inner = rest
                    .strip_suffix('>')
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| rest.to_string());
                (s[..i].to_string(), Some(inner))
            } else {
                (s.to_string(), None)
            }
        };
        let (ba, sa) = split(a);
        let (bb, sb) = split(b);
        if sa != sb {
            return false;
        }
        match (self.module.classes.get(&ba).map(|x| x.name.clone()),
               self.module.classes.get(&bb).map(|x| x.name.clone())) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        }
    }

    /// Compare a value-parameter spec fragment (decimal or based literal,
    /// possibly negative) against the instance's stored value `sval` at
    /// `sval.width` (§8.25.1, #1798). Returns `None` if `t` is not a numeric
    /// literal.
    pub(super) fn spec_arg_matches_value(&self, t: &str, sval: &Value) -> Option<bool> {
        let dv = self.eval_spec_number(t, true).or_else(|| {
            self.fold_const_spec_frag(t, true)
                .and_then(|f| self.eval_spec_number(&f, true))
        })?;
        let resized = dv.resize(sval.width);
        Some(resized.to_u64() == sval.to_u64())
    }

    /// Split a possibly-specialized type name `"Class#(args)"` into
    /// `("Class", Some("args"))`. A bare `"Class"` yields
    /// `("Class", None)`. Used by `cast_type_ok` to recognize a type param
    /// bound to a value-parameterized specialization.
    pub(super) fn strip_class_specialization(s: &str) -> (String, Option<String>) {
        if let Some(idx) = s.find("#(") {
            let base = s[..idx].to_string();
            let rest = &s[idx + 2..];
            let args = rest.strip_suffix(')').unwrap_or(rest);
            (base, Some(args.to_string()))
        } else if let Some(idx) = s.find('#') {
            (s[..idx].to_string(), None)
        } else {
            (s.to_string(), None)
        }
    }

    /// Value-parameter specialization check for `$cast`. If `dest_class` has
    /// value parameters, the src instance (heap handle `src_handle`) and the
    /// dest's expected specialization must agree on every value param, else
    /// the cast fails (e.g. `$cast(me[special_comp#(2)], a1[#1])`). Returns
    /// `true` (permissive) when the comparison can't be determined — no
    /// value params, missing instance data, or no dest specialization text.
    pub(super) fn cast_value_params_ok(
        &self,
        dest_class: &str,
        spec_args_from_name: Option<&str>,
        dest: &Expression,
        src_handle: usize,
    ) -> bool {
        let cd = match self.module.classes.get(dest_class) {
            Some(c) => c.clone(),
            None => return true,
        };
        // Value-param names in declaration order (param_order minus type
        // params). param_order is serde-defaulted; reconstruct the legacy
        // value-first order for cached modules.
        let legacy_order: Vec<String>;
        let order: &[String] = if cd.param_order.is_empty()
            && !(cd.param_defaults.is_empty() && cd.type_param_names.is_empty())
        {
            legacy_order = cd
                .param_defaults
                .iter()
                .map(|(n, _)| n.clone())
                .chain(cd.type_param_names.iter().cloned())
                .collect();
            &legacy_order
        } else {
            &cd.param_order
        };
        let is_type_param = |n: &str| cd.type_param_names.iter().any(|t| t == n);
        let value_positions: Vec<(usize, &str)> = order
            .iter()
            .enumerate()
            .filter(|(_, n)| !is_type_param(n))
            .map(|(i, n)| (i, n.as_str()))
            .collect();
        if value_positions.is_empty() {
            return true;
        }
        // Dest specialization args: prefer the resolved name's `#(...)`
        // (type-param-dest case), else the dest var's declared type_args
        // (direct-decl case).
        let dest_args: Vec<String> = match spec_args_from_name {
            Some(a) => Self::split_spec_args(a)
                .into_iter()
                .map(|s| s.trim().to_string())
                .collect(),
            None => {
                let ExprKind::Ident(h) = &dest.kind else {
                    return true;
                };
                if h.path.len() != 1 {
                    return true;
                }
                let Some(ta) = self.var_type_args.get(&h.path[0].name.name) else {
                    return true;
                };
                let args: Vec<String> = ta
                    .iter()
                    .filter_map(|e| self.expr_to_spec_fragment(e).map(|s| s.trim().to_string()))
                    .collect();
                if args.is_empty() {
                    return true;
                }
                args
            }
        };
        let src_inst = match self.heap.get(src_handle).and_then(|o| o.as_ref()) {
            Some(i) => i,
            None => return true,
        };
        for (pos, vp) in &value_positions {
            let dfrag = match dest_args.get(*pos) {
                Some(s) => s.as_str(),
                None => continue,
            };
            let sval = match src_inst.get_unslotted_prop(vp) {
                Some(v) => v,
                None => continue,
            };
            // Compare the dest fragment (a literal) against the src value.
            let dfrag_t = dfrag.trim();
            if dfrag_t.is_empty() {
                continue;
            }
            let matches =
                if let Some(s) = dfrag_t.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                    sval.to_string() == *s
                } else if let Some(eq) = self.spec_arg_matches_value(dfrag_t, sval) {
                    eq
                } else {
                    true // non-literal fragment (e.g. a param name) → can't compare
                };
            if !matches {
                return false;
            }
        }
        true
    }

    /// Type-parameter specialization check for `$cast` (LRM 1800-2023 §8.25.1).
    /// Two distinct instantiations of a parameterized class are the SAME type
    /// iff their parameters are the same; distinct type arguments make the two
    /// instantiations DIFFERENT, unrelated types, so a `$cast` between them
    /// must FAIL even when the type arguments are subclasses/siblings of a
    /// common base or are unrelated builtin types.
    ///
    /// `uvm_config_wrapper::set` stores a `uvm_resource#(uvm_object_wrapper)`
    /// default sequence; the sequencer's `start_phase_sequence` does
    /// `$cast(sbr, rsrc)` with `sbr : uvm_resource#(uvm_sequence_base)`. Those
    /// are distinct instantiations (type params `uvm_object_wrapper` vs
    /// `uvm_sequence_base`), so the cast must FAIL and fall through to the
    /// `uvm_object_wrapper` branch that creates + starts the sequence. Before
    /// this check the cast only compared the base-class hierarchy (both are
    /// `uvm_resource`) and the value params (none), so it wrongly returned
    /// success, the sequence was never started, and its body messages never
    /// ran (message count 0).
    ///
    /// Mirrors `cast_value_params_ok`: for each TYPE param position the dest
    /// declares, the src instance's `type_bindings` must carry the same
    /// concrete type, else the cast fails. Permissive (`true`) when the
    /// comparison can't be determined (no type params, no dest args, or no src
    /// binding) — preserving the behaviour for non-specialized declarations.
    pub(super) fn cast_type_params_ok(
        &self,
        dest_class: &str,
        spec_args_from_name: Option<&str>,
        dest: &Expression,
        src_handle: usize,
    ) -> bool {
        let cd = match self.module.classes.get(dest_class) {
            Some(c) => c.clone(),
            None => return true,
        };
        if cd.type_param_names.is_empty() {
            return true; // no type params to compare
        }
        // parameter order: type and value params interleave. Reuse the legacy
        // order reconstruction exactly as the value-param checker does.
        let legacy_order: Vec<String>;
        let order: &[String] = if cd.param_order.is_empty()
            && !(cd.param_defaults.is_empty() && cd.type_param_names.is_empty())
        {
            legacy_order = cd
                .param_defaults
                .iter()
                .map(|(n, _)| n.clone())
                .chain(cd.type_param_names.iter().cloned())
                .collect();
            &legacy_order
        } else {
            &cd.param_order
        };
        let is_type_param = |n: &str| cd.type_param_names.iter().any(|t| t == n);
        let type_positions: Vec<(usize, String)> = order
            .iter()
            .enumerate()
            .filter(|(_, n)| is_type_param(n))
            .map(|(i, n)| (i, n.clone()))
            .collect();

        // Dest type-argument text: prefer the resolved name's `#(...)`
        // (type-param-dest case), else the dest var's declared type_args.
        let dest_args_text = match spec_args_from_name {
            Some(a) => Some(a.to_string()),
            None => {
                if let ExprKind::Ident(h) = &dest.kind {
                    if h.path.len() == 1 {
                        let dvar = &h.path[0].name.name;
                        self.var_type_args.get(dvar).and_then(|ta| {
                            let frags: Vec<String> = ta
                                .iter()
                                .filter_map(|e| self.expr_to_spec_fragment(e))
                                .collect();
                            if frags.is_empty() {
                                None
                            } else {
                                Some(frags.join(","))
                            }
                        })
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        };
        let dest_args: Vec<String> = match dest_args_text {
            Some(t) => Self::split_spec_args(&t)
                .into_iter()
                .map(|s| s.trim().to_string())
                .collect(),
            None => return true, // can't determine dest type args → permissive
        };
        let src_inst = match self.heap.get(src_handle).and_then(|o| o.as_ref()) {
            Some(i) => i,
            None => return true,
        };
        // Strip a `#(…)`/value-spec suffix and scope prefix for a canonical
        // type-argument comparison. Keep the argument's own type args intact
        // (they are part of the type's identity).
        fn canon(s: &str) -> String {
            s.trim()
                .split("::")
                .last()
                .unwrap_or_else(|| s.trim())
                .trim_matches('`')
                .to_string()
        }
        // A source class without parameters of its own binds the
        // destination's type parameters through its extends chain
        // (`class leaf extends pbase#(7, shortint)`), not on the object.
        let chain_args: Vec<String> = if self.class_is_parameterized(&src_inst.class_name) {
            Vec::new()
        } else {
            self.static_receiver_spec(&src_inst.class_name, dest_class)
                .map(|(_, sig)| {
                    Self::split_spec_args(&self.canonicalize_spec_sig(dest_class, &sig))
                        .into_iter()
                        .map(|a| a.trim().to_string())
                        .collect()
                })
                .unwrap_or_default()
        };
        // The base-class type parameter of a class whose base is a type
        // parameter was checked by entry (`cast_dep_spec_ok`): the source may
        // reach the destination's specialization at any level of its chain
        // (`wrap_c#(wrap_c#(d))` is a `wrap_c#(d)`), while its binding of the
        // name is the outermost one's.
        let dep_tp = self.dep_type_param(dest_class);
        for (pos, tp) in &type_positions {
            if dep_tp.as_deref() == Some(tp.as_str()) {
                continue;
            }
            let dfrag = match dest_args.get(*pos) {
                Some(s) => s.trim(),
                None => continue,
            };
            if dfrag.is_empty() {
                continue;
            }
            let sval = match src_inst
                .type_bindings()
                .get(tp)
                .or_else(|| chain_args.get(*pos).filter(|a| !a.is_empty()))
            {
                Some(v) => v,
                None => continue,
            };
            // A dest arg that is a bare TYPE-PARAM NAME of `dest_class` (e.g.
            // `this_type = pair#(T1,T2)` inside `pair` — the typedef was
            // recorded textually with the parameter names, not the concrete
            // specialization) is a PLACEHOLDER, not the actual type. Resolve
            // it to the concrete type bound in the current context (a method
            // of `pair#(txn,txn)` binds `T1`->`txn`); comparing the bare
            // name `T1` against the src instance's concrete `txn` would
            // wrongly fail every `$cast` to one's own `this_type`
            // (§8.25 two specializations === same iff their params are same).
            let dfrag_resolved = if cd.type_param_names.iter().any(|n| n == dfrag) {
                self.resolve_type_param_binding(dfrag)
                    .unwrap_or_else(|| dfrag.to_string())
            } else {
                dfrag.to_string()
            };
            let dfrag_resolved = dfrag_resolved.trim().to_string();
            // A typedef spelling and the class it stands for are the same
            // type (§6.18): the dest fragment may come from the
            // specialization signature's canonical spelling while the
            // instance binding records the source spelling (`gp_t` vs
            // `uvm_tlm_generic_payload`), or vice versa. Follow typedefs
            // on both sides before comparing.
            let dfrag_resolved = self
                .typedef_alias_frag(&dfrag_resolved)
                .unwrap_or(dfrag_resolved);
            let sval_resolved = self
                .typedef_alias_frag(sval)
                .unwrap_or_else(|| sval.to_string());
            // `virtual mon_if` and `virtual mon_if#(32)` are one type when
            // 32 is the interface's default parameter (IEEE 1800-2017
            // §25.9). Compare the canonical spelling the specialization entry
            // records.
            let vif_canon = |s: &str| -> String {
                match self.parse_vif_frag(s) {
                    Some((name, args, modport)) => self.canonical_vif_frag(&name, args, modport),
                    None => canon(s),
                }
            };
            if vif_canon(&dfrag_resolved) != vif_canon(&sval_resolved) {
                return false;
            }
        }
        true
    }

    /// The enclosing class while a static method runs (a null `this` on top
    /// of the method-context stack), for resolving bare method names.
    pub(super) fn static_class_context(&self) -> Option<String> {
        match self.this_stack.last() {
            Some(None) => self.class_context_stack.last().cloned().flatten(),
            _ => None,
        }
    }

    /// Find a class TASK method named `method` in `start_class` or an ancestor.
    /// Returns its declaration + the defining class name. Used by the process
    /// scheduler to INLINE a blocking method call so its internal waits
    /// (`forever @clk`, `#delay`, `wait`, sequence handshakes) suspend the
    /// process instead of spinning. Returns None for functions (they cannot
    /// consume time, so they keep the synchronous path) or unknown methods.
    /// The task `method` as declared on `start_class` or its nearest
    /// ancestor, with the declaring class. The method is `Task`-kind.
    pub(super) fn resolve_class_task(
        &self,
        start_class: &str,
        method: &str,
    ) -> Option<(Arc<crate::ast::decl::ClassMethod>, String)> {
        use crate::ast::decl::ClassMethodKind;
        let mut cur: Option<&str> = Some(start_class);
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            if let Some(m) = cd.methods.get(method) {
                if let ClassMethodKind::Task(_) = &m.kind {
                    let m = self.cached_class_method(cn, method)?;
                    return Some((m, cn.to_string()));
                }
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// Is `name` a static method of `class_name` or any ancestor?
    pub(super) fn is_static_method(&self, class_name: &str, name: &str) -> bool {
        let Some(cid) = self.exact_class_meta_id(class_name) else {
            return false;
        };
        let slot = self.intern_method_slot(name);
        if let Some(mslot) = slot
            && let Some(&cached) = self.is_static_method_memo.borrow().get(&(cid, mslot))
        {
            return cached;
        }
        // Whole-chain static-name set (frozen): a miss answers definitively.
        if !self.class_member_names().static_methods.contains(name) {
            if let Some(mslot) = slot {
                self.is_static_method_memo
                    .borrow_mut()
                    .insert((cid, mslot), false);
            }
            return false;
        }
        let mut cur: Option<&str> = Some(class_name);
        let mut found = false;
        while let Some(cname) = cur {
            if let Some(cd) = self.module.classes.get(cname) {
                if cd.static_methods.contains(name) {
                    found = true;
                    break;
                }
                cur = cd.extends.as_deref();
            } else {
                break;
            }
        }
        if let Some(mslot) = slot {
            self.is_static_method_memo
                .borrow_mut()
                .insert((cid, mslot), found);
        }
        found
    }

    /// Resolve the DECLARED (static) class of a receiver expression used for
    /// a static method call. Handles a plain variable (`req), a bare `this`,
    /// and a member chain rooted at a known object (`this.req`) — where the
    /// member's declared type comes from the owning class, not any runtime
    /// value (which may be null). This lets `uvm_create`'s `req.get_type()`
    /// resolve the `trans` wrapper even when the handle is null.
    pub(super) fn receiver_static_class(
        &self,
        expr: &Expression,
        runtime_handle: usize,
    ) -> Option<String> {
        use crate::ast::expr::ExprKind;
        // A live receiver: prefer its runtime class (covers derived objects).
        if runtime_handle != 0 {
            if let Some(cn) = self
                .heap
                .get(runtime_handle)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string())
            {
                return Some(cn);
            }
        }
        match &expr.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let name = &h.path[0].name.name;
                if name == "this" || name == "super" {
                    return None; // handled via builtin-dispatch elsewhere
                }
                let c = self.class_of_var(name);
                let th = self.this_stack.last().copied().flatten();
                let pt = th.and_then(|hh| self.prop_class_type(hh, name));
                // For a bare member of the current `this` object (`seq.get_type()`
                // where `seq` is a declared field of the running sequence), the
                // member's declared type from the object's class chain is
                // authoritative. `class_of_var` is only a loose heuristic for
                // locals/module vars and can drift to a base type (e.g. resolves
                // the `seq` field to `uvm_sequence_item`) — prefer the property
                // lookup when it resolves, else fall back to the var class.
                pt.or_else(|| c)
            }
            // `this.req.get_type()` (receiver = `this.req`) — resolve the
            // declared member type through the current `this` class.
            ExprKind::MemberAccess(bx_member_access25) => { let (base, member) = (&bx_member_access25.expr, &bx_member_access25.member); match &base.kind {
                // The parser spells the keyword receiver as `ExprKind::This`,
                // not as a one-segment `Ident("this")`; both spellings reach
                // here, so accept either.
                ExprKind::This => self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .and_then(|th| self.prop_class_type(th, &member.name)),
                ExprKind::Ident(b) if b.path.len() == 1 && b.path[0].selects.is_empty() => {
                    let bname = &b.path[0].name.name;
                    if bname == "this" || bname == "super" {
                        self.this_stack
                            .last()
                            .copied()
                            .flatten()
                            .and_then(|th| self.prop_class_type(th, &member.name))
                    } else {
                        // `s.req.getv()`: receiver `expr` = `s.req`. Resolve
                        // the base object `s` to its runtime handle and read
                        // the member's declared type off its class (with
                        // type-param binding), exactly like `this.req`.
                        let lv = self.local_stack.last().and_then(|m| m.get(bname));
                        let sh = lv
                            .and_then(|v| v.to_u64())
                            .map(|h| h as usize)
                            .or_else(|| self.eval_ident_handle(bname))
                            .filter(|&h| h != 0 && h < self.heap.len())
                            .unwrap_or(0);
                        if sh != 0 {
                            self.prop_class_type(sh, &member.name)
                        } else {
                            self.class_of_var(bname).and_then(|bc| {
                                self.prop_class_type_from_class(&bc, &member.name, None)
                            })
                        }
                    }
                }
                _ => None,
            } },
            _ => None,
        }
    }

    /// §8.25: the `(base, sig)` specialization a variable's DECLARED type
    /// names — a direct `C#(args)` (with named arguments normalized to
    /// positional order), or a typedef for a specialization. None for a
    /// plain class or an unresolvable type. Used to seed `current_spec`
    /// when a static method is dispatched through a null receiver whose
    /// declared type is specialized, so the method sees its type parameters.
    pub(super) fn spec_from_declared_type(&self, decl: &str) -> Option<(String, String)> {
        let cand = self
            .positional_spec_text(decl)
            .unwrap_or_else(|| decl.to_string());
        if let Some((b, s)) = self.extract_spec_from_string(&cand) {
            return Some((b, s));
        }
        let (b, s) = self.resolve_typedef_spec(decl)?;
        let full = format!("{}#({})", b, s);
        let norm = self.positional_spec_text(&full).unwrap_or(full);
        self.extract_spec_from_string(&norm)
    }

    /// §8.25: the specialization a NULL receiver's declared type names, for
    /// seeding `current_spec` around a static-method dispatch. A procedural
    /// local's `var_class_types` entry holds the BARE class name (its `#(...)`
    /// arguments live in `var_type_args`), so for a variable receiver
    /// `declared_class_own_spec` — which spells the declaration's own
    /// specialization — is authoritative; the declared-type TEXT fallback
    /// covers `this.member` property types that carry `base#(sig)` spellings.
    pub(super) fn spec_for_null_receiver(
        &self,
        var: Option<&str>,
        decl: &str,
    ) -> Option<(String, String)> {
        if let Some(v) = var {
            if let Some((_, Some(spec))) = self.declared_class_own_spec(v, None) {
                return Some(spec);
            }
        }
        self.spec_from_declared_type(decl)
    }

    /// §8.5/§8.25: reading a class HEADER value parameter or class-BODY
    /// localparam through a NULL handle resolves from the handle's DECLARED
    /// specialization (e.g. `vector #(3) v = null; v.WIDTH` is 3), the way a
    /// live object binds them as instance properties at construction. Value
    /// params are not instance-independent statics (a header param sits in
    /// `param_order`, not `static_properties`), and the active spec may name an
    /// unrelated caller class, so seed the active spec from the declared type
    /// and re-resolve. None when `head` is no declared class handle or `field`
    /// is no such member.
    pub(super) fn null_channel_member_value(&mut self, head: &str, field: &str) -> Option<Value> {
        let cn = self.class_of_var(head)?;
        let (base, _) = Self::strip_class_specialization(&cn);
        if !self.module.classes.contains_key(&base) {
            return None;
        }
        let spec = self.spec_for_null_receiver(Some(head), &cn)?;
        let saved = self.current_spec.replace(spec);
        let v = self.active_spec_param_value(&base, field);
        self.current_spec = saved;
        v
    }

    /// §8.8: the class prefix and actuals of a typed constructor call,
    /// `C::new` or `C::new(args)`, in any of the shapes it reaches the
    /// simulator in: the parser's `MemberAccess`, or a dotted `Ident`
    /// `[C, new]` once flattened, each bare or as the callee of a `Call`.
    /// A package-qualified `pkg::C::new` yields `C`, the name classes are
    /// kept under. `super.new` and `this.new` are not typed constructor
    /// calls.
    pub(crate) fn typed_ctor_call(e: &Expression) -> Option<(String, &[Expression])> {
        let (callee, args): (&Expression, &[Expression]) = match &e.kind {
            ExprKind::Call(bx_call1) => { let (func, args) = (&bx_call1.func, &bx_call1.args); (func, args.as_slice()) },
            _ => (e, &[]),
        };
        let prefix: String = match &callee.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && (2..=3).contains(&h.path.len())
                    && h.path.last().is_some_and(|s| s.name.name == "new")
                    && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                h.path[h.path.len() - 2].name.name.clone()
            }
            ExprKind::MemberAccess(bx_member_access26) if bx_member_access26.member.name == "new" => { let (expr, _member) = (&bx_member_access26.expr, &bx_member_access26.member); match &expr.kind {
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
                {
                    h.path[0].name.name.clone()
                }
                ExprKind::MemberAccess(bx_member_access27) if matches!(&bx_member_access27.expr.kind, ExprKind::Ident(p)
                        if p.root.is_none() && p.path.len() == 1 && p.path[0].selects.is_empty()) =>
                {let (_pkg, cls) = (&bx_member_access27.expr, &bx_member_access27.member);
                    cls.name.clone()
                }
                // §8.8: a parameterized typed constructor `Ext#(..)::new`
                // (`C#()::new` / `pkg::C#(w)::new`) parses with the
                // specialization inside the constructor's member access.
                // Render the canonical `Base#(args)` prefix so
                // `resolve_class_scope_prefix` reconstructs the default
                // (or given) specialization.
                ExprKind::Specialization(bx_specialization) => {let (base, type_args_text) = (&bx_specialization.base, &bx_specialization.type_args_text);
                    let bn = Self::leaf_ident_name(base)?;
                    format!(
                        "{}#({})",
                        bn,
                        Self::normalize_spec_ws(type_args_text)
                    )
                }
                _ => return None,
            } },
            _ => return None,
        };
        (prefix != "super" && prefix != "this").then_some((prefix, args))
    }

    /// §8.8: `lhs = C::new(...)` builds a `C`, whatever class `lhs` is
    /// declared with. `C` may be a class, a class type parameter, or a
    /// typedef of a class or of a specialization; a specialization
    /// constructs with its parameters active. None when `prefix` names no
    /// class scope or is a variable, so the caller keeps its other readings.
    pub(super) fn construct_typed_ctor(
        &mut self,
        prefix: &str,
        args: &[Expression],
    ) -> Option<Value> {
        if self
            .local_stack
            .last()
            .is_some_and(|m| m.contains_key(prefix))
            || self.signal_name_to_id.contains_key(prefix)
            || self.sig_contains_key(prefix)
        {
            return None;
        }
        if let Some(kind) = self.builtin_container_kind(prefix) {
            let typed = prefix.contains('#');
            let h = self.alloc_typed_container(kind, args, typed);
            return Some(Value::from_u64(h as u64, 32));
        }
        let (cls, spec) = self.resolve_class_scope_prefix(prefix)?;
        let class_def = self.module.classes.get(&cls).cloned()?;
        let saved = self.current_spec.clone();
        let active_spec = spec.map(|raw| {
            let sig = self.canonicalize_spec_sig(&cls, &raw);
            self.ensure_spec_statics(&cls, &sig);
            (cls.clone(), sig)
        });
        if let Some(ref sp) = active_spec {
            self.current_spec = Some(sp.clone());
        }
        let v = self.instantiate_class_in_scope(&class_def, args, None, Some(saved.clone()));
        self.current_spec = saved;
        Some(v)
    }

    /// `Name.method(args)` where `Name` names a CLASS-scope entity — the
    /// shared resolution for the AST member-call path and the compiled
    /// `Insn::CallStaticScoped` executor (class-perf Step 9h). Resolution
    /// order (mirrors the original inline block): an active type-parameter
    /// binding (possibly a `base#sig` specialization), an embedded
    /// specialization in the name itself, a plain class name, a
    /// parameterized typedef alias (§8.25.1), then a simple typedef alias
    /// (§6.18). `Name::new(...)` constructs explicitly. Returns None when
    /// nothing resolves (callers keep their fallback order).
    pub(super) fn exec_class_scope_static_call(
        &mut self,
        name: &str,
        mname: &str,
        args: &[Expression],
    ) -> Option<Value> {
        // §8.8: `T::new(...)` from compiled code (`CallStaticScoped`)
        // builds the class the prefix denotes; `exec_static_method`
        // never runs `new`, so the type-parameter branch below gave null.
        if mname == "new"
            && let Some(v) = self.construct_typed_ctor(name, args)
        {
            return Some(v);
        }
        // Type-parameter used as a class name: `Tregistry::get()`.

        if mname == "get_id" && self.builtin_container_kind(name) == Some("weak_reference") {
            return Some(self.weak_ref_get_id(args.first()));
        }
        // Resolve the type param to a concrete class/specialization
        // from the active spec before dispatching.
        if let Some(resolved) = self.resolve_type_param_binding(name) {
            if mname == "get_id" && self.builtin_container_kind(&resolved) == Some("weak_reference")
            {
                return Some(self.weak_ref_get_id(args.first()));
            }
            if let Some((base, sig)) = self.extract_spec_from_string(&resolved) {
                self.ensure_spec_statics(&base, &sig);
                let saved = self.current_spec.take();
                if let Some(cs) = &saved {
                    self.spec_scope_stack.push(cs.clone());
                }
                self.current_spec = Some((base.clone(), sig));
                let res = self.exec_static_method(&base, mname, args);
                let had_saved = saved.is_some();
                self.current_spec = saved;
                if had_saved {
                    self.spec_scope_stack.pop();
                }
                if let Some(v) = res {
                    return Some(v);
                }
            } else if self.module.classes.contains_key(&resolved) {
                if let Some(res) = self.exec_static_method(&resolved, mname, args) {
                    return Some(res);
                }
            }
        }
        if let Some((base, sig)) = self.extract_spec_from_string(name) {
            self.ensure_spec_statics(&base, &sig);
            let saved = self.current_spec.take();
            if let Some(cs) = &saved {
                self.spec_scope_stack.push(cs.clone());
            }
            self.current_spec = Some((base.clone(), sig));
            let res = self.exec_static_method(&base, mname, args);
            let had_saved = saved.is_some();
            self.current_spec = saved;
            if had_saved {
                self.spec_scope_stack.pop();
            }
            if let Some(v) = res {
                return Some(v);
            }
        } else if self.module.classes.contains_key(name) {
            if let Some(res) = self.exec_static_method(name, mname, args) {
                return Some(res);
            }
            // `ClassName::new(...)` — explicit constructor call.
            if mname == "new" {
                if let Some(cd) = self.module.classes.get(name).cloned() {
                    return Some(self.instantiate_class(&cd, args));
                }
            }
        }
        // §8.25.1 typedef specialization alias on the dot-access
        // form (see the flattened-path handler for details).
        if let Some((base, sig)) = self.resolve_typedef_spec(name) {
            self.ensure_spec_statics(&base, &sig);
            let saved = self.current_spec.take();
            if let Some(cs) = &saved {
                self.spec_scope_stack.push(cs.clone());
            }
            self.current_spec = Some((base.clone(), sig));
            let res = self.exec_static_method(&base, mname, args);
            let had_saved = saved.is_some();
            self.current_spec = saved;
            if had_saved {
                self.spec_scope_stack.pop();
            }
            if let Some(v) = res {
                return Some(v);
            }
        }
        // §6.18/§8.25.1: simple class typedef (no specialization
        // args) — `typedef base alias;` ... `alias::method()`.
        // `resolve_typedef_spec` skips these; resolve the alias
        // to its target class and dispatch.
        if let Some(resolved) = self.resolve_simple_typedef_class(name) {
            if let Some(res) = self.exec_static_method(&resolved, mname, args) {
                return Some(res);
            }
            if mname == "new" {
                if let Some(cd) = self.module.classes.get(&resolved).cloned() {
                    return Some(self.instantiate_class(&cd, args));
                }
            }
        }
        None
    }

    /// §8.23/§8.25: the class a class-scope prefix `name` (the `name` of
    /// `name::member`) denotes, with its specialization: a class TYPE
    /// PARAMETER bound through the active specialization or `this`, a
    /// `C#(..)` text, a parameterized typedef at module or class scope
    /// (§8.25.1), a plain class typedef (§6.18), or a class. The same
    /// resolution order `exec_class_scope_static_call` dispatches a call
    /// with. None when `name` names no class.
    pub(super) fn resolve_class_scope_prefix(
        &self,
        name: &str,
    ) -> Option<(String, Option<String>)> {
        let bound = self.resolve_type_param_binding(name);
        let n = bound.as_deref().unwrap_or(name);
        if let Some((b, s)) = self.extract_spec_from_string(n) {
            return Some((b, Some(s)));
        }
        if self.module.classes.contains_key(n) {
            return Some((n.to_string(), None));
        }
        if let Some((b, s)) = self.resolve_typedef_spec(n) {
            return Some((b, Some(s)));
        }
        self.resolve_simple_typedef_class(n)
            .filter(|c| self.module.classes.contains_key(c))
            .map(|c| (c, None))
    }

    /// §13.5.1/§8.25: the value of a parenthesis-free class-scope reference
    /// `name::member` whose prefix is not itself a class name (a type
    /// parameter, a typedef, a specialization; see
    /// `resolve_class_scope_prefix`). A no-argument static FUNCTION is a call
    /// with an empty argument list, so its value is the call's return; a
    /// value parameter or class localparam reads the specialization's
    /// value; a static property reads the specialization's cell. Everything
    /// runs with the prefix's specialization active, exactly as the
    /// parenthesised call does. None when `member` is none of these.
    pub(super) fn class_scope_root(mut expr: &Expression) -> Option<&str> {
        loop {
            match &expr.kind {
                ExprKind::MemberAccess(bx_member_access28) => { let inner = &bx_member_access28.expr; expr = inner },
            ExprKind::Paren(inner) => { expr = inner },
            ExprKind::Specialization(bx_specialization2) => { let inner = &bx_specialization2.base; expr = inner },
                ExprKind::Ident(h) => return h.path.first().map(|s| s.name.name.as_str()),
                _ => return None,
            }
        }
    }

    pub(super) fn class_scope_chain(expr: &Expression) -> Option<String> {
        match &expr.kind {
            ExprKind::Ident(h)
                if !h.path.is_empty() && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                Some(
                    h.path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join("::"),
                )
            }
            ExprKind::MemberAccess(bx_member_access29) => { let (expr, member) = (&bx_member_access29.expr, &bx_member_access29.member); Some(format!(
                "{}::{}",
                Self::class_scope_chain(expr)?,
                member.name
            )) },
            ExprKind::Specialization(bx_specialization3) => {let base = &bx_specialization3.base;
                Self::class_scope_chain(base)
             },
            ExprKind::Paren(base) => {
                Self::class_scope_chain(base)
             }
            _ => None,
        }
    }

    pub(super) fn class_scope_member_value(&mut self, name: &str, member: &str) -> Option<Value> {
        let (base, sig) = self.resolve_class_scope_prefix(name)?;
        let is_fn = self.is_static_method(&base, member)
            && self.class_parameterless_function(&base, member);
        let saved = sig.as_ref().map(|s| {
            self.ensure_spec_statics(&base, s);
            let saved = self.current_spec.replace((base.clone(), s.clone()));
            if let Some(cs) = &saved {
                self.spec_scope_stack.push(cs.clone());
            }
            saved
        });
        let v = if is_fn {
            self.exec_static_method(&base, member, &[])
        } else {
            sig.as_ref()
                .and_then(|_| self.resolve_value_param_in_current(member))
                .or_else(|| self.class_static_get(&base, member))
        };
        if let Some(saved) = saved {
            if saved.is_some() {
                self.spec_scope_stack.pop();
            }
            self.current_spec = saved;
        }
        v
    }

    /// §8.25: `C#(args)::P` / `C#(args)::LP` — a value parameter or class
    /// localparam of class `cls` read while `cls`'s own specialization is
    /// active (the stripped `Specialization` wrapper set it) takes that
    /// specialization's value, not the declared default the shared static
    /// cell holds. None when no specialization of `cls` is active or
    /// `member` is no parameter of it.
    pub(super) fn active_spec_param_value(&mut self, cls: &str, member: &str) -> Option<Value> {
        if !self.current_spec.as_ref().is_some_and(|(b, _)| b == cls) {
            return None;
        }
        let declares = self.module.classes.get(cls).is_some_and(|cd| {
            !cd.type_param_names.iter().any(|t| t == member)
                && (cd.param_order.iter().any(|p| p == member)
                    || cd.param_defaults.iter().any(|(n, _)| n == member))
        });
        if !declares {
            return None;
        }
        self.resolve_value_param_in_current(member)
    }

    /// Execute `ClassName::method(args)` — a static method call with no
    /// instance handle. Returns None if the method is not found.
    pub(super) fn exec_static_method(
        &mut self,
        class_name: &str,
        method_name: &str,
        args: &[Expression],
    ) -> Option<Value> {
        // A bare-scope call (`db::exists(...)`) binds the default
        // specialization when no relating one is active, so the body
        // shares statics with `db#()::`/`db#(int)::` and sees the default
        // type/value parameters. When the method is inherited from a
        // parameterized ancestor, the receiver's default specialization
        // mapped through its extends clause binds instead. Inside a
        // relating specialization (`C#(32)` calling `C::m()`) the current
        // specialization stays, per §8.25.1.
        let saved = if self.current_spec_relates_to(class_name)
            || self.lexical_context_is_a(class_name)
        {
            None
        } else {
            let declaring = {
                let mut cur = Some(class_name.to_string());
                let mut found = None;
                while let Some(cn) = cur {
                    let Some((has, parent)) = self
                        .module
                        .classes
                        .get(&cn)
                        .map(|cd| (cd.methods.contains_key(method_name), cd.extends.clone()))
                    else {
                        break;
                    };
                    if has {
                        found = Some(cn);
                        break;
                    }
                    cur = parent;
                }
                found
            };
            match declaring
                .as_deref()
                .and_then(|d| self.derive_static_spec(class_name, d))
            {
                Some((base, sig)) => {
                    self.ensure_spec_statics(&base, &sig);
                    let saved = self.current_spec.replace((base, sig));
                    if let Some(cs) = &saved {
                        self.spec_scope_stack.push(cs.clone());
                    }
                    Some(saved)
                }
                None => self.bind_bare_scope_spec(class_name),
            }
        };
        let v = self.exec_static_method_inner(class_name, method_name, args);
        self.restore_bare_scope_spec(saved);
        v
    }

    fn exec_static_method_inner(
        &mut self,
        class_name: &str,
        method_name: &str,
        args: &[Expression],
    ) -> Option<Value> {
        // Constructors (`new`) are never static — they always require an
        // instance to be allocated first. If we dispatch them through the
        // static path, the constructor body executes with `this`=0 (null),
        // writing `m_leaf_name`, `m_inst_id` etc. to the null handle so the
        // object is never properly initialised. All call-sites that need
        // constructor dispatch have an explicit `if m == "new" { instantiate }`
        // fallback, so returning None here lets them reach it.
        if method_name == "new" {
            return None;
        }
        if self.class_has_method(class_name, method_name)
            && !self.is_static_method(class_name, method_name)
        {
            // §8.23: inside a non-static method of `class_name` or of a
            // class derived from it, `Class::m()` names `Class`'s `m` on the
            // implicit `this`, bound non-virtually (like `super.m()`).
            let this_h = self.this_stack.last().copied().flatten().unwrap_or(0);
            let this_cls = self
                .heap
                .get(this_h)
                .and_then(|o| o.as_ref())
                .map(|i| i.class_name.to_string());
            if let Some(rt) = this_cls
                && this_h != 0
                && self.class_is_a(&rt, class_name)
            {
                let mut cur = Some(class_name.to_string());
                while let Some(cname) = cur {
                    let Some((has, parent)) = self
                        .module
                        .classes
                        .get(&cname)
                        .map(|cd| (cd.methods.contains_key(method_name), cd.extends.clone()))
                    else {
                        break;
                    };
                    if has {
                        return Some(self.exec_method_in_class_hierarchy(
                            this_h,
                            &cname,
                            method_name,
                            args,
                        ));
                    }
                    cur = parent.map(|p| p.split('#').next().unwrap_or(&p).to_string());
                }
            }
            // §8.4: a bare call in a method that runs with a null `this`
            // (a non-virtual method called through a null handle) is a call
            // through that null handle.
            if this_h == 0
                && self.this_stack.last().is_some_and(|t| *t == Some(0))
                && let Some(Some(ctx)) = self.class_context_stack.last().cloned()
                && self.class_is_a(&ctx, class_name)
            {
                return Some(
                    self.call_on_null_receiver(&ctx, method_name, args)
                        .unwrap_or_else(|| {
                            self.report_null_handle_call(method_name);
                            Value::zero(32)
                        }),
                );
            }
            // §8.10: anywhere else a class-scope `::` access names a STATIC
            // member; a non-static method reached this way has no instance.
            // The reference simulator rejects it; report it once, fatally.
            if self
                .nonstatic_scope_reported
                .insert((class_name.to_string(), method_name.to_string()))
            {
                let msg = format!(
                    "Illegal to access non-static method '{}' outside its class scope: {}::{} requires an instance",
                    method_name, class_name, method_name
                );
                self.emit_severity_text("Fatal", &msg);
                self.fatal_finish_number = Some(1);
                self.finished = true;
            }
            return Some(Value::zero(32));
        }
        let mut cur = Some(class_name.to_string());
        while let Some(cname) = cur {
            let Some((has_method, parent)) = self
                .module
                .classes
                .get(&cname)
                .map(|cd| (cd.methods.contains_key(method_name), cd.extends.clone()))
            else {
                break;
            };
            if has_method {
                // §8.25: a static reached through a CONCRETE receiver but
                // declared in a PARAMETERIZED ancestor (`ext1::ID()` where
                // `ext1 extends base#(ext1)`) has no `#(spec)` on the call and
                // no instance; seed current_spec from the receiver's extends
                // chain so the body's BARE static member keys per-
                // specialization. Generic: applies to any concrete receiver of
                // a parameterized method (`derive_static_spec` is the shared
                // path; this is its method-dispatch home).
                // Only seed when no relating specialization is active:
                // an explicit `C#(32)::m()` (or a null receiver declared
                // `C#(32)`) already carries its specialization, and the
                // bare-scope default derivation must not override it.
                if !self.current_spec_relates_to(&cname)
                    && let Some(spec) = self.derive_static_spec(class_name, &cname)
                {
                    let saved = self.current_spec.clone();
                    self.current_spec = Some(spec);
                    let v = self.exec_method_in_class_hierarchy(0, &cname, method_name, args);
                    self.current_spec = saved;
                    return Some(v);
                }
                let v = self.exec_method_in_class_hierarchy(0, &cname, method_name, args);
                return Some(v);
            }
            cur = parent;
        }
        None
    }

    /// §8.25: the specialization of an object built without one recorded
    /// (`C #(p::pkt_t) c; c = new();`), from its type-parameter bindings,
    /// when `method` is declared by the object's own class and that class has
    /// only type parameters. A static method called through the handle then
    /// sees the bound types (`T loc;` in it was unsized and had no members).
    fn type_bindings_spec(
        &self,
        handle: usize,
        class_name: &str,
        method: &str,
    ) -> Option<(String, String)> {
        let inst = self.heap.get(handle)?.as_ref()?;
        if inst.type_bindings().is_empty() {
            return None;
        }
        let origin = self.class_origin(&inst.class_name).to_string();
        let cd = self.module.classes.get(inst.class_name.as_str())?;
        if !cd.methods.contains_key(method)
            || self.class_origin(class_name) != origin
            || cd.param_order.is_empty()
            || cd
                .param_order
                .iter()
                .any(|p| !cd.type_param_names.contains(p))
        {
            return None;
        }
        let sig = cd
            .param_order
            .iter()
            .map(|p| inst.type_bindings().get(p).map(String::as_str))
            .collect::<Option<Vec<_>>>()?
            .join(",");
        Some((origin.clone(), self.canonicalize_spec_sig(&origin, &sig)))
    }

    /// §8.25 + §8.10: a static method called through an object handle
    /// (`c.depth()`) belongs to the object's specialization: `c` of type
    /// `St#(2)` runs `St#(2)::depth`, whose bare parameter `N` reads 2, not
    /// the default. The object carries its specialization in `spec`; for a
    /// method inherited from a parameterized ancestor the ancestor's binding
    /// is derived from it. A null handle (or an object built without a
    /// specialization) keeps the plain class dispatch.
    #[inline(never)]
    pub(super) fn exec_static_method_via_object(
        &mut self,
        class_name: &str,
        method_name: &str,
        args: &[Expression],
        handle: usize,
    ) -> Option<Value> {
        let spec = (handle != 0)
            .then(|| self.heap.get(handle).and_then(|o| o.as_ref()))
            .flatten()
            .and_then(|inst| inst.spec().cloned())
            .and_then(|(base, sig)| {
                // The class in the receiver's chain that declares the method.
                let mut cur = Some(class_name.to_string());
                let mut declaring = None;
                while let Some(cn) = cur {
                    let cd = self.module.classes.get(&cn)?;
                    if cd.methods.contains_key(method_name) {
                        declaring = Some(cn);
                        break;
                    }
                    cur = cd.extends.clone();
                }
                let declaring = declaring?;
                if self.class_origin(&declaring) == base {
                    Some((base, sig))
                } else {
                    self.inherited_method_spec(handle, &declaring)
                }
            });
        let spec = spec.or_else(|| self.type_bindings_spec(handle, class_name, method_name));
        match spec {
            Some(spec) => {
                let saved = std::mem::replace(&mut self.current_spec, Some(spec));
                // §8.25.1: the receiver already selected the declaring
                // class's specialization, even when it is an ancestor.
                let v = self.exec_static_method_inner(class_name, method_name, args);
                self.current_spec = saved;
                v
            }
            None => self.exec_static_method(class_name, method_name, args),
        }
    }

    /// Strip `Specialization` wrappers from the call/member shape so dispatch
    /// matching (which looks for Ident/MemberAccess chains) sees the same shape
    /// as before the `Specialization` AST node existed. The `#(...)` spec text
    /// is preserved in the original AST for per-spec static keying (handled at
    /// the static-dispatch sites); this only normalizes shape.
    pub(super) fn expr_has_specialization(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Specialization(_bx_specialization4) => { true },
            ExprKind::MemberAccess(bx_member_access30) => { let expr = &bx_member_access30.expr; Self::expr_has_specialization(expr) },
            _ => false,
        }
    }

    /// Extract `(base_class, sig)` from a `C#(params)::...` expression's
    /// `Specialization` node (the spec sits on the member/ident chain's base).
    pub(super) fn extract_call_spec(e: &Expression) -> Option<(String, String)> {
        match &e.kind {
            ExprKind::Specialization(bx_specialization5) => {let (base, type_args_text) = (&bx_specialization5.base, &bx_specialization5.type_args_text);
                // The specialized base may be a flat `Ident([pkg, Class])`
                // — or, when a package qualifier precedes the specialization,
                // a nested `MemberAccess(Ident([pkg]), Class)`. Both name the
                // same class; take the FINAL name either way — for the MA
                // chain that is the OUTERMOST member (the segment the
                // `#(...)` applies to), for the flat Ident its last segment
                // (`uvc::env#(virtual I)::create` must key on `env`).
                match &base.kind {
                    ExprKind::MemberAccess(bx_member_access31) => {let member = &bx_member_access31.member;
                        Some((member.name.clone(), type_args_text.clone()))
                    }
                    ExprKind::Ident(h) => h
                        .path
                        .last()
                        .map(|s| (s.name.name.clone(), type_args_text.clone())),
                    _ => None,
                }
            }
            ExprKind::MemberAccess(bx_member_access32) => { let expr = &bx_member_access32.expr; Self::extract_call_spec(expr) },
            _ => None,
        }
    }

    pub(super) fn strip_spec_shape(e: &Expression) -> Expression {
        match &e.kind {
            ExprKind::Specialization(bx_specialization6) => { let base = &bx_specialization6.base; Self::strip_spec_shape(base) },
            ExprKind::MemberAccess(bx_member_access33) => { let (expr, member) = (&bx_member_access33.expr, &bx_member_access33.member); Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(Self::strip_spec_shape(expr)),
                    member: member.clone(),
                    scoped: bx_member_access33.scoped,
                })),
                e.span,
            ) },
            _ => e.clone(),
        }
    }

    /// Flatten a `pkg::Class#(args)::m2::m1(...)` callee — written as a nested
    /// `MemberAccess(...MemberAccess(Ident(pkg) | Specialization of it, m2), m1)`
    /// because the mid-chain `#(args)` defeats the parser's flat-Ident
    /// flattening of `::` scope chains — into the equivalent flat
    /// `Ident([pkg, Class, m2, m1])`. Returns `None` unless every link is a
    /// bare select-free name and the flattened path has >= 3 segments — the
    /// shape only a `::` chain with a mid-chain specialization produces
    /// (plain dotted chains are guarded at the call site by the
    /// package/class check on the first segment).
    pub(super) fn flatten_scoped_member_chain(
        mut e: &Expression,
        last: &crate::ast::Identifier,
        last_scoped: bool,
    ) -> Option<Expression> {
        // Fast reject without allocating: 99.9% of MemberAccess callees are
        // `this.m()`, `obj.m()` (1-segment Ident), or `call().m()`, which have
        // < 3 segments or a non-Ident root.
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() < 2 => return None,
            ExprKind::MemberAccess(_bx_member_access34) => { },
            ExprKind::Specialization(_bx_specialization7) => { },
            ExprKind::Ident(_) => { }
            _ => return None,
        }
        let mut members: Vec<(&crate::ast::Identifier, bool)> = vec![(last, last_scoped)];
        let span = e.span;
        loop {
            match &e.kind {
                ExprKind::MemberAccess(bx_member_access35) => {let (expr, member) = (&bx_member_access35.expr, &bx_member_access35.member);
                    members.push((member, bx_member_access35.scoped));
                    e = expr;
                }
                ExprKind::Specialization(bx_specialization8) => {let base = &bx_specialization8.base;
                    e = base;
                }
                ExprKind::Ident(h) => {
                    if h.root.is_some()
                        || h.path.is_empty()
                        || h.path.len() + members.len() < 3
                        || h.path.iter().any(|s| !s.selects.is_empty())
                    {
                        return None;
                    }
                    let mut path: Vec<HierPathSegment> =
                        Vec::with_capacity(h.path.len() + members.len());
                    path.extend(h.path.iter().cloned());
                    path.extend(members.into_iter().rev().map(|(m, scoped)| {
                        HierPathSegment {
                            name: m.clone(),
                            selects: Vec::new(),
                            scoped,
                        }
                    }));
                    return Some(Expression::new(
                        ExprKind::Ident(Box::new(HierarchicalIdentifier {
                            root: None,
                            module_scoped: false,
                            path,
                            span,
                            cached_signal_id: crate::ast::cache::SignalCache::new(None),
                            cached_resolved_name: crate::ast::cache::NameCache::new(),
                            bound: crate::ast::binding::Bound::UNSET,
                        })),
                        span,
                    ));
                }
                _ => return None,
            }
        }
    }
}
