//! Simulator assignments.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

mod element_stores;
mod forces;
mod indexed;
mod lvalue_dispatch;
mod packed_slices;
mod ref_formals;
mod target_names;

impl Simulator {
    pub(super) fn assign_value(&mut self, lhs: &Expression, val: &Value) -> bool {
        // §20.2: a function can terminate simulation while its caller is
        // evaluating an assignment's RHS. Do not commit that caller's write.
        // Final procedures run with `finished` cleared (§9.2.3).
        if self.finished {
            return false;
        }
        // §13.4, §13.5: a call the target is reached through runs once
        // (`mb.get(h().p[i][j])`), not once for each way the store is looked
        // up. A statement holds its own target's call already.
        if Self::recv_chain_call(lhs).is_some()
            && let Some(held) = self.pin_stmt_recv_calls(&[lhs])
        {
            let changed = self.assign_value(lhs, val);
            self.recv_call_memo.truncate(held);
            return changed;
        }
        // §10.6.2, §23.3.3: a store into a variable that a collapsed port
        // connection shares with a net a force holds.
        if !self.partial_forces.is_empty()
            && let Some(changed) = self.store_into_port_forced(lhs, val)
        {
            return changed;
        }
        // §7.3.2/§11.9: a dot-write into a member of a NAMED tagged union
        // (`t.Byte = 8'h3C`) validates the active tag against the member at
        // run time — a legal write replaces that member's payload in place,
        // a mismatch is a run-time error (not a compile-time one).
        if self.design_has_tagged_unions()
            && let Some(changed) = self.try_tagged_union_member_write(lhs, val)
        {
            self.settle_after_proc_write();
            return changed;
        }
        if matches!(&lhs.kind, ExprKind::MemberAccess(__z)
                if !matches!(&__z.expr.kind, ExprKind::Ident(h) if h.path.len() == 1))
            || matches!(&lhs.kind, ExprKind::Ident(h) if h.path.len() >= 3)
        {
            // §8.14/§8.23: a shadowed member names what the reference's
            // declared class sees (`this.x` in a base method is the base's
            // `x`), so resolve that before a static of the OBJECT's class can
            // claim the write (#944).
            if !self.shadowed_prop_names.is_empty()
                && let Some(rewritten) = self.super_rewrite(lhs)
            {
                return self.assign_value(&rewritten, val);
            }
            if let Some(ok) = self.assign_static_through_chain(lhs, val) {
                return ok;
            }
        }
        // §8.14: the same for a select of a shadowed member (`this.v[3:0]`).
        if matches!(
            lhs.kind,
            ExprKind::Index { .. } | ExprKind::RangeSelect(_)
        ) && !self.shadowed_prop_names.is_empty()
            && let Some(rewritten) = self.shadowed_select_rewrite(lhs)
        {
            return self.assign_value(&rewritten, val);
        }
        let base = match &lhs.kind {
            ExprKind::MemberAccess(__z) => Some(&__z.expr),
            ExprKind::Index { expr, .. } => Some(expr),
            ExprKind::RangeSelect(__z) => Some(&__z.expr),
            _ => None,
        };
        if let Some(b) = base
            && matches!(
                b.kind,
                ExprKind::Call(_) | ExprKind::MemberAccess(_)
            )
            && let Some(changed) = self.recv_call_once_assign(lhs, val)
        {
            return changed;
        }
        if !self.static_local_names.is_empty()
            && !self.in_const_param_eval
            && let Some((n, key)) = self.static_select_target(lhs)
        {
            return self.assign_static_select(n, &key, lhs, val);
        }
        if self.ref_redirect_possible()
            && let Some((n, storage)) = self.ref_frame_select_target(lhs)
        {
            // A member of a class handle formal lives in the object.
            if self.frame_class_handle(&n).is_none() {
                return self.assign_ref_frame_select(&n, &storage, lhs, val);
            }
            self.ref_alias_refresh_slot(&n);
        }
        // §7.2: `s.m = v` on a module-scope unpacked struct whose member has
        // its own signal: store into that signal by id, as a scalar write
        // does. The general path below reaches the same store only after
        // formatting and looking up the member's name several times.
        if let ExprKind::Ident(h) = &lhs.kind
            && h.path.len() == 2
            && let Some(id) = self.struct_member_store_id(h)
        {
            return self.store_member_by_id(id, lhs, val);
        }
        // §6.8/§6.11.1: a write to a 2-state procedural local drops X/Z
        // (whole, bit- or part-select). Probed only for an X/Z value.
        let changed = if val.has_xz() {
            self.assign_value_xz(lhs, val)
        } else {
            self.assign_value_inner(lhs, val)
        };
        if changed && (!self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty()) {
            self.check_condition_waiters_for_write(lhs);
        }
        changed
    }

