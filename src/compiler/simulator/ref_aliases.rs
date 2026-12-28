//! §13.5.2 `ref` formals aliased to storage that is not a plain module
//! variable: a class property and a hierarchical or member name.

use super::*;

/// Name prefix of the hidden module-scope handle variable that pins an
/// object while a `ref` formal is aliased to one of its properties. Its
/// value is the handle itself, so `<pin>.<prop>` names the property from any
/// scope through the ordinary variable-dot-property machinery.
const REF_PIN_PREFIX: &str = "__xz_ref_obj";

/// Alias storage prefix of a `static` class property, `<prefix><Class>::<p>`:
/// the class-scope name reaches the one shared cell from any scope (§8.9).
const REF_STATIC_PREFIX: &str = "__xz_ref_static:";

/// A scalar ref into an automatic frame, identified by activation and
/// lexical scope so forked processes address the same variable (§13.5.2).
const REF_FRAME_PREFIX: &str = "__xz_ref_frame:";

/// Alias storage prefix for a queue/dynamic-array element (`__xz_qref:<qname>\x1f<id>`),
/// preserving `ref` element identity across `push_front`/`insert`/`pop`/`delete` (§7.10.3).
pub(super) const REF_QELEM_PREFIX: &str = "__xz_qref:";

/// Alias storage prefix for a scalar AA element (`__xz_aref:<aname>\x1f<canon_key>`).
pub(super) const REF_AELEM_PREFIX: &str = "__xz_aref:";

/// `Simulator::ref_park_flags`: a task bound a formal with select metadata.
pub(super) const REF_PARK_META: u8 = 1;
/// ... an aliased leaf of a `ref` struct formal.
pub(super) const REF_PARK_LEAVES: u8 = 2;
/// ... a handle formal aliased to an element of an array.
pub(super) const REF_PARK_ELEMS: u8 = 4;

/// Alias-frame key whose value is the generation of the local frame that
/// owns the frame's aliased struct leaves (see `ref_frame_leaves`).
const REF_LEAF_FRAME_KEY: &str = "\u{1}leaf_frame";

impl Simulator {
    /// `(handle, property)` of an alias storage name that pins a property.
    pub(super) fn ref_pin_parts(storage: &str) -> Option<(usize, &str)> {
        let rest = storage.strip_prefix(REF_PIN_PREFIX)?;
        let (h, prop) = rest.split_once('.')?;
        Some((h.parse().ok()?, prop))
    }

    /// `(class, property)` of a static-property alias storage name.
    pub(super) fn ref_static_parts(storage: &str) -> Option<(&str, &str)> {
        storage.strip_prefix(REF_STATIC_PREFIX)?.split_once("::")
    }

