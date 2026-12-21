//! §19.7 `<covergroup>.option.<name>` on a covergroup held by a class, and
//! `<covergroup>.<coverpoint>.option.<name>` on one of its coverpoints or
//! crosses.
//!
//! Inside the class, `cc.option.goal` and `this.cc.option.goal` parse as
//! member accesses, not as one hierarchical name; through a handle,
//! `o.cc.option.goal` is a name of four segments. Both reach the same
//! covergroup instance as `cg.option.goal` does at module level.

use super::*;

impl Simulator {
    /// The `option` field a hierarchical name reads or writes:
    /// `<path>.option.<name>` with at least one segment before `option`.
    pub(super) fn cg_option_ident_field(hier: &HierarchicalIdentifier) -> Option<&str> {
        let n = hier.path.len();
        (n >= 3 && hier.path[n - 2].name.name == "option")
            .then(|| hier.path[n - 1].name.name.as_str())
    }

    /// The covergroup instance and field of `base.option.<name>` written as
    /// member accesses. `None` unless the receiver is a plain path (a name,
    /// `this`, or members of those), so a receiver with a call or a select
    /// is never evaluated twice.
    pub(super) fn cg_option_member_target(
        &mut self,
        base: &Expression,
        member: &crate::ast::Identifier,
    ) -> Option<(usize, String)> {
        let ExprKind::MemberAccess(bx_member_access) = &base.kind
        else {
            return None;
        };let (recv, opt) = (&bx_member_access.expr, &bx_member_access.member); 
        if opt.name != "option" || !Self::cg_plain_path(recv) {
            return None;
        }
        let h = self.eval_expr(recv).to_u64()? as usize;
        Some((self.cg_index(h)?, member.name.clone()))
    }

    /// §19.7 `<covergroup>.<item>.option.<name>`: an option of a coverpoint
    /// or a cross of the covergroup instance named by the path before
    /// `<item>`. The value set in the item's body, else the default
    /// (`weight` 1, `goal` 100, `comment` "") or, for the options an item
    /// inherits (Table 19-2), the covergroup's value. `None` unless `<item>` names a coverpoint or
    /// cross of that instance's covergroup, so the three-and-more-segment
    /// forms that name a covergroup handle are left to `cg_option_target`.
    pub(super) fn cg_item_option_read(&mut self, hier: &HierarchicalIdentifier) -> Option<Value> {
        let n = hier.path.len();
        if n < 4
            || hier.path[n - 2].name.name != "option"
            || hier.path.iter().any(|s| !s.selects.is_empty())
        {
            return None;
        }
        let item = hier.path[n - 3].name.name.as_str();
        let field = hier.path[n - 1].name.name.as_str();
        let head = Expression::new(
            ExprKind::Ident(Box::new(HierarchicalIdentifier {
                root: hier.root.clone(),
                module_scoped: hier.module_scoped,
                path: hier.path[..n - 3].to_vec(),
                span: hier.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            hier.span,
        );
        let h = self.eval_expr(&head).to_u64()? as usize;
        let idx = self.cg_index(h)?;
        let inst = self.cg_heap.get(idx)?.as_ref()?;
        let def = self.module.covergroups.get(&inst.cg_name)?;
        let options = def.items.iter().find_map(|it| match it {
            CovergroupItem::Coverpoint(cp) if Self::cg_point_name(cp) == item => Some(&cp.options),
            CovergroupItem::Cross(cr) if Self::cg_cross_name(cr) == item => Some(&cr.options),
            _ => None,
        })?;
        let set = options
            .iter()
            .find_map(|(name, e)| (name == field).then(|| e.clone()));
        if let Some(e) = set {
            return self.cg_eval_in_inst_scope(idx, &e);
        }
        // Table 19-2: `weight`, `goal`, `comment` and `per_instance` set at
        // the covergroup level are not defaults for its coverpoints and
        // crosses; the others (`at_least`, `auto_bin_max`, ...) are.
        match field {
            "weight" => Some(Value::from_u64(1, 32)),
            "goal" => Some(Value::from_u64(100, 32)),
            "comment" => Some(Value::from_string("")),
            _ => self.cg_option_read(idx, field),
        }
    }

    fn cg_plain_path(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::This => true,
            ExprKind::Ident(h) => h.path.iter().all(|s| s.selects.is_empty()),
            ExprKind::MemberAccess(bx_member_access1) => { let expr = &bx_member_access1.expr; Self::cg_plain_path(expr) },
            _ => false,
        }
    }
}