    /// §7.2: store `val` into the struct member signal `id` that `lhs` names
    /// (see `struct_member_store_id`), as a scalar write by id does.
    pub(super) fn store_member_by_id(&mut self, id: usize, lhs: &Expression, val: &Value) -> bool {
        let resized = self.fit_value_to_signal(id, val);
        let changed = self.signal_table[id] != resized;
        if changed {
            self.mark_dirty_id(id);
            write_sig!(self, id, resized);
            self.table_modified = true;
            if !self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty() {
                self.check_condition_waiters_for_write(lhs);
            }
        }
        changed
    }

    /// §7.2: the signal id a procedural write to `s.m` (two-part name, no
    /// selects) may store into directly, or None for the general path.
    ///
    /// Yes only when `s` is an unpacked struct variable the elaborator
    /// recorded with member `m`, the member has a table slot of its own (not a
    /// packed cell or a string cell, whose stores need the general path's
    /// splicing and sizing), `s` is not a class handle, and no procedural
    /// local named `s` hides it. The design part of that is judged once per
    /// signal and cached; the local check runs every time, since it depends
    /// on the frame.
    pub(super) fn struct_member_store_id(
        &mut self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<usize> {
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let head = h.path[0].name.name.as_str();
        let member = h.path[1].name.name.as_str();
        if self.locals_may_hide(head) {
            return None;
        }
        let id = match h.cached_signal_id.get() {
            Some(id) => id,
            None => {
                let name = self.resolve_hier_name(h);
                let id = *self.signal_name_to_id.get(name.as_ref())?;
                h.cached_signal_id.set(Some(id));
                id
            }
        };
        match self.struct_member_direct.get(id).copied() {
            Some(1) => return Some(id),
            Some(2) => return None,
            _ => {}
        }
        let ok = self.judge_struct_member_store(id, head, member);
        if self.struct_member_direct.len() <= id {
            self.struct_member_direct.resize(id + 1, 0);
        }
        self.struct_member_direct[id] = if ok { 1 } else { 2 };
        ok.then_some(id)
    }

    /// §10.9.2: for `s = '{...}` with `s` a module-scope unpacked struct, the
    /// member signal each pattern item stores into, in item order, when every
    /// member can be stored directly (`struct_member_store_id`) and is
    /// `real`. Items must name every member once (`'{g: a, j: b}`) or list
    /// them all in order (`'{a, b}`); `default:`, type keys and anything else
    /// take the general path. Integral members are left to the general path
    /// because their items are sized by the member's width (§10.9.2), which a
    /// plain evaluation here would not do.
    pub(super) fn struct_pattern_store_ids<'e>(
        &mut self,
        h: &crate::ast::expr::HierarchicalIdentifier,
        items: &'e [AssignmentPatternItem],
    ) -> Option<Vec<(usize, &'e Expression)>> {
        if h.path.len() != 1 || !h.path[0].selects.is_empty() || items.is_empty() {
            return None;
        }
        let head = h.path[0].name.name.as_str();
        if self.locals_may_hide(head) {
            return None;
        }
        let owner = self.resolve_hier_name(h).into_owned();
        let ids = match self.struct_pattern_ids.get(owner.as_str()) {
            Some(cached) => cached.clone()?,
            None => {
                let judged = self.judge_struct_pattern_store(&owner, head);
                self.struct_pattern_ids
                    .insert(owner.clone(), judged.clone());
                judged?
            }
        };
        let members = self.module.struct_members.get(owner.as_str())?;
        if members.len() != ids.len() {
            return None;
        }
        if items
            .iter()
            .all(|it| matches!(it, AssignmentPatternItem::Ordered(_)))
        {
            if items.len() != ids.len() {
                return None;
            }
            return Some(
                ids.iter()
                    .copied()
                    .zip(items.iter().map(|it| it.expr()))
                    .collect(),
            );
        }
        let mut out = Vec::with_capacity(ids.len());
        let mut seen = vec![false; ids.len()];
        for it in items {
            let AssignmentPatternItem::Named(key, e) = it else {
                return None;
            };
            if key.type_key.is_some() {
                return None;
            }
            let k = members.iter().position(|m| *m == key.ident.name)?;
            if std::mem::replace(&mut seen[k], true) {
                return None;
            }
            out.push((ids[k], e));
        }
        seen.iter().all(|&s| s).then_some(out)
    }