    /// The two-segment identifier of a pinned (`<pin>.<prop>`) or static
    /// (`Class::prop`) storage name.
    pub(super) fn ref_pin_hier(
        storage: &str,
        span: crate::ast::Span,
    ) -> Option<crate::ast::expr::HierarchicalIdentifier> {
        let (pin, prop, scoped) = match Self::ref_static_parts(storage) {
            // §8.23: `Class::prop` storage is explicit scope resolution,
            // so a shadowing property named Class cannot divert it.
            Some((pin, prop)) => (pin, prop, true),
            None => {
                let (_, prop) = Self::ref_pin_parts(storage)?;
                (&storage[..storage.len() - prop.len() - 1], prop, false)
            }
        };
        let seg = |name: &str, scoped: bool| crate::ast::expr::HierPathSegment {
            name: crate::ast::Identifier {
                name: name.to_string(),
                span,
            },
            selects: Vec::new(),
            scoped,
        };
        Some(crate::ast::expr::HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path: vec![seg(pin, false), seg(prop, scoped)],
            span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })
    }

    /// Whether `storage` names an element of a fixed, dynamic, queue, or associative collection.
    pub(super) fn is_ref_elem_storage(storage: &str) -> bool {
        storage.ends_with(']')
            || Self::qref_parts(storage).is_some()
            || Self::aref_parts(storage).is_some()
    }

    /// Whether `name` is a class-handle formal of the running frame aliased
    /// to one ELEMENT of an array (`st` bound to `s[3]`). The storage
    /// spelling `s[3]` is not a variable's name, so a member path through
    /// the formal cannot be rewritten onto it; the frame slot is refreshed
    /// from the element instead and the member is reached through the
    /// handle it holds.
    pub(super) fn ref_elem_handle_formal(&self, name: &str) -> bool {
        self.ref_alias_stack
            .last()
            .and_then(|m| m.get(name))
            .is_some_and(|storage| Self::is_ref_elem_storage(storage))
            && self.frame_class_handle(name).is_some()
    }

    /// §13.5.2: alias storage of one leaf of a `ref` unpacked struct or
    /// union formal: the member of the actual it copies (`caller_leaf`),
    /// resolved in the CALLER's scope. A member of a property of a live
    /// object is pinned through the object; a member of module-visible
    /// storage is named by its flattened name. None keeps the copy.
    pub(super) fn ref_leaf_alias_target(&mut self, caller_leaf: &Expression) -> Option<String> {
        if let ExprKind::MemberAccess(bx_member_access) = &caller_leaf.kind
            && let Some(ClassAggRef::Unpacked { handle, key, .. }) =
                self.class_agg_member_parts(&bx_member_access.expr, &bx_member_access.member.name)
        {let (_expr, _member) = (&bx_member_access.expr, &bx_member_access.member);
            return (handle != 0).then(|| format!("{REF_PIN_PREFIX}{handle}.{key}"));
        }
        let root = Self::expr_root_first_seg(caller_leaf)?;
        // A struct of the caller's own frame (a local, or its own formal).
        if self
            .local_stack
            .last()
            .is_some_and(|f| f.contains_key(root) || f.contains_key(format!("{root}.").as_str()))
            || self
                .ref_binding_stack
                .last()
                .is_some_and(|m| m.contains_key(root))
            || self.this_stack.last().copied().flatten().is_some_and(|h| {
                self.heap.get(h).and_then(|o| o.as_ref()).is_some_and(|i| {
                    i.prop_keys().into_iter().any(|k| {
                        k.strip_prefix(root)
                            .is_some_and(|r| r.is_empty() || r.starts_with('.'))
                    })
                })
            })
        {
            return None;
        }
        let flat = self.flat_member_name(caller_leaf)?;
        let exists = |sim: &Self, n: &str| {
            sim.signal_name_to_id.contains_key(n) || sim.sig_contains_key(n)
        };
        if exists(self, &flat) {
            return Some(flat);
        }
        self.hint_scoped(&flat).filter(|s| exists(self, s))
    }

    /// The aliased struct leaves of the running frame, `(frame key,
    /// storage)`; empty unless the innermost alias frame belongs to the
    /// innermost local frame.
    fn ref_frame_leaves(&self) -> Vec<(String, String)> {
        let Some(m) = self.ref_alias_stack.last() else {
            return Vec::new();
        };
        let Some(owner) = m.get(REF_LEAF_FRAME_KEY) else {
            return Vec::new();
        };
        if self
            .local_gen_stack
            .last()
            .is_none_or(|g| g.to_string() != *owner)
        {
            return Vec::new();
        }
        m.iter()
            .filter(|(k, _)| k.as_str() != REF_LEAF_FRAME_KEY && k.contains('.'))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// The alias-frame entry that names the local frame owning the aliased
    /// struct leaves beside it.
    pub(super) fn ref_leaf_frame_marker(&self) -> Option<(String, String)> {
        Some((
            REF_LEAF_FRAME_KEY.to_string(),
            self.local_gen_stack.last()?.to_string(),
        ))
    }

    /// The running process is about to leave its frame (it parks, or the
    /// call returns): write every aliased struct leaf whose frame copy
    /// differs to the actual. A leaf write goes through at once; this
    /// covers the writers that fill the frame directly (a whole-struct
    /// assignment to the formal).
    pub(super) fn ref_frame_flush(&mut self) {
        if self.ref_park_flags & REF_PARK_LEAVES == 0 || !self.ref_redirect_possible() {
            return;
        }
        for (key, storage) in self.ref_frame_leaves() {
            let Some(v) = self.local_stack.last().and_then(|f| f.get(&key)).cloned() else {
                continue;
            };
            if self.ref_alias_peek(&storage).as_ref() != Some(&v) {
                self.ref_alias_write(&storage, &v);
            }
        }
    }

    /// The running process is back in its frame (it resumed, or a callee
    /// returned): the frame copies of the aliased struct leaves, and of the
    /// handle formals aliased to an element, take the actual's value, which
    /// another process may have written meanwhile.
    pub(super) fn ref_frame_refresh(&mut self) {
        if self.ref_park_flags & (REF_PARK_LEAVES | REF_PARK_ELEMS) == 0
            || !self.ref_redirect_possible()
        {
            return;
        }
        if self.ref_park_flags & REF_PARK_LEAVES != 0 {
            for (key, storage) in self.ref_frame_leaves() {
                if let Some(v) = self.ref_alias_peek(&storage)
                    && let Some(slot) = self
                        .local_stack
                        .last_mut()
                        .and_then(|f| f.make_mut().get_mut(&key))
                {
                    *slot = v;
                }
            }
        }
        if self.ref_park_flags & REF_PARK_ELEMS == 0 {
            return;
        }
        let handles: Vec<String> = self
            .ref_alias_stack
            .last()
            .map(|m| {
                m.iter()
                    .filter(|(_, s)| Self::is_ref_elem_storage(s))
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default();
        for name in handles {
            if self.frame_class_handle(&name).is_some() {
                self.ref_alias_refresh_slot(&name);
            }
        }
    }

    /// §7.8.7: an associative-array entry that does not exist is allocated
    /// when it is the actual of a `ref` argument, with the array's default
    /// or the element type's. Run in the caller's scope, before the element
    /// is frozen as the formal's storage.
    fn ref_alloc_assoc_actual(&mut self, arg: &Expression) {
        let ExprKind::Index { expr: base, index } = &arg.kind else {
            return;
        };
        let ExprKind::Ident(bh) = &base.kind else {
            return;
        };
        if bh.root.is_some() || bh.path.len() != 1 || !bh.path[0].selects.is_empty() {
            return;
        }
        let bname = bh.path[0].name.name.as_str();
        if !self.has_assoc_entry(bname)
            || self
                .local_stack
                .last()
                .is_some_and(|f| f.contains_key(bname))
            || self
                .ref_binding_stack
                .last()
                .is_some_and(|m| m.contains_key(bname))
        {
            return;
        }
        let Some(key) = self.eval_assoc_key(bname, index) else {
            return;
        };
        if self
            .assoc_table(bname)
            .is_some_and(|t| t.entries.contains_key(&key))
        {
            return;
        }
        let cell = format!("{}[{}]", bname, key.to_canon_string());
        if self.sig_contains_key(&cell) || self.signal_name_to_id.contains_key(cell.as_str()) {
            return;
        }
        let v = self.eval_expr(arg);
        let fitted = self.fit_assoc_elem_val(bname, v);
        self.assoc_set_scalar(bname, key, fitted);
    }

    pub(super) fn qref_parts(storage: &str) -> Option<(&str, u64)> {
        let rest = storage.strip_prefix(REF_QELEM_PREFIX)?;
        let (qname, id_str) = rest.split_once('\x1f')?;
        Some((qname, id_str.parse::<u64>().ok()?))
    }

    pub(super) fn aref_parts(storage: &str) -> Option<(&str, &str)> {
        storage.strip_prefix(REF_AELEM_PREFIX)?.split_once('\x1f')
    }

    pub(super) fn qref_live_cell(&self, qname: &str, id: u64) -> Option<String> {
        let pos = self
            .queue_elem_ids
            .get(qname)?
            .iter()
            .position(|&x| x == id)?;
        Some(format!("{}[{}]", qname, pos))
    }

    pub(super) fn ref_frame_parts(storage: &str) -> Option<(u64, Option<u64>, &str)> {
        let (generation, tail) = storage.strip_prefix(REF_FRAME_PREFIX)?.split_once(':')?;
        let (scope, name) = tail.split_once(':')?;
        let scope = if scope.is_empty() {
            None
        } else {
            Some(scope.parse().ok()?)
        };
        Some((generation.parse().ok()?, scope, name))
    }

    pub(super) fn ref_frame_alias_target(&self, frame: usize, name: &str) -> Option<String> {
        if self.static_local_names.contains(name) {
            return None;
        }
        let generation = *self.local_gen_stack.get(frame)?;
        let scope = Self::lookup_fork_local_scope(
            self.fork_local_scopes.get(&self.current_pid),
            &self.block_scope_saves,
            generation,
            name,
        )
        .map(|s| s.to_string())
        .unwrap_or_default();
        Some(format!("{REF_FRAME_PREFIX}{generation}:{scope}:{name}"))
    }

    fn ref_live_frame_index(&self, generation: u64, scope: Option<u64>, name: &str) -> Option<usize> {
        let frame = self.local_gen_stack.iter().position(|&g| g == generation)?;
        let actual_scope = Self::lookup_fork_local_scope(
            self.fork_local_scopes.get(&self.current_pid),
            &self.block_scope_saves,
            generation,
            name,
        );
        (actual_scope == scope).then_some(frame)
    }

    fn ref_write_frame(
        &mut self,
        generation: u64,
        scope: Option<u64>,
        name: &str,
        value: &Value,
    ) -> bool {
        let Some(i) = self.ref_live_frame_index(generation, scope, name) else {
            return false;
        };
        let is_string = self
            .task_frame_string_flag_at(i, name)
            .unwrap_or_else(|| self.p_local_is_string(name));
        let is_shortreal = !is_string && self.name_is_shortreal(name);
        let Some(slot) = self.local_stack[i].make_mut().get_mut(name) else {
            return false;
        };
        let fitted = if is_string {
            value.clone()
        } else if slot.is_real && is_shortreal {
            Value::from_f64(value.to_f64() as f32 as f64)
        } else if slot.is_real {
            Value::from_f64(value.to_f64())
        } else {
            let mut fitted = if value.is_real {
                Self::real_to_int(value.to_f64(), slot.width.max(1))
            } else {
                value.resize_for_assign(slot.width)
            };
            fitted.is_signed = slot.is_signed;
            fitted
        };
        if *slot == fitted {
            return false;
        }
        *slot = fitted.clone();

        // A suspended parent and its fork children hold copies of the same
        // frame generation. Publish through that identity at the write, so
        // a wait can see the new value before the ref task returns.
        if let Some(fork_pids) = self.fork_gen_pids.get(&generation) {
            let mut peers = fork_pids.clone();
            let mut pid = self.current_pid;
            while let Some(&parent) = self.process_parents.get(&pid) {
                if parent == pid {
                    break;
                }
                peers.insert(parent);
                pid = parent;
            }
            let mut published = false;
            for pid in peers {
                if pid == self.current_pid {
                    continue;
                }
                let Some(ctx) = self.process_contexts.get_mut(&pid) else {
                    continue;
                };
                let Some(j) = ctx.local_gen_stack.iter().position(|&g| g == generation) else {
                    continue;
                };
                let peer_scope = Self::lookup_fork_local_scope(
                    self.fork_local_scopes.get(&pid),
                    &ctx.block_scope_saves,
                    generation,
                    name,
                );
                if peer_scope != scope {
                    continue;
                }
                if let Some(peer) = ctx.local_stack[j].make_mut().get_mut(name) {
                    *peer = fitted.clone();
                    published = true;
                    if let Some(base) = self.fork_baselines.get_mut(&pid)
                        && let Some(slot) = Arc::make_mut(base).get_mut(j)
                            .and_then(|frame| frame.make_mut().get_mut(name))
                    {
                        *slot = fitted.clone();
                    }
                }
            }
            if let Some(base) = self.fork_baselines.get_mut(&self.current_pid)
                && let Some(slot) = Arc::make_mut(base).get_mut(i)
                    .and_then(|frame| frame.make_mut().get_mut(name))
            {
                *slot = fitted;
            }
            if published && (!self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty()) {
                self.promote_condition_waiters_for_names(&[name.to_owned()]);
            }
        }
        true
    }

    /// Current value of an aliased formal's storage, read without running
    /// any code (`&self` paths: a method receiver, a member write's handle).
    pub(super) fn ref_alias_peek(&self, storage: &str) -> Option<Value> {
        if let Some((generation, scope, name)) = Self::ref_frame_parts(storage) {
            let frame = self.ref_live_frame_index(generation, scope, name)?;
            return self.local_stack[frame].get(name).cloned();
        }
        if let Some((qname, id)) = Self::qref_parts(storage) {
            if let Some(cell) = self.qref_live_cell(qname, id) {
                return self.get_signal_value_by_name(&cell);
            }
            return self.detached_qref_vals.get(&id).cloned();
        }
        if let Some((aname, canon)) = Self::aref_parts(storage) {
            return self.assoc_get_by_canon(aname, canon);
        }
        if let Some((class, prop)) = Self::ref_static_parts(storage) {
            let key = self.static_prop_key(class, prop)?;
            return self.class_statics.get(&key).cloned();
        }
        match Self::ref_pin_parts(storage) {
            Some((h, prop)) => self
                .heap
                .get(h)
                .and_then(|o| o.as_ref())
                .and_then(|inst| inst.read_prop(prop).cloned()),
            None => self.get_signal_value_by_name(storage),
        }
    }

    /// §13.5.2: read the storage an aliased `ref` formal names.
    pub(super) fn ref_alias_read(&mut self, storage: &str) -> Option<Value> {
        if Self::qref_parts(storage).is_some()
            || Self::aref_parts(storage).is_some()
            || Self::ref_frame_parts(storage).is_some()
        {
            return self.ref_alias_peek(storage);
        }
        // A pinned instance property is read straight from its object.
        if Self::ref_pin_parts(storage).is_some() {
            return self.ref_alias_peek(storage);
        }
        // §8.23: a static-property alias reads the class-scope cell
        // directly (seeding it), never a shadowing property's member.
        if let Some((class, prop)) = Self::ref_static_parts(storage) {
            let (class, prop) = (class.to_string(), prop.to_string());
            return self.class_static_get(&class, &prop);
        }
        match Self::ref_pin_hier(storage, crate::ast::Span::dummy()) {
            Some(h) => {
                let e = Expression::new(ExprKind::Ident(Box::new(h)), crate::ast::Span::dummy());
                Some(self.eval_expr(&e))
            }
            None => self.get_signal_value_by_name(storage),
        }
    }

    /// §13.5.2: write the storage an aliased `ref` formal names; true when
    /// the value changed.
    pub(super) fn ref_alias_write(&mut self, storage: &str, val: &Value) -> bool {
        if let Some((generation, scope, name)) = Self::ref_frame_parts(storage) {
            return self.ref_write_frame(generation, scope, name, val);
        }
        if let Some((qname, id)) = Self::qref_parts(storage) {
            if let Some(cell) = self.qref_live_cell(qname, id) {
                let prev = self.get_signal_value_by_name(&cell);
                let fitted = self.fit_queue_push_elem(qname, val.clone());
                let changed = prev.as_ref() != Some(&fitted);
                self.set_signal_value_by_name(&cell, fitted);
                if changed {
                    self.touch_queue(qname);
                }
                return changed;
            }
            let prev = self.detached_qref_vals.get(&id).cloned();
            let fitted = self.fit_queue_push_elem(qname, val.clone());
            let changed = prev.as_ref() != Some(&fitted);
            self.detached_qref_vals.insert(id, fitted);
            return changed;
        }
        if let Some((aname, canon)) = Self::aref_parts(storage) {
            let fitted = self.fit_assoc_elem_val(aname, val.clone());
            let key = self
                .assoc_table(aname)
                .and_then(|t| t.entries.keys().find(|k| k.to_canon_string() == canon).cloned());
            if let Some(ak) = key {
                let changed = self.assoc_set_scalar(aname, ak, fitted);
                if changed {
                    self.touch_queue(aname);
                }
                return changed;
            }
        }
        if let Some((h, prop)) = Self::ref_pin_parts(storage) {
            let prop = prop.to_string();
            let changed = self.set_prop_if_changed(h, &prop, val.clone());
            // A process parked on the property (`wait (h.p == v)`) rechecks.
            if changed
                && (!self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty())
                && let Some(hier) = Self::ref_pin_hier(storage, crate::ast::Span::dummy())
            {
                let pin = Expression::new(
                    ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                        path: hier.path[..1].to_vec(),
                        ..hier.clone()
                    })),
                    crate::ast::Span::dummy(),
                );
                let lhs = Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(pin),
                        member: hier.path[1].name.clone(),
                        scoped: false,
                    })),
                    crate::ast::Span::dummy(),
                );
                self.check_condition_waiters_for_write(&lhs);
            }
            return changed;
        }
        if let Some(hier) = Self::ref_static_parts(storage)
            .and_then(|_| Self::ref_pin_hier(storage, crate::ast::Span::dummy()))
        {
            let prev = self.ref_alias_peek(storage);
            let lhs = Expression::new(ExprKind::Ident(Box::new(hier)), crate::ast::Span::dummy());
            self.assign_value(&lhs, val);
            return prev != self.ref_alias_peek(storage);
        }
        // §13.5.2, §23.3.3: the store reaches the variable behind a forced
        // port before the compare with the table (see `note_port_store`).
        if !self.forced_signals.is_empty()
            && let Some(&id) = self.signal_name_to_id.get(storage)
            && self.forced_signals.contains_key(&id)
        {
            let whole = val.resize(self.signal_widths[id]);
            self.note_port_store(id, 0, &whole, None);
        }
        let prev = self.get_signal_value_by_name(storage);
        self.set_signal_value_by_name(storage, val.clone());
        prev.as_ref() != self.get_signal_value_by_name(storage).as_ref()
    }

    /// `event` rewritten onto the actual when one of its terms is a `ref`
    /// formal aliased to a pinned property (the class-property waits take
    /// it from there; a signal sensitivity has nothing to watch).
    pub(super) fn ref_event_on_pinned_prop(&self, event: &EventControl) -> Option<EventControl> {
        if !self.ref_redirect_possible() {
            return None;
        }
        let ev = self.ref_event_control(event)?;
        let pinned = |e: &Expression| {
            let mut e = e;
            loop {
                match &e.kind {
                    ExprKind::Paren(x) => { e = x },
            ExprKind::Index { expr: x, .. } => { e = x },
            ExprKind::RangeSelect(bx_range_select) => { let x = &bx_range_select.expr; e = x },
            ExprKind::MemberAccess(bx_member_access1) => { let x = &bx_member_access1.expr; e = x },
                    ExprKind::Ident(h) => {
                        return h
                            .path
                            .first()
                            .is_some_and(|s| s.name.name.starts_with(REF_PIN_PREFIX));
                    }
                    _ => return false,
                }
            }
        };
        let any = match &ev {
            EventControl::HierIdentifier(e) => pinned(e),
            EventControl::EventExpr(terms) => terms.iter().any(|t| pinned(&t.expr)),
            _ => false,
        };
        any.then_some(ev)
    }

    /// The current value of the storage the `ref` formal `base` is aliased
    /// to (a packed struct's member is read and written through it).
    pub(super) fn ref_alias_base_value(&self, base: &str) -> Option<Value> {
        if !self.ref_redirect_possible() {
            return None;
        }
        let storage = self.ref_alias_stack.last()?.get(base)?;
        if storage == base {
            return None;
        }
        self.ref_alias_peek(storage)
    }

    /// Write `val` through the `ref` formal `base` to its actual, refreshing
    /// the frame copy.
    pub(super) fn ref_alias_store_base(&mut self, base: &str, val: &Value) {
        let Some(storage) = self
            .ref_alias_stack
            .last()
            .and_then(|m| m.get(base))
            .cloned()
        else {
            return;
        };
        if let Some(slot) = self
            .local_stack
            .last_mut()
            .and_then(|f| f.make_mut().get_mut(base))
        {
            *slot = val.clone();
        }
        self.ref_alias_write(&storage, val);
    }

    /// Refresh the frame copy of the aliased `ref` formal `name` from the
    /// storage it names, for the by-name paths that read the frame.
    pub(super) fn ref_alias_refresh_slot(&mut self, name: &str) {
        let Some(storage) = self
            .ref_alias_stack
            .last()
            .and_then(|m| m.get(name))
            .filter(|s| s.as_str() != name)
            .cloned()
        else {
            return;
        };
        if !self
            .local_stack
            .last()
            .is_some_and(|f| f.contains_key(name))
        {
            return;
        }
        if let Some(v) = self.ref_alias_read(&storage)
            && let Some(slot) = self
                .local_stack
                .last_mut()
                .and_then(|f| f.make_mut().get_mut(name))
        {
            *slot = v;
        }
    }

    /// §13.5.2: alias storage for a `ref` actual that `ref_alias_target`
    /// cannot freeze by itself, resolved in the CALLER's scope (before the
    /// callee's frame exists): a property of a live object (`h.p`,
    /// `o.in.p`, `this.p`, a bare property of `this`), and a hierarchical or
    /// struct-member name of module-visible storage (`u_sub.v`, `s.f`).
    /// Formals with unpacked dimensions or an unpacked aggregate type keep
    /// their copy-in/copy-out machinery.
    pub(super) fn ref_scope_alias_target(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        arg: &Expression,
    ) -> Option<String> {
        if !port.dimensions.is_empty() || self.ref_formal_is_unpacked_aggregate(&port.data_type) {
            return None;
        }
        let mut arg = arg;
        while let ExprKind::Paren(inner) = &arg.kind {
            arg = inner;
        }
        if self.has_any_assoc_arrays() {
            self.ref_alloc_assoc_actual(arg);
        }
        if let ExprKind::Index { expr, index } = &arg.kind {
            let store = self.handle_member_array_name(expr).or_else(|| self.expr_assoc_name(expr))?;
            let (handle, member) = store.split_once('#')?;
            let handle = handle.parse::<usize>().ok()?;
            let class = self.class_prop_declarer(handle, member)?;
            if !class.array_properties.contains_key(member)
                && !class.queue_properties.contains_key(member)
            {
                return None;
            }
            let size = class.queue_properties.contains_key(member).then(|| self.get_queue_size(&store));
            if let Some(size) = size {
                self.dollar_bound.push(size as i64 - 1);
            }
            let idx = self.eval_expr(index).to_index();
            if size.is_some() {
                self.dollar_bound.pop();
            }
            let idx = idx?;
            if size.is_some_and(|n| idx < 0 || idx as u64 >= n) {
                return None;
            }
            let cell = format!("{store}[{idx}]");
            if class.queue_properties.contains_key(member) {
                let sz = size.unwrap_or_else(|| self.get_queue_size(&store)) as usize;
                let id = self.ensure_queue_elem_ids(&store, sz)[idx as usize];
                return Some(format!("{}{}\x1f{}", REF_QELEM_PREFIX, store, id));
            }
            return self.get_signal_value_by_name(&cell).map(|_| cell);
        }
        // §8.23: a qualified static ref actual aliases the class cell.
        if let ExprKind::MemberAccess(access) = &arg.kind
            && access.scoped
            && let ExprKind::Ident(h) = &access.expr.kind
            && h.path.len() == 1
            && self.module.classes.contains_key(&h.path[0].name.name)
        {
            return self.ref_static_alias_target(&h.path[0].name.name, &access.member.name);
        }
        let (handle, prop): (usize, &str) = match &arg.kind {
            ExprKind::MemberAccess(bx_member_access2) => { let (expr, member) = (&bx_member_access2.expr, &bx_member_access2.member); match self.eval_handle_expr(expr) {
                Some(h) => (h, member.name.as_str()),
                // A member of an element of an instance array
                // (`u_ifa[1].iv`) parses as a member access too.
                None => {
                    return self.ref_leaf_alias_target(arg).filter(|flat| {
                        !(self.has_array_entry(flat.as_str())
                            || self.has_dynamic_array(flat)
                            || self.has_queue_var(flat)
                            || self.has_assoc_entry(flat))
                    });
                }
            } },
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() >= 2
                    && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                if h.path.iter().any(|s| !s.selects.is_empty()) {
                    return self.ref_hier_alias_target(h);
                }
                // `C::p`: a static property named through its class.
                if h.path.len() == 2
                    && self.module.classes.contains_key(&h.path[0].name.name)
                    && (h.path[1].scoped
                        || !self
                            .local_stack
                            .last()
                            .is_some_and(|f| f.contains_key(&h.path[0].name.name)))
                {
                    let class = h.path[0].name.name.clone();
                    return self.ref_static_alias_target(&class, &h.path[1].name.name);
                }
                let prefix = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), arg.span);
                match self.eval_handle_expr(&prefix).filter(|&x| x != 0) {
                    Some(x) => (x, h.path.last()?.name.name.as_str()),
                    None => return self.ref_hier_alias_target(h),
                }
            }
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                // A local or formal of the caller (chained refs included) is
                // `ref_alias_target`'s to decide.
                if self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(name))
                    || self
                        .ref_binding_stack
                        .last()
                        .is_some_and(|m| m.contains_key(name))
                {
                    return None;
                }
                (self.this_stack.last().copied().flatten()?, name)
            }
            _ => return None,
        };
        if handle == 0 {
            return None;
        }
        let inst = self.heap.get(handle).and_then(|o| o.as_ref())?;
        // A name some class of the chain redeclares, or whose nearest
        // declaration is a constant, keeps the copy path (see
        // `ref_name_redeclared`).
        if self.ref_name_redeclared(&inst.class_name, prop)
            || self.nearest_decl_is_constant(&inst.class_name, prop)
        {
            return None;
        }
        if self.member_is_static_prop(&inst.class_name, prop) {
            let class = inst.class_name.to_string();
            return self.ref_static_alias_target(&class, prop);
        }
        if !inst.contains_prop(prop)
            || (self.shadowed_prop_mask != 0 && self.prop_maybe_shadowed(prop))
        {
            return None;
        }
        Some(format!("{REF_PIN_PREFIX}{handle}.{prop}"))
    }

    /// Whether more than one class of `class`'s chain declares `name` (a
    /// property, or a constant hiding one, §8.14): which one the actual means
    /// depends on the reference's declared type, so it keeps the copy path.
    fn ref_name_redeclared(&self, class: &str, name: &str) -> bool {
        let mut seen = 0;
        let mut cur = Some(class);
        while let Some(c) = cur {
            let Some(cd) = self.module.classes.get(c) else {
                break;
            };
            if cd.properties.contains_key(name)
                || cd.property_types.contains_key(name)
                || cd.param_defaults.iter().any(|(n, _)| n == name)
            {
                seen += 1;
            }
            cur = cd.extends.as_deref();
        }
        seen > 1
    }

    /// The storage name of the static property `prop` of `class` (or of the
    /// ancestor declaring it); None for a parameterized class, whose statics
    /// are per specialization.
    fn ref_static_alias_target(&self, class: &str, prop: &str) -> Option<String> {
        let mut cur = Some(class.to_string());
        while let Some(c) = cur {
            let cd = self.module.classes.get(&c)?;
            if !cd.param_order.is_empty()
                || !cd.type_param_names.is_empty()
                || cd.param_defaults.iter().any(|(n, _)| n == prop)
            {
                return None;
            }
            if cd.static_properties.contains(prop) {
                self.static_prop_key(&c, prop)?;
                return Some(format!("{REF_STATIC_PREFIX}{c}::{prop}"));
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// A hierarchical or dotted actual (`u_sub.v`, `pkg::v`, `s.f`) whose
    /// flattened name is module-visible scalar storage.
    fn ref_hier_alias_target(
        &mut self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<String> {
        let head = h.path[0].name.name.as_str();
        // A struct local of the caller lives in its frame.
        if self
            .local_stack
            .last()
            .is_some_and(|f| f.contains_key(head) || f.contains_key(format!("{head}.").as_str()))
            || self
                .ref_binding_stack
                .last()
                .is_some_and(|m| m.contains_key(head))
        {
            return None;
        }
        let flat = self.resolve_hier_name(h).into_owned();
        if self.has_array_entry(flat.as_str())
            || self.has_dynamic_array(&flat)
            || self.has_queue_var(&flat)
            || self.has_assoc_entry(&flat)
        {
            return None;
        }
        (self.signal_name_to_id.contains_key(flat.as_str()) || self.sig_contains_key(&flat))
            .then_some(flat)
    }

    /// Whether a formal's declared type is an unpacked struct or union, which
    /// binds member-wise into the callee's frame.
    fn ref_formal_is_unpacked_aggregate(&self, dt: &crate::ast::types::DataType) -> bool {
        use crate::ast::types::DataType;
        let mut cur = dt;
        for _ in 0..8 {
            match cur {
                // An untagged union is one piece of storage (§7.3).
                DataType::Struct(s) => return Self::spreads_member_wise(s),
                DataType::TypeReference {
                    name, dimensions, ..
                } => {
                    if !dimensions.is_empty() {
                        return true;
                    }
                    match self.module.typedef_types.get(&name.name.name) {
                        Some(next) => cur = next,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
        false
    }

    fn ref_storage_owner(storage: &str) -> Option<usize> {
        Self::ref_pin_parts(storage).map(|(handle, _)| handle).or_else(|| {
            if let Some(store) = Self::qref_parts(storage)
                .map(|(q, _)| q)
                .or_else(|| Self::aref_parts(storage).map(|(a, _)| a))
            {
                let (handle, _) = store.split_once('#')?;
                return handle.parse().ok();
            }
            let (handle, member) = storage.split_once('#')?;
            member.ends_with(']').then(|| handle.parse().ok()).flatten()
        })
    }

    /// Create (or count one more user of) the pin of every pinned storage in
    /// a callee's alias frame.
    pub(super) fn ref_pins_acquire(&mut self, frame: &HashMap<String, String>) {
        for storage in frame.values() {
            if let Some((queue, id)) = Self::qref_parts(storage) {
                self.qref_users
                    .entry(id)
                    .or_insert_with(|| (queue.to_string(), 0))
                    .1 += 1;
            }
            if let Some(h) = Self::ref_storage_owner(storage) {
                let pin = format!("{REF_PIN_PREFIX}{h}");
                let n = self.ref_pin_users.entry(h).or_insert(0);
                *n += 1;
                if *n == 1 {
                    self.sig_insert(pin, Value::from_u64(h as u64, 32));
                }
            }
        }
    }

    /// Drop one user of every pin a popped alias frame named; the last user
    /// removes the pin, so it does not keep its object alive.
    pub(super) fn ref_pins_release(&mut self, frame: &HashMap<String, String>) {
        for storage in frame.values() {
            if let Some((queue, id)) = Self::qref_parts(storage) {
                self.qref_release(queue, id);
            }
            if let Some(h) = Self::ref_storage_owner(storage) {
                let pin = format!("{REF_PIN_PREFIX}{h}");
                if let Some(n) = self.ref_pin_users.get_mut(&h) {
                    *n -= 1;
                    if *n == 0 {
                        self.ref_pin_users.remove(&h);
                        self.sig_remove(&pin);
                    }
                }
            }
        }
    }

    /// Drop one frame's alias of queue element `id` (§7.10.3). The last one
    /// lets the element's detached value go, and once no element of `queue`
    /// is aliased its identity tracking stops, so a churned queue neither
    /// keeps popped values (and the objects they hold) nor tracks ids.
    fn qref_release(&mut self, queue: &str, id: u64) {
        let Some(entry) = self.qref_users.get_mut(&id) else {
            return;
        };
        entry.1 -= 1;
        if entry.1 > 0 {
            return;
        }
        self.qref_users.remove(&id);
        self.detached_qref_vals.remove(&id);
        if !self.qref_users.values().any(|(q, _)| q == queue) {
            class_metadata!(self.queue_elem_ids, remove(queue));
        }
    }

    /// §13.5.2 (#1867): whether a `ref` formal uses scalar binding rather than
    /// dedicated aggregate/virtual-interface/event formal machinery.
    pub(super) fn ref_formal_scalar_bound(&self, port: &crate::ast::decl::FunctionPort) -> bool {
        if !port.dimensions.is_empty()
            || self.is_event_data_type(&port.data_type)
            || self.port_is_assoc_array(port)
            || self.is_virtual_iface_type(&port.data_type)
            || self.ref_formal_is_unpacked_aggregate(&port.data_type)
        {
            return false;
        }
        if let crate::ast::types::DataType::TypeReference { name, .. } = &port.data_type {
            let mut key = name.qualified();
            if name.scopes.is_empty()
                && let Some(bound) = self.resolve_type_param_binding(&name.name.name)
            {
                if bound.starts_with("virtual ")
                    || self.module.interfaces.contains(&bound)
                    || self.module.typedef_unpacked_dims.contains_key(&bound)
                {
                    return false;
                }
                if let Some(dt) = self.module.typedef_types.get(&bound)
                    && (self.ref_formal_is_unpacked_aggregate(dt)
                        || self.is_virtual_iface_type(dt))
                {
                    return false;
                }
                key = bound;
            }
            if self.module.typedef_unpacked_dims.contains_key(&key)
                || self.module.typedef_unpacked_dims.contains_key(&name.name.name)
            {
                return false;
            }
        }
        true
    }

    /// §13.5.2 (#1867): resolve a function or class-method `ref` actual to the
    /// caller's storage key (module/package/child variable, unpacked-struct
    /// member, fixed/dynamic/queue/assoc array element, class property, static
    /// class property, or chained `ref` formal).
    pub(super) fn ref_call_alias_target(
        &mut self,
        port: &crate::ast::decl::FunctionPort,
        arg: &Expression,
    ) -> Option<String> {
        if !self.ref_formal_scalar_bound(port) {
            return None;
        }
        self.ref_scope_alias_target(port, arg)
            .or_else(|| self.ref_alias_target_at(arg, 0))
    }

    /// §13.5.2 (#1867): whether running a compiled copy-in/copy-out function or
    /// class-method body with aliased `ref` formals is observationally
    /// indistinguishable from direct by-reference aliasing.
    pub(super) fn ref_copy_is_exact(
        &self,
        aliases: &HashMap<String, String>,
        output_bindings: &[(String, Expression)],
        default_outs: &[(String, Expression)],
        class_name: Option<&str>,
        body: &[&crate::ast::stmt::Statement],
    ) -> bool {
        if aliases.is_empty() {
            return true;
        }
        let mut storages: HashSet<&str> = HashSet::default();
        // The caller's automatic variables: an actual can name one, the
        // callee's body can't.
        let mut frame_vars: HashSet<&str> = HashSet::default();
        for s in aliases.values() {
            if let Some((_, _, name)) = Self::ref_frame_parts(s) {
                // One name twice is one variable twice, or two that nested
                // blocks declare: neither is worth telling apart.
                if !frame_vars.insert(name) {
                    return false;
                }
                continue;
            }
            if s.starts_with(REF_PIN_PREFIX)
                || s.starts_with(REF_STATIC_PREFIX)
                || s.starts_with(REF_QELEM_PREFIX)
                || s.starts_with(REF_AELEM_PREFIX)
                || s.contains('.')
                || s.contains('#')
                || s.contains(':')
                || s.contains('[')
                || s.contains('\x1f')
            {
                return false;
            }
            if !storages.insert(s.as_str()) {
                return false;
            }
        }
        for (_, actual) in output_bindings.iter().chain(default_outs.iter()) {
            if Self::ref_expr_may_name(actual, &storages, None)
                || Self::ref_expr_may_name(actual, &frame_vars, None)
            {
                return false;
            }
        }
        if let Some(cn) = class_name
            && self.class_enclosing_module_walk(cn).is_none()
        {
            return true;
        }
        !body
            .iter()
            .any(|s| Self::ref_stmt_may_name(s, &storages, Some(aliases)))
    }

    fn ref_expr_may_name(
        e: &Expression,
        storages: &HashSet<&str>,
        aliases: Option<&HashMap<String, String>>,
    ) -> bool {
        use crate::ast::expr::{AssignmentPatternItem, ExprKind};
        match &e.kind {
            ExprKind::Ident(h) => {
                if h.path.len() == 1
                    && let Some(nm) = h.path.first().map(|s| s.name.name.as_str())
                {
                    if storages.contains(nm) {
                        // A bare reference to a formal whose own name equals
                        // its storage key (`formal == storage`) accesses the
                        // formal itself, not the outer variable separately.
                        let is_self_formal =
                            aliases.is_some_and(|a| a.get(nm).is_some_and(|s| s == nm));
                        if !is_self_formal {
                            return true;
                        }
                    }
                    return h.path[0]
                        .selects
                        .iter()
                        .any(|s| Self::ref_expr_may_name(s, storages, aliases));
                }
                h.path.iter().any(|seg| {
                    storages.contains(seg.name.name.as_str())
                        || seg
                            .selects
                            .iter()
                            .any(|s| Self::ref_expr_may_name(s, storages, aliases))
                })
            }
            ExprKind::Call(_bx_call) => { true },
            ExprKind::SystemCall(bx_system_call) => { let args = &bx_system_call.args; args
                .iter()
                .any(|a| Self::ref_expr_may_name(a, storages, aliases)) },
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                Self::ref_expr_may_name(operand, storages, aliases)
            }
            ExprKind::Binary { left, right, .. } | ExprKind::Range(left, right) => {
                Self::ref_expr_may_name(left, storages, aliases)
                    || Self::ref_expr_may_name(right, storages, aliases)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::ref_expr_may_name(condition, storages, aliases)
                    || Self::ref_expr_may_name(then_expr, storages, aliases)
                    || Self::ref_expr_may_name(else_expr, storages, aliases)
            }
            ExprKind::Concatenation(items) => items
                .iter()
                .any(|x| Self::ref_expr_may_name(x, storages, aliases)),
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                Self::ref_expr_may_name(count, storages, aliases)
                    || exprs
                        .iter()
                        .any(|x| Self::ref_expr_may_name(x, storages, aliases))
            }
            ExprKind::Index { expr, index } => {
                Self::ref_expr_may_name(expr, storages, aliases)
                    || Self::ref_expr_may_name(index, storages, aliases)
            }
            ExprKind::RangeSelect(bx_range_select1) => {let (expr, left, right) = (&bx_range_select1.expr, &bx_range_select1.left, &bx_range_select1.right);
                Self::ref_expr_may_name(expr, storages, aliases)
                    || Self::ref_expr_may_name(left, storages, aliases)
                    || Self::ref_expr_may_name(right, storages, aliases)
            }
            ExprKind::MemberAccess(bx_member_access3) => { let expr = &bx_member_access3.expr; Self::ref_expr_may_name(expr, storages, aliases) },
            ExprKind::AssignmentPattern(items) => items.iter().any(|it| {
                Self::ref_expr_may_name(it.expr(), storages, aliases)
                    || matches!(it, AssignmentPatternItem::Keyed(k, _) if Self::ref_expr_may_name(k, storages, aliases))
            }),
            ExprKind::TypedPattern { pattern, .. } => {
                Self::ref_expr_may_name(pattern, storages, aliases)
            }
            ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                Self::ref_expr_may_name(expr, storages, aliases)
                    || ranges
                        .iter()
                        .any(|r| Self::ref_expr_may_name(r, storages, aliases))
            }
            ExprKind::StreamOp(bx_stream_op) => {let (slice_size, exprs) = (&bx_stream_op.slice_size, &bx_stream_op.exprs);
                slice_size
                    .as_ref()
                    .is_some_and(|s| Self::ref_expr_may_name(s, storages, aliases))
                    || exprs
                        .iter()
                        .any(|x| Self::ref_expr_may_name(x, storages, aliases))
            }
            ExprKind::NamedArg(bx_named_arg) => { let expr = &bx_named_arg.expr; expr
                .as_ref()
                .is_some_and(|x| Self::ref_expr_may_name(x, storages, aliases)) },
            ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::Null
            | ExprKind::This
            | ExprKind::Dollar
            | ExprKind::TypeLiteral(_) => false,
            _ => true,
        }
    }

    fn ref_stmt_may_name(
        s: &crate::ast::stmt::Statement,
        storages: &HashSet<&str>,
        aliases: Option<&HashMap<String, String>>,
    ) -> bool {
        use crate::ast::stmt::{ForInit, StatementKind};
        let ex = |e: &Expression| Self::ref_expr_may_name(e, storages, aliases);
        let st = |sub: &crate::ast::stmt::Statement| Self::ref_stmt_may_name(sub, storages, aliases);
        match &s.kind {
            StatementKind::Null
            | StatementKind::Import(_)
            | StatementKind::Break
            | StatementKind::Continue
            | StatementKind::ParamDecl { .. } => false,
            StatementKind::VarDecl { declarators, .. } => declarators
                .iter()
                .any(|d| d.init.as_deref().is_some_and(&ex)),
            StatementKind::BlockingAssign { lvalue, rvalue, .. }
            | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => ex(lvalue) || ex(rvalue),
            StatementKind::Expr(e) => ex(e),
            StatementKind::Return(e) => e.as_ref().is_some_and(&ex),
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().any(&st)
            }
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => ex(condition) || st(then_stmt) || else_stmt.as_deref().is_some_and(&st),
            StatementKind::Case { expr, items, .. } => {
                ex(expr)
                    || items.iter().any(|it| {
                        it.patterns.iter().any(&ex)
                            || it.guard.as_deref().is_some_and(&ex)
                            || st(&it.stmt)
                    })
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                init.iter().any(|i| match i {
                    ForInit::Assign { lvalue, rvalue } => ex(lvalue) || ex(rvalue),
                    ForInit::VarDecl { init, .. } => ex(init),
                }) || condition.as_ref().is_some_and(&ex)
                    || step.iter().any(&ex)
                    || st(body)
            }
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { condition, body } => ex(condition) || st(body),
            StatementKind::Repeat { count, body } => ex(count) || st(body),
            StatementKind::Forever { body } => st(body),
            StatementKind::Foreach { array, body, .. } => ex(array) || st(body),
            _ => true,
        }
    }
}