    /// True when a procedural local or a class property could be what
    /// `head` names here. A local unpacked struct is kept member-wise under
    /// `head.<member>`, and an enclosing block's or caller's frame may hold
    /// it, so every non-empty frame is checked for `head` and for any
    /// `head.` key. Conservative: a hit only sends the write down the
    /// general path, which resolves the name exactly.
    fn locals_may_hide(&self, head: &str) -> bool {
        // §8.10, §8.14: inside a class method (static or not) the class's
        // own properties come before module names, and a struct property
        // can share a module struct's name.
        if !self.method_local_base.is_empty() || self.this_stack.iter().any(|t| t.is_some()) {
            return true;
        }
        self.local_stack.iter().any(|f| {
            !f.is_empty()
                && (f.contains_key(head)
                    || f.keys().any(|k| {
                        k.len() > head.len()
                            && k.starts_with(head)
                            && k.as_bytes()[head.len()] == b'.'
                    }))
        })
    }

    fn judge_struct_pattern_store(&mut self, owner: &str, head: &str) -> Option<Arc<[usize]>> {
        let members: Vec<String> = self.module.struct_members.get(owner)?.to_vec();
        let mut ids = Vec::with_capacity(members.len());
        for m in &members {
            if m.contains('.') {
                return None;
            }
            let id = *self
                .signal_name_to_id
                .get(format!("{owner}.{m}").as_str())?;
            if !self.judge_struct_member_store(id, head, m) || !self.signal_real[id] {
                return None;
            }
            ids.push(id);
        }
        (!ids.is_empty()).then(|| ids.into())
    }

    fn judge_struct_member_store(&self, id: usize, head: &str, member: &str) -> bool {
        if super::packed_mem::is_packed_id(id) || id >= self.signal_table.len() {
            return false;
        }
        if self.signal_is_string.get(id).copied().unwrap_or(false)
            || self.signal_widths[id] == super::string_members::STRING_CELL_WIDTH
        {
            return false;
        }
        // The resolved name is `<owner>.<member>`; the owner is the struct
        // variable as the elaborator keys it (scope prefix included).
        let Some(owner) = self
            .id_to_name
            .get(id)
            .and_then(|n| n.strip_suffix(member))
            .and_then(|n| n.strip_suffix('.'))
        else {
            return false;
        };
        let declared = self
            .module
            .struct_members
            .get(owner)
            .is_some_and(|ms| ms.iter().any(|m| m == member));
        declared
            && !self.module.packed_struct_fields.contains_key(owner)
            && !self.bare_name_is_class_channel(head)
    }

    /// §6.21: `assign_value` for a select or member write to the `static`
    /// subroutine local `name`, stored under `key` (`a[7:0] = v`; see
    /// `static_select_target`).
    /// The write updates the frame copy in place, while reads come from the
    /// live shared cell, so bring the copy up to date first and store it
    /// back after, or the write is lost.
    #[inline(never)]
    pub(super) fn assign_static_select(
        &mut self,
        name: &str,
        key: &str,
        lhs: &Expression,
        val: &Value,
    ) -> bool {
        // An index that calls a function can write the same static, so
        // evaluate the indices before taking the copy.
        let Some(lhs) = self.frozen_select_target(lhs) else {
            return false;
        };
        let lhs = &*lhs;
        self.static_cell_sync(name, key, false);
        let changed = if val.has_xz() {
            self.assign_value_xz(lhs, val)
        } else {
            self.assign_value_inner(lhs, val)
        };
        self.static_cell_sync(name, key, true);
        if changed && (!self.condition_waiters.is_empty() || !self.cg_member_waiters.is_empty()) {
            self.check_condition_waiters_for_write(lhs);
        }
        changed
    }

    /// The select target `lhs` with its indices evaluated, once (§11.4.1).
    /// None when one is x/z: that write is discarded (§11.5.1).
    pub(super) fn frozen_select_target<'a>(
        &mut self,
        lhs: &'a Expression,
    ) -> Option<std::borrow::Cow<'a, Expression>> {
        if Self::select_indices_plain(lhs) {
            return Some(std::borrow::Cow::Borrowed(lhs));
        }
        let mut bad = false;
        let frozen = self.freeze_select_indices(lhs, &mut bad);
        (!bad).then_some(std::borrow::Cow::Owned(frozen))
    }

    /// `assign_value_inner` for a value carrying X/Z: a 2-state procedural
    /// local target (`lvalue_is_two_state_local`) receives it with X/Z
    /// mapped to 0.
    #[cold]
    #[inline(never)]
    pub(super) fn assign_value_xz(&mut self, lhs: &Expression, val: &Value) -> bool {
        // §8.9, §26.3: the scope prefix is not a variable.
        if let ExprKind::Ident(h) = &lhs.kind
            && let [scope, var, rest @ ..] = h.path.as_slice()
            && var.scoped
        {
            let owner = scope.name.name.as_str();
            let name = var.name.name.as_str();
            let two_state = if self.module.packages.contains(owner) {
                self.module.var_decl_types.get(&format!("{owner}::{name}")).is_some_and(|dt|
                    !self.dt_is_real(dt) &&
                    super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types))
            } else {
                self.class_property_decl_type(owner, name).is_some_and(|(dt, _)|
                    !self.dt_is_real(&dt) &&
                    super::elaborate::is_type_two_state_resolved(&dt, &self.module.typedef_types))
            };
            if two_state && rest.iter().all(|s| !s.scoped) {
                return self.assign_value_inner(lhs, &val.to_two_state());
            }
        }
        // §6.11.2: use the selected field's declaration.
        if let Some((dt, dims)) = self.operand_path_decl(lhs)
            && dims.is_empty() && !self.dt_is_real(&dt)
            && super::elaborate::is_type_two_state_resolved(&dt, &self.module.typedef_types)
        {
            return self.assign_value_inner(lhs, &val.to_two_state());
        }
        // §7.2.1: a 2-state member of a 4-state packed struct.
        if !self.mixed_packed_vars.is_empty()
            && let Some(v) = self.mixed_packed_member_write(lhs, val)
        {
            return self.assign_value_inner(lhs, &v);
        }
        if self.lvalue_is_two_state_local(lhs) || self.lvalue_selects_two_state_signal(lhs) {
            let v = val.to_two_state();
            self.assign_value_inner(lhs, &v)
        } else {
            self.assign_value_inner(lhs, val)
        }
    }

    /// §6.11.2, §10.7: is `lhs` a bit, part or element select, or a member,
    /// of a 2-state table signal (`bit [15:0] v; v[7:0] = 1 / 0;`)? A
    /// whole-signal write drops x/z by the signal's `signal_two_state` mark;
    /// the writes to a part of it splice the bits as given.
    fn lvalue_selects_two_state_signal(&self, lhs: &Expression) -> bool {
        let (root, selected) = Self::lvalue_root(lhs);
        let ExprKind::Ident(h) = &root.kind else {
            return false;
        };
        let (Some(first), Some(last)) = (h.path.first(), h.path.last()) else {
            return false;
        };
        if !selected && h.path.len() == 1 && last.selects.is_empty() {
            return false;
        }
        // A local or a class property hides the signal of its name (§23.9).
        let first = first.name.name.as_str();
        if h.root.is_none()
            && (self.local_stack.last().is_some_and(|f| f.contains_key(first))
                || self.enclosing_class_property_shadows(first))
        {
            return false;
        }
        // The name itself, or for `s.m` the packed struct `s`, whose members
        // are parts of one signal (§7.2.1).
        let mut base = h.clone();
        while let Some(seg) = base.path.last_mut() {
            seg.selects.clear();
            // The copy came with the name that `h` resolved to.
            base.cached_resolved_name = crate::ast::cache::NameCache::new();
            base.cached_signal_id = crate::ast::cache::SignalCache::new(None);
            if let Some(&id) = self
                .signal_name_to_id
                .get(self.resolve_hier_name(&base).as_ref())
            {
                return self.signal_two_state.get(id).copied().unwrap_or(false);
            }
            base.path.pop();
        }
        false
    }

    /// The name under the selects and members of `lhs`, and whether there
    /// are any.
    fn lvalue_root(lhs: &Expression) -> (&Expression, bool) {
        let (mut root, mut selected) = (lhs, false);
        loop {
            root = match &root.kind {
                ExprKind::Index { expr, .. } => expr,
                ExprKind::RangeSelect(select) => &select.expr,
                ExprKind::MemberAccess(access) => &access.expr,
                ExprKind::Paren(inner) => {
                    root = inner;
                    continue;
                }
                _ => return (root, selected),
            };
            selected = true;
        }
    }

    /// Does `lhs` (a bare local, or a bit/part/element select or a member of
    /// one) write a procedural local declared with a 2-state type — a packed
    /// struct is 2-state when all its members are? Its declared type is
    /// the latest `var_decl_types` entry for the name (every declaration
    /// replaces it; a subroutine's are restored on return), so nothing is
    /// paid per declaration — only a write carrying X/Z asks. Table signals
    /// carry their own `signal_two_state` mark, a class property or module
    /// variable seen from a subroutine is no local, and a fallback's carried
    /// locals are fitted on copy-back.
    pub(super) fn lvalue_is_two_state_local(&self, lhs: &Expression) -> bool {
        let ExprKind::Ident(h) = &Self::lvalue_root(lhs).0.kind else {
            return false;
        };
        if h.root.is_some() || h.path.is_empty() {
            return false;
        }
        let name = h.path[0].name.name.as_str();
        let in_frame = self
            .local_stack
            .last()
            .is_some_and(|f| f.contains_key(name));
        if in_frame {
            if let Some(t) = self.local_typedef_type_of(name)
                && let Some(dt) = self.module.typedef_types.get(&t)
            {
                return !self.dt_is_real(dt)
                    && super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types);
            }
            if self.fb_frame_depths.last().copied() == Some(self.local_stack.len() - 1) {
                // A fallback's carried local: its declared kind travelled
                // with it (`fb_frame_push`).
                let start = self.fb_two_state_marks.last().copied().unwrap_or(0);
                return self.fb_two_state_names[start..]
                    .iter()
                    .any(|n| n.as_ref() == name);
            }
        } else if (!self.hoisted_sub_static_names.contains(name)
            || self.enclosing_class_property_shadows(name))
            && (!self.in_process_block_scope()
                || self.signal_name_to_id.contains_key(name)
                || !(self.sig_contains_key(name) || self.has_array_entry(name)))
        {
            // Inside a subroutine a name outside its frame is a class
            // property or a module variable, except a static local with an
            // initializer, whose one cell all calls share
            // (`hoist_subroutine_statics`). (A process block's static locals
            // stay in the signal table under a loop's variable frame, §6.21.)
            return false;
        }
        self.module.var_decl_types.get(name).is_some_and(|dt| {
            !self.dt_is_real(dt)
                && super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
        })
    }

    #[inline]
    pub(super) fn coerce_bit_two_state(b: LogicBit, two_state: bool) -> LogicBit {
        if two_state && matches!(b, LogicBit::X | LogicBit::Z) {
            LogicBit::Zero
        } else {
            b
        }
    }

    pub(super) fn name_is_two_state(&self, name: &str) -> bool {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return self.signal_two_state.get(id).copied().unwrap_or(false);
        }
        let lookup = |key: &str| {
            self.module.var_decl_types.get(key).is_some_and(|dt| {
                !self.dt_is_real(dt)
                    && super::elaborate::is_type_two_state_resolved(
                        dt,
                        &self.module.typedef_types,
                    )
            })
        };
        if lookup(name) {
            return true;
        }
        if let Some(dt) = self.struct_leaf_data_type(name) {
            return !self.dt_is_real(&dt)
                && super::elaborate::is_type_two_state_resolved(
                    &dt,
                    &self.module.typedef_types,
                );
        }
        false
    }

    pub(super) fn lvalue_class_prop_two_state(&mut self, lhs: &Expression) -> bool {
        let mut cur = match &lhs.kind {
            ExprKind::Index { expr, .. } => { expr.as_ref() },
            ExprKind::RangeSelect(bx_range_select2) => { let expr = &bx_range_select2.expr; expr.as_ref() },
            _ => return false,
        };
        while let ExprKind::Index { expr: b, .. } = &cur.kind {
            cur = b.as_ref();
        }
        let Some((h, prop)) = self.prop_chain_root(cur) else {
            return false;
        };
        self.class_prop_two_state(h, &prop)
    }

    pub(super) fn struct_leaf_data_type(&self, name: &str) -> Option<DataType> {
        let dot_pos = name.find('.')?;
        fn strip_idx(s: &str) -> &str {
            s.split('[').next().unwrap_or(s)
        }
        let mut root_end = None;
        let first = strip_idx(&name[..dot_pos]);
        if self.module.var_decl_types.contains_key(first) {
            root_end = Some(dot_pos);
        } else {
            for (idx, _) in name.match_indices('.') {
                let candidate = strip_idx(&name[..idx]);
                if self.module.var_decl_types.contains_key(candidate) {
                    root_end = Some(idx);
                    break;
                }
            }
        }
        let end = root_end?;
        let mut cur = self.module.var_decl_types.get(strip_idx(&name[..end]))?.clone();
        for seg in name[end + 1..].split('.') {
            let member = strip_idx(seg);
            let next = match self.resolve_dt_ref(&cur) {
                DataType::Struct(su) => Self::struct_member_decl_ref(su, member).map(|(mdt, _)| mdt.clone()),
                _ => None,
            }?;
            cur = next;
        }
        Some(cur)
    }

    pub(super) fn name_is_shortreal(&self, name: &str) -> bool {
        if let Some(dt) = self.module.var_decl_types.get(name) {
            return super::elaborate::is_type_shortreal_resolved(dt, &self.module.typedef_types);
        }
        if let Some(base) = name.split('[').next()
            && base != name
            && !base.contains('.')
            && let Some(dt) = self.module.var_decl_types.get(base)
        {
            return super::elaborate::is_type_shortreal_resolved(dt, &self.module.typedef_types);
        }
        if let Some(dt) = self.struct_leaf_data_type(name) {
            return super::elaborate::is_type_shortreal_resolved(
                &dt,
                &self.module.typedef_types,
            );
        }
        false
    }
}
