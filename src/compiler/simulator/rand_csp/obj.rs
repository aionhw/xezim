//! §18.4/§18.5.9: the rand sub-objects of a joint solve held in arrays of
//! object handles (`rand C a[N]`, `rand C d[]`, `rand C q[$]`).
//!
//! Every non-null element joins the solve like a plain rand handle member:
//! its rand scalars become `a[k].<name>` variables and its constraints,
//! rewritten through `a[k]`, join the set. Inside the solver an element is
//! named by one identifier segment `a[k]` (no select), so the plain-handle
//! machinery (`prop.x`, its fields and selects) reads it unchanged; every
//! expression handed to the evaluator gets the select back (`csp_obj_real`).
//! A `foreach` whose body picks an element by its loop index (`foreach
//! (a[i]) a[i].x > s`, `foreach (it[i]) a[i].f == …`) is unrolled first, so
//! each element is named by a constant.
use super::*;

thread_local! {
    /// The object arrays whose elements take part in the running solve.
    static CSP_OBJ: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Restores the previous `CSP_OBJ` when a solve ends.
pub(super) struct ObjGuard(Vec<String>);

impl Drop for ObjGuard {
    fn drop(&mut self) {
        let prev = std::mem::take(&mut self.0);
        CSP_OBJ.with(|c| *c.borrow_mut() = prev);
    }
}

pub(super) fn csp_obj_enter(names: Vec<String>) -> ObjGuard {
    ObjGuard(CSP_OBJ.with(|c| std::mem::replace(&mut *c.borrow_mut(), names)))
}

fn csp_obj_active() -> bool {
    CSP_OBJ.with(|c| !c.borrow().is_empty())
}

/// `a[k]` -> ("a", k) for an object array `a` of the running solve.
fn csp_obj_split(name: &str) -> Option<(String, i64)> {
    let (arr, rest) = name.split_once('[')?;
    let k: i64 = rest.strip_suffix(']')?.parse().ok()?;
    CSP_OBJ
        .with(|c| c.borrow().iter().any(|a| a == arr))
        .then(|| (arr.to_string(), k))
}

fn ident_expr(path: Vec<crate::ast::expr::HierPathSegment>, span: crate::ast::Span) -> Expression {
    Expression::new(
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
    )
}

fn seg(name: &str, span: crate::ast::Span) -> crate::ast::expr::HierPathSegment {
    crate::ast::expr::HierPathSegment {
        name: crate::ast::Identifier {
            name: name.to_string(),
            span,
        },
        selects: Vec::new(),
        scoped: false,
    }
}

impl Simulator {
    /// §18.5.9: the rand sub-objects of `handle` that join its joint solve,
    /// as (name, object): a plain rand handle member by its name, and each
    /// non-null element of a fixed, dynamic or queue array of rand handles
    /// as `arr[k]`. None keeps them out of the joint solve: a member-subset
    /// call, a null or self-referencing plain handle, an associative or
    /// multi-dimensional array of handles, a dynamic array whose size a
    /// constraint draws, or one object reached through two array slots.
    /// A member no constraint of the class reads shares no constraint with
    /// it and is left out: each trial draws it with its own solve first
    /// (`randomize_nested_with`), which gives the same solutions.
    pub(crate) fn rand_csp_subs(
        &self,
        handle: usize,
        class_name: &str,
        rand_obj_props: &[String],
        constraints: &[ClassConstraint],
    ) -> Option<Vec<(String, usize)>> {
        let cd = self.module.classes.get(class_name);
        let mut out: Vec<(String, usize)> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::default();
        let mut elems_in = false;
        // §18.8: element handles whose rand_mode is off are not solved.
        let off = self.rand_mode_disabled.get(&handle);
        let mut included = vec![false; rand_obj_props.len()];
        for (i, p) in rand_obj_props.iter().enumerate() {
            included[i] = Self::csp_constraints_read(p, constraints) || self.csp_points_back(handle, p);
        }
        // §18.5.9: a back-referencing sub-object may also constrain a sibling
        // `rand` sub-object through the owner (`item.other.x`), even when the
        // owner's own constraints never mention `other` and `other` has no
        // back-reference of its own. Pull in any `rand_obj_props` reached via
        // `handle` from already-included subtrees until closure.
        let mut checked_subtrees = vec![false; rand_obj_props.len()];
        loop {
            let mut added = false;
            for i in 0..rand_obj_props.len() {
                if !included[i] || checked_subtrees[i] {
                    continue;
                }
                checked_subtrees[i] = true;
                for (_, o) in self.csp_prop_subtree(handle, &rand_obj_props[i]) {
                    let cs = self.active_constraints(o);
                    for c in &cs {
                        for it in &c.items {
                            Self::csp_item_exprs(it, &mut |expr| {
                                Self::walk_operands(expr, &mut |e| {
                                    if let Some(next) =
                                        self.csp_path_next_after_target(o, e, handle)
                                        && let Some(j) =
                                            rand_obj_props.iter().position(|p| p == &next)
                                        && !included[j]
                                    {
                                        included[j] = true;
                                        added = true;
                                    }
                                });
                            });
                        }
                    }
                }
            }
            if !added {
                break;
            }
        }
        for (i, p) in rand_obj_props.iter().enumerate() {
            if !included[i] {
                continue;
            }
            let scoped = format!("{}#{}", handle, p);
            if self.is_associative_array(&scoped)
                || cd.is_some_and(|cd| {
                    cd.assoc_properties.contains_key(p) || cd.array_nd_properties.contains_key(p)
                })
            {
                return None;
            }
            match self.rand_child_collection_keys(handle, p) {
                Some(keys) => {
                    if cd.is_some_and(|cd| cd.queue_properties.contains_key(p))
                        && Self::csp_obj_sized(p, constraints)
                    {
                        return None;
                    }
                    elems_in = true;
                    let prefix = format!("{}[", scoped);
                    for k in keys {
                        let Some(idx) = k
                            .strip_prefix(&prefix)
                            .and_then(|r| r.strip_suffix(']'))
                            .and_then(|r| r.parse::<i64>().ok())
                        else {
                            return None;
                        };
                        let sub = self
                            .read_coll_elem(&k)
                            .and_then(|v| v.to_u64())
                            .unwrap_or(0) as usize;
                        // §18.5.9: a null element holds no object to solve.
                        if sub == 0 || self.heap.get(sub).and_then(|o| o.as_ref()).is_none() {
                            continue;
                        }
                        let name = format!("{}[{}]", p, idx);
                        if off.is_some_and(|d| d.contains(&name)) {
                            continue;
                        }
                        if sub == handle || !seen.insert(sub) {
                            return None;
                        }
                        out.push((name.clone(), sub));
                        self.rand_csp_nested_subs(&name, sub, handle, &mut seen, &mut out, 0)?;
                    }
                }
                None => {
                    let sub = self.member_handle(handle, p).unwrap_or(0);
                    if sub == 0 || sub == handle {
                        return None;
                    }
                    if !seen.insert(sub) && elems_in {
                        return None;
                    }
                    out.push((p.clone(), sub));
                    self.rand_csp_nested_subs(p, sub, handle, &mut seen, &mut out, 0)?;
                }
            }
        }
        // A plain handle that aliases an element seen later.
        if elems_in && seen.len() != out.len() {
            return None;
        }
        // An object array held by a sub-object joins element by element
        // (`a.q[k]`). A constraint that names such an array (`foreach
        // (q[i]) q[i].x …`, `q.size()`) picks its elements in a way the
        // rewrite through `a` does not follow. Match exact `(owner, arr)`
        // targets so an unrelated same-named property on the owner or another
        // sub-object does not falsely reject the joint solve.
        let mut nested_arrays: Vec<(usize, String)> = Vec::new();
        for (path, _) in &out {
            if let Some((parent_path, seg)) = path.rsplit_once('.')
                && let Some((arr, _)) = seg.split_once('[')
                && let Some(&(_, owner)) = out.iter().find(|(p, _)| p == parent_path)
            {
                let key = (owner, arr.to_string());
                if !nested_arrays.contains(&key) {
                    nested_arrays.push(key);
                }
            }
        }
        if !nested_arrays.is_empty() {
            if self.csp_constraints_read_nested(handle, constraints, &nested_arrays) {
                return None;
            }
            for &(_, o) in &out {
                if self.csp_constraints_read_nested(o, &self.active_constraints(o), &nested_arrays) {
                    return None;
                }
            }
        }
        Some(out)
    }

    /// Collect `(path, handle)` for `p` (a plain handle or handle array of
    /// `handle`) and all its reachable `rand` sub-objects.
    fn csp_prop_subtree(&self, handle: usize, p: &str) -> Vec<(String, usize)> {
        let direct: Vec<usize> = match self.rand_child_collection_keys(handle, p) {
            Some(keys) => keys
                .iter()
                .filter_map(|k| self.read_coll_elem(k))
                .filter_map(|v| v.to_u64())
                .map(|v| v as usize)
                .filter(|&o| o != 0 && self.heap.get(o).and_then(|x| x.as_ref()).is_some())
                .collect(),
            None => vec![self.member_handle(handle, p).unwrap_or(0)],
        };
        let mut seen = HashSet::default();
        let mut subtree: Vec<(String, usize)> = Vec::new();
        for sub in direct {
            if sub == 0 {
                continue;
            }
            subtree.push((String::new(), sub));
            let _ = self.rand_csp_nested_subs(p, sub, handle, &mut seen, &mut subtree, 0);
        }
        subtree
    }

    /// Whether a constraint of the object in `p`, or of a rand sub-object under
    /// it at any depth, reads through handle members back to `handle`.
    fn csp_points_back(&self, handle: usize, p: &str) -> bool {
        let subtree = self.csp_prop_subtree(handle, p);
        subtree.iter().any(|&(_, o)| {
            let leaf = |e: &Expression| self.csp_path_reaches(o, e, handle);
            Self::csp_constraints_match(&self.active_constraints(o), &leaf, &|_| false)
        })
    }

    /// If `e`, read from `from`, passes through `target` before its last
    /// segment, return the member name immediately following `target`.
    fn csp_path_next_after_target(&self, from: usize, e: &Expression, target: usize) -> Option<String> {
        let mut path = match &e.kind {
            ExprKind::Ident(h) => h.path.iter().map(|s| s.name.name.clone()).collect(),
            ExprKind::MemberAccess(_bx_member_access) => { Self::csp_member_path(e).unwrap_or_default() },
            _ => return None,
        };
        if path.first().is_some_and(|m| m == "this") {
            path.remove(0);
        }
        if path.len() < 2 {
            return None;
        }
        let mut cur = from;
        for i in 0..path.len() - 1 {
            cur = self.csp_class_handle(cur, &path[i]);
            if cur == 0 {
                return None;
            }
            if cur == target {
                return Some(path[i + 1].clone());
            }
        }
        None
    }

    /// Whether any constraint in `cs` (evaluated from `from`) reads a nested
    /// object array `(owner, arr)` in `nested_arrays`.
    fn csp_constraints_read_nested(
        &self,
        from: usize,
        cs: &[ClassConstraint],
        nested_arrays: &[(usize, String)],
    ) -> bool {
        for (owner, arr) in nested_arrays {
            if *owner == from && Self::csp_constraints_read(arr, cs) {
                return true;
            }
        }
        let leaf = |e: &Expression| self.csp_expr_reads_nested(from, e, nested_arrays);
        Self::csp_constraints_match(cs, &leaf, &|_| false)
    }

    fn csp_expr_reads_nested(
        &self,
        from: usize,
        e: &Expression,
        nested_arrays: &[(usize, String)],
    ) -> bool {
        let mut segs: Vec<(String, bool)> = Vec::new();
        let mut cur_e = e;
        loop {
            match &cur_e.kind {
                ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                    segs.push((member.name.clone(), false));
                    cur_e = expr;
                }
                ExprKind::Index { expr, .. } => {
                    if let Some(last) = segs.last_mut() {
                        last.1 = true;
                    }
                    cur_e = expr;
                }
                ExprKind::Ident(h) if h.root.is_none() => {
                    for s in h.path.iter().rev() {
                        segs.push((s.name.name.clone(), !s.selects.is_empty()));
                    }
                    break;
                }
                ExprKind::This => {
                    segs.push(("this".to_string(), false));
                    break;
                }
                _ => return false,
            }
        }
        segs.reverse();
        if segs.first().is_some_and(|(m, _)| m == "this") {
            segs.remove(0);
        }
        if segs.is_empty() {
            return false;
        }
        self.csp_walk_nested_segs(from, &segs, nested_arrays)
    }

    fn csp_walk_nested_segs(
        &self,
        cur: usize,
        segs: &[(String, bool)],
        nested_arrays: &[(usize, String)],
    ) -> bool {
        let Some(((name, has_sel), rest)) = segs.split_first() else {
            return false;
        };
        if nested_arrays.iter().any(|(o, a)| *o == cur && a == name) {
            return true;
        }
        if rest.is_empty() {
            return false;
        }
        if *has_sel
            && let Some(keys) = self.rand_child_collection_keys(cur, name)
        {
            return keys.iter().any(|k| {
                self.read_coll_elem(k)
                    .and_then(|v| v.to_u64())
                    .map(|v| v as usize)
                    .filter(|&h| h != 0)
                    .is_some_and(|h| self.csp_walk_nested_segs(h, rest, nested_arrays))
            });
        }
        if let Some((arr, idx_str)) = name.split_once('[')
            && let Some(idx_str) = idx_str.strip_suffix(']')
        {
            let next = self
                .read_coll_elem(&format!("{cur}#{arr}[{idx_str}]"))
                .and_then(|v| v.to_u64())
                .map(|v| v as usize)
                .unwrap_or(0);
            return next != 0 && self.csp_walk_nested_segs(next, rest, nested_arrays);
        }
        let next = self.csp_class_handle(cur, name);
        next != 0 && self.csp_walk_nested_segs(next, rest, nested_arrays)
    }

    /// Resolve a member-path expression starting at `from` through handle
    /// members (including single-segment `a[k]` object-array elements) to the
    /// owning `(object_handle, leaf_member_name)`.
    pub(crate) fn csp_resolve_member_owner(
        &self,
        from: usize,
        e: &Expression,
    ) -> Option<(usize, String)> {
        let mut path = Self::csp_member_path(e)?;
        if path.first().is_some_and(|m| m == "this") {
            path.remove(0);
        }
        let (leaf, hops) = path.split_last()?;
        let h = hops.iter().try_fold(from, |h, m| {
            if let Some((arr, k)) = m.split_once('[') {
                let k = k.strip_suffix(']')?;
                return self
                    .read_coll_elem(&format!("{h}#{arr}[{k}]"))
                    .and_then(|v| v.to_u64())
                    .map(|v| v as usize)
                    .filter(|&h| h != 0);
            }
            let next = self.csp_class_handle(h, m);
            (next != 0).then_some(next)
        })?;
        Some((h, leaf.clone()))
    }

    /// Whether the member path `e` spells, read from the object `from`, passes
    /// through `target` before its last member (`owner.p.x`, `p.sum()`).
    fn csp_path_reaches(&self, from: usize, e: &Expression, target: usize) -> bool {
        self.csp_path_reaches_any(from, e, &[target])
    }

    /// The same for any object of `targets`.
    pub(crate) fn csp_path_reaches_any(
        &self,
        from: usize,
        e: &Expression,
        targets: &[usize],
    ) -> bool {
        let mut path = match &e.kind {
            ExprKind::Ident(h) => h.path.iter().map(|s| s.name.name.clone()).collect(),
            ExprKind::MemberAccess(_bx_member_access2) => { Self::csp_member_path(e).unwrap_or_default() },
            _ => return false,
        };
        if path.first().is_some_and(|m| m == "this") {
            path.remove(0);
        }
        let Some((_, hops)) = path.split_last() else {
            return false;
        };
        let mut cur = from;
        hops.iter().any(|m| {
            cur = self.csp_class_handle(cur, m);
            cur != 0 && targets.contains(&cur)
        })
    }

    /// The object held by class-typed member `m` of `obj` (a class type
    /// parameter counts as its binding), 0 for null or for a member that is
    /// not a class handle.
    fn csp_class_handle(&self, obj: usize, m: &str) -> usize {
        match self.prop_class_or_spec_type(obj, m) {
            Some(_) => self.member_handle(obj, m).unwrap_or(0),
            None => 0,
        }
    }

    /// Whether some item of `constraints` may read member `prop`: a name or
    /// member access spelled `prop` anywhere in it. An expression form the
    /// walk does not look inside counts as a read.
    fn csp_constraints_read(prop: &str, constraints: &[ClassConstraint]) -> bool {
        let leaf = |x: &Expression| match &x.kind {
            ExprKind::Ident(h) => h.path.iter().any(|s| s.name.name == prop),
            ExprKind::MemberAccess(bx_member_access3) => { let member = &bx_member_access3.member; member.name == prop },
            ExprKind::Number(_) => false,
            ExprKind::StringLiteral(_) => false,
            ExprKind::Unary { .. } => false,
            ExprKind::Binary { .. } => false,
            ExprKind::Conditional { .. } => false,
            ExprKind::Concatenation(_) => false,
            ExprKind::Replication(_bx_replication) => false,
            ExprKind::Call(_bx_call) => false,
            ExprKind::SystemCall(_bx_system_call) => false,
            ExprKind::Inside(_bx_inside) => false,
            ExprKind::Paren(_) => false,
            ExprKind::Index { .. } => false,
            ExprKind::RangeSelect(_bx_range_select) => false,
            ExprKind::Range(..) => false,
            ExprKind::Dollar => false,
            ExprKind::Null => false,
            ExprKind::This => false,
            ExprKind::Empty => false,
            _ => true,
        };
        Self::csp_constraints_match(constraints, &leaf, &|n| n == prop)
    }

    /// Whether `leaf` holds for some expression node of `constraints`, or
    /// `name` for a name a `solve` item lists.
    pub(crate) fn csp_constraints_match(
        constraints: &[ClassConstraint],
        leaf: &dyn Fn(&Expression) -> bool,
        name: &dyn Fn(&str) -> bool,
    ) -> bool {
        constraints
            .iter()
            .any(|c| c.items.iter().any(|it| Self::csp_item_match(it, leaf, name)))
    }

    /// `csp_constraints_match` for one item.
    pub(crate) fn csp_item_match(
        it: &ConstraintItem,
        leaf: &dyn Fn(&Expression) -> bool,
        name: &dyn Fn(&str) -> bool,
    ) -> bool {
        let reads = |e: &Expression| {
            let mut hit = false;
            Self::walk_operands(e, &mut |x| hit |= leaf(x));
            hit
        };
        let mut hit = false;
        Self::csp_item_walk(it, &mut |i| {
                    hit |= match i {
                        ConstraintItem::Expr(e) | ConstraintItem::DisableSoft { expr: e, .. } => reads(e),
                        ConstraintItem::Inside {
                            expr,
                            range,
                            dist_weights,
                            ..
                        } => {
                            reads(expr)
                                || range.iter().any(|r| match r {
                                    ConstraintRange::Value(v) => reads(v),
                                    ConstraintRange::Range { lo, hi } => reads(lo) || reads(hi),
                                })
                                || dist_weights.iter().flatten().any(|w| match w {
                                    DistWeight::Each(e) | DistWeight::Total(e) | DistWeight::Default(e) => reads(e),
                                })
                        }
                        ConstraintItem::Implication { condition, .. }
                        | ConstraintItem::IfElse { condition, .. } => reads(condition),
                        ConstraintItem::Foreach { array, .. } => reads(array),
                        ConstraintItem::Solve {
                            before,
                            after,
                            before_paths,
                            after_paths,
                            ..
                        } => {
                            before.iter().chain(after).any(|n| name(&n.name))
                                || before_paths.iter().chain(after_paths).any(reads)
                        }
                        ConstraintItem::Unique { exprs, .. } => exprs.iter().any(reads),
                        ConstraintItem::Soft(_) | ConstraintItem::Block(_) => false,
            }
        });
        hit
    }

    /// §18.5.9: the rand sub-objects of sub-object `sub` (member path
    /// `prefix`), recursively, as `prefix.member`. A null member holds no
    /// object; an array of handles, a shared object or a cycle keeps the
    /// whole set out of the joint solve (None).
    fn rand_csp_nested_subs(
        &self,
        prefix: &str,
        sub: usize,
        root: usize,
        seen: &mut HashSet<usize>,
        out: &mut Vec<(String, usize)>,
        depth: u32,
    ) -> Option<()> {
        if depth > 8 {
            return None;
        }
        let rand_disabled = self
            .rand_mode_disabled
            .get(&sub)
            .cloned()
            .unwrap_or_default();
        let mut cur = self.heap.get(sub)?.as_ref().map(|i| i.class_name.to_string());
        let mut members: Vec<String> = Vec::new();
        let mut arrays: Vec<String> = Vec::new();
        let mut hops = 0;
        while let Some(cn) = cur {
            hops += 1;
            if hops > 64 {
                break;
            }
            let cd = self.module.classes.get(&cn)?;
            for m in self.randomize_members(sub, cd, &rand_disabled) {
                let Some(sig) = cd.properties.get(&m) else {
                    continue;
                };
                // A fixed, dynamic or queue array of handles joins element
                // by element, as one of the solved object does; its element
                // type may be a class specialization (`policy #(T) q[$]`).
                let is_arr =
                    cd.array_properties.contains_key(&m) || cd.queue_properties.contains_key(&m);
                let is_obj = sig
                    .type_name
                    .as_ref()
                    .is_some_and(|tn| self.module.classes.contains_key(tn.as_str()))
                    || (is_arr && self.prop_class_type(sub, &m).is_some());
                if !is_obj {
                    continue;
                }
                if cd.array_nd_properties.contains_key(&m) || cd.assoc_properties.contains_key(&m)
                {
                    return None;
                }
                if is_arr {
                    if !arrays.contains(&m) {
                        arrays.push(m);
                    }
                } else if !members.contains(&m) {
                    members.push(m);
                }
            }
            cur = cd.extends.clone();
        }
        for m in arrays {
            let keys = self.rand_child_collection_keys(sub, &m)?;
            let scoped = format!("{}#{}[", sub, m);
            for k in keys {
                let idx = k
                    .strip_prefix(&scoped)
                    .and_then(|r| r.strip_suffix(']'))
                    .and_then(|r| r.parse::<i64>().ok())?;
                let h = self
                    .read_coll_elem(&k)
                    .and_then(|v| v.to_u64())
                    .unwrap_or(0) as usize;
                if h == 0 || self.heap.get(h).and_then(|o| o.as_ref()).is_none() {
                    continue;
                }
                // §18.8: an element whose rand_mode is off is not solved.
                if rand_disabled.contains(&format!("{}[{}]", m, idx)) {
                    continue;
                }
                if h == root || !seen.insert(h) {
                    return None;
                }
                let path = format!("{}.{}[{}]", prefix, m, idx);
                out.push((path.clone(), h));
                self.rand_csp_nested_subs(&path, h, root, seen, out, depth + 1)?;
            }
        }
        for m in members {
            let h = self.member_handle(sub, &m).unwrap_or(0);
            if h == 0 || self.heap.get(h).and_then(|o| o.as_ref()).is_none() {
                continue;
            }
            if h == root || !seen.insert(h) {
                return None;
            }
            let path = format!("{}.{}", prefix, m);
            out.push((path.clone(), h));
            self.rand_csp_nested_subs(&path, h, root, seen, out, depth + 1)?;
        }
        Some(())
    }

    /// Some constraint reads the size of the collection `prop`.
    fn csp_obj_sized(prop: &str, constraints: &[ClassConstraint]) -> bool {
        let mut hit = false;
        for c in constraints {
            for it in &c.items {
                Self::csp_item_exprs(it, &mut |e| {
                    Self::walk_operands(e, &mut |x| match &x.kind {
                        ExprKind::Call(bx_call1) => {let func = &bx_call1.func;
                            if let ExprKind::MemberAccess(bx_member_access4) = &func.kind
                                && bx_member_access4.member.name == "size"
                                && Self::member_chain(&bx_member_access4.expr)
                                    .is_some_and(|n| n.last() == Some(&prop.to_string()))
                            {let (_expr, _member) = (&bx_member_access4.expr, &bx_member_access4.member);
                                hit = true;
                            }
                            if let ExprKind::Ident(h) = &func.kind
                                && h.path.len() >= 2
                                && h.path.last().is_some_and(|s| s.name.name == "size")
                                && h.path[h.path.len() - 2].name.name == prop
                            {
                                hit = true;
                            }
                        }
                        ExprKind::SystemCall(bx_system_call1) if bx_system_call1.name == "$size" => {let (_name, args) = (&bx_system_call1.name, &bx_system_call1.args);
                            if args
                                .first()
                                .and_then(Self::member_chain)
                                .is_some_and(|n| n.last() == Some(&prop.to_string()))
                            {
                                hit = true;
                            }
                        }
                        _ => {}
                    })
                });
            }
        }
        hit
    }

    /// Visit every expression an item holds (dist weights and `solve`
    /// operand paths included), nested items too.
    pub(super) fn csp_item_exprs(it: &ConstraintItem, f: &mut dyn FnMut(&Expression)) {
        match it {
            ConstraintItem::Expr(e) | ConstraintItem::DisableSoft { expr: e, .. } => f(e),
            ConstraintItem::Inside {
                expr,
                range,
                dist_weights,
                ..
            } => {
                f(expr);
                for r in range {
                    match r {
                        ConstraintRange::Value(v) => f(v),
                        ConstraintRange::Range { lo, hi } => {
                            f(lo);
                            f(hi);
                        }
                    }
                }
                for w in dist_weights.iter().flatten() {
                    match w {
                        DistWeight::Each(e) | DistWeight::Total(e) | DistWeight::Default(e) => f(e),
                    }
                }
            }
            ConstraintItem::Implication {
                condition,
                constraint,
                ..
            } => {
                f(condition);
                Self::csp_item_exprs(constraint, f);
            }
            ConstraintItem::IfElse {
                condition,
                then_item,
                else_item,
                ..
            } => {
                f(condition);
                Self::csp_item_exprs(then_item, f);
                if let Some(e) = else_item {
                    Self::csp_item_exprs(e, f);
                }
            }
            ConstraintItem::Foreach { array, item, .. } => {
                f(array);
                Self::csp_item_exprs(item, f);
            }
            ConstraintItem::Solve {
                before_paths,
                after_paths,
                ..
            } => {
                before_paths.iter().chain(after_paths).for_each(f);
            }
            ConstraintItem::Soft(i) => Self::csp_item_exprs(i, f),
            ConstraintItem::Block(items) => {
                for i in items {
                    Self::csp_item_exprs(i, f);
                }
            }
            ConstraintItem::Unique { exprs, .. } => exprs.iter().for_each(f),
        }
    }

    /// The same, mutably; false as soon as `f` refuses an expression.
    pub(super) fn csp_item_exprs_mut(
        it: &mut ConstraintItem,
        f: &mut dyn FnMut(&mut Expression) -> bool,
    ) -> bool {
        match it {
            ConstraintItem::Expr(e) | ConstraintItem::DisableSoft { expr: e, .. } => f(e),
            ConstraintItem::Inside {
                expr,
                range,
                dist_weights,
                ..
            } => {
                let mut ok = f(expr);
                for r in range.iter_mut() {
                    match r {
                        ConstraintRange::Value(v) => ok &= f(v),
                        ConstraintRange::Range { lo, hi } => {
                            ok &= f(lo);
                            ok &= f(hi);
                        }
                    }
                }
                for w in dist_weights.iter_mut().flatten() {
                    match w {
                        DistWeight::Each(e) | DistWeight::Total(e) | DistWeight::Default(e) => ok &= f(e),
                    }
                }
                ok
            }
            ConstraintItem::Implication {
                condition,
                constraint,
                ..
            } => f(condition) && Self::csp_item_exprs_mut(constraint, f),
            ConstraintItem::IfElse {
                condition,
                then_item,
                else_item,
                ..
            } => {
                f(condition)
                    && Self::csp_item_exprs_mut(then_item, f)
                    && else_item
                        .as_mut()
                        .is_none_or(|e| Self::csp_item_exprs_mut(e, f))
            }
            ConstraintItem::Foreach { array, item, .. } => {
                f(array) && Self::csp_item_exprs_mut(item, f)
            }
            ConstraintItem::Solve {
                before_paths,
                after_paths,
                ..
            } => before_paths.iter_mut().chain(after_paths.iter_mut()).all(f),
            ConstraintItem::Soft(i) => Self::csp_item_exprs_mut(i, f),
            ConstraintItem::Block(items) => {
                items.iter_mut().all(|i| Self::csp_item_exprs_mut(i, f))
            }
            ConstraintItem::Unique { exprs, .. } => exprs.iter_mut().all(f),
        }
    }

    /// The direct sub-expressions of `e`, mutably (selects of identifier
    /// path segments included).
    pub(super) fn csp_children_mut(e: &mut Expression) -> Vec<&mut Expression> {
        let mut out: Vec<&mut Expression> = Vec::new();
        match &mut e.kind {
            ExprKind::Ident(h) => {
                for s in &mut h.path {
                    out.extend(s.selects.iter_mut());
                }
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => out.push(operand),
            ExprKind::Binary { left, right, .. } | ExprKind::Range(left, right) => {
                out.push(left);
                out.push(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                out.push(condition);
                out.push(then_expr);
                out.push(else_expr);
            }
            ExprKind::Concatenation(xs) => {
                out.extend(xs.iter_mut())
             },
            ExprKind::SystemCall(bx_system_call2) => {let xs = &mut bx_system_call2.args;
                out.extend(xs.iter_mut())
             }
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&mut bx_replication1.count, &mut bx_replication1.exprs);
                out.push(count);
                out.extend(exprs.iter_mut());
            }
            ExprKind::Call(bx_call2) => {let (func, args) = (&mut bx_call2.func, &mut bx_call2.args);
                out.push(func);
                out.extend(args.iter_mut());
            }
            ExprKind::Inside(bx_inside1) => {let (expr, ranges) = (&mut bx_inside1.expr, &mut bx_inside1.ranges);
                out.push(expr);
                out.extend(ranges.iter_mut());
            }
            ExprKind::MemberAccess(bx_member_access5) => { let expr = &mut bx_member_access5.expr; out.push(expr) },
            ExprKind::Index { expr, index } => {
                out.push(expr);
                out.push(index);
            }
            ExprKind::RangeSelect(bx_range_select1) => {let (expr, left, right) = (&mut bx_range_select1.expr, &mut bx_range_select1.left, &mut bx_range_select1.right);
                out.push(expr);
                out.push(left);
                out.push(right);
            }
            ExprKind::WithClause { expr, filter } => {
                out.push(expr);
                out.push(filter);
            }
            _ => {}
        }
        out
    }

    // -----------------------------------------------------------------
    // Element names
    // -----------------------------------------------------------------

    /// A select index known before the solve: a literal, or an expression
    /// of literals.
    fn csp_obj_index(&mut self, e: &Expression) -> Option<i64> {
        if let Some(k) = Self::try_const_u64(e) {
            return i64::try_from(k).ok();
        }
        let mut names = false;
        Self::walk_operands(e, &mut |x| {
            if matches!(
                x.kind,
                ExprKind::Ident(_) | ExprKind::Call(_) | ExprKind::MemberAccess(_)
            ) {
                names = true;
            }
        });
        if names {
            return None;
        }
        let v = self.eval_expr(e);
        if v.has_xz() || v.is_real || v.width == 0 || v.width > 64 {
            return None;
        }
        v.to_i64()
    }

    /// Name every element of an object array of the solve by one segment
    /// (`a[3].x` -> `a[3]` `.x`), bottom-up. False when an element is
    /// picked by an index the solve does not know beforehand.
    pub(super) fn csp_obj_canon(&mut self, e: &mut Expression, obj: &HashSet<String>) -> bool {
        for c in Self::csp_children_mut(e) {
            if !self.csp_obj_canon(c, obj) {
                return false;
            }
        }
        let span = e.span;
        match &mut e.kind {
            ExprKind::Ident(h) => {
                let mut changed = false;
                for j in 0..h.path.len().min(2) {
                    if j == 1 && h.path[0].name.name != "this" {
                        break;
                    }
                    if !obj.contains(&h.path[j].name.name) || h.path[j].selects.is_empty() {
                        continue;
                    }
                    if h.path[j].selects.len() != 1 {
                        return false;
                    }
                    let Some(k) = self.csp_obj_index(&h.path[j].selects[0]) else {
                        return false;
                    };
                    let s = &mut h.path[j];
                    s.name.name = format!("{}[{}]", s.name.name, k);
                    s.selects.clear();
                    changed = true;
                }
                if changed {
                    h.cached_signal_id.set(None);
                    h.cached_resolved_name = crate::ast::cache::NameCache::new();
                    e.cached_width.set(None);
                }
                true
            }
            ExprKind::Index { expr, index } => {
                let ExprKind::Ident(h) = &expr.kind else {
                    return true;
                };
                let n = h.path.len();
                if h.root.is_some()
                    || h.path.iter().any(|s| !s.selects.is_empty())
                    || !(n == 1 || (n == 2 && h.path[0].name.name == "this"))
                    || !obj.contains(&h.path[n - 1].name.name)
                {
                    return true;
                }
                let Some(k) = self.csp_obj_index(index) else {
                    return false;
                };
                let mut path = h.path.clone();
                path[n - 1].name.name = format!("{}[{}]", path[n - 1].name.name, k);
                *e = ident_expr(path, span);
                true
            }
            ExprKind::MemberAccess(bx_member_access6) => {let (expr, member) = (&mut bx_member_access6.expr, &mut bx_member_access6.member);
                // `a[k].x` held as a member access over the element:
                // one identifier path, as the parser shapes `a.b.x`.
                if let ExprKind::Ident(h) = &expr.kind
                    && h.root.is_none()
                    && h.path.iter().any(|s| csp_obj_split_set(&s.name.name, obj))
                    && h.path.last().is_some_and(|s| s.selects.is_empty())
                {
                    let mut path = h.path.clone();
                    path.push(seg(&member.name, member.span));
                    *e = ident_expr(path, span);
                }
                true
            }
            _ => true,
        }
    }

    /// The evaluator's spelling of a solver expression: every element name
    /// `a[k]` gets its select back. None when nothing changes.
    pub(super) fn csp_obj_real(e: &Expression) -> Option<Expression> {
        if !csp_obj_active() {
            return None;
        }
        let mut hit = false;
        Self::walk_operands(e, &mut |x| {
            if let ExprKind::Ident(h) = &x.kind
                && h.path.iter().any(|s| csp_obj_split(&s.name.name).is_some())
            {
                hit = true;
            }
        });
        if !hit {
            return None;
        }
        let mut out = e.clone();
        Self::csp_obj_real_mut(&mut out);
        Some(out)
    }

    fn csp_obj_real_mut(e: &mut Expression) {
        for c in Self::csp_children_mut(e) {
            Self::csp_obj_real_mut(c);
        }
        let span = e.span;
        let ExprKind::Ident(h) = &e.kind else {
            return;
        };
        let Some((j, (arr, k))) = h
            .path
            .iter()
            .enumerate()
            .find_map(|(j, s)| csp_obj_split(&s.name.name).map(|x| (j, x)))
        else {
            return;
        };
        // As the parser shapes `arr[k].a.b[i]`: an index over the array,
        // then member accesses, each select an index of its own.
        let mut head: Vec<crate::ast::expr::HierPathSegment> = h.path[..j].to_vec();
        head.push(seg(&arr, h.path[j].name.span));
        let mut out = Expression::new(
            ExprKind::Index {
                expr: Box::new(ident_expr(head, span)),
                index: Box::new(Self::literal_of(&Self::signed_loop_val(k), span)),
            },
            span,
        );
        for s in &h.path[j + 1..] {
            // An element of an object array a sub-object holds
            // (`a[0].q[1].x`) gets its select back too.
            let (name, elem) = match csp_obj_split(&s.name.name) {
                Some((arr, k)) => (
                    crate::ast::Identifier {
                        name: arr,
                        span: s.name.span,
                    },
                    Some(k),
                ),
                None => (s.name.clone(), None),
            };
            out = Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(out),
                    member: name,
                    scoped: false,
                })),
                span,
            );
            if let Some(k) = elem {
                out = Expression::new(
                    ExprKind::Index {
                        expr: Box::new(out),
                        index: Box::new(Self::literal_of(&Self::signed_loop_val(k), span)),
                    },
                    span,
                );
            }
            for x in &s.selects {
                out = Expression::new(
                    ExprKind::Index {
                        expr: Box::new(out),
                        index: Box::new(x.clone()),
                    },
                    span,
                );
            }
        }
        *e = out;
    }

    /// `csp_obj_real` over a whole item.
    pub(super) fn csp_obj_real_item(it: &ConstraintItem) -> ConstraintItem {
        let mut out = it.clone();
        if csp_obj_active() {
            Self::csp_item_exprs_mut(&mut out, &mut |e| {
                if let Some(r) = Self::csp_obj_real(e) {
                    *e = r;
                }
                true
            });
        }
        out
    }

    // -----------------------------------------------------------------
    // Unrolling
    // -----------------------------------------------------------------

    /// The parent's constraint set as the joint solve reads it: each
    /// `foreach` that picks an element of an object array by its loop index
    /// unrolled, and every element named by one segment. None when an
    /// element is picked by a random index, or such a loop cannot be
    /// unrolled.
    pub(super) fn csp_obj_prepare(
        &mut self,
        csp: &Csp,
        constraints: &[ClassConstraint],
        obj: &HashSet<String>,
        subs: &[(String, usize)],
    ) -> Option<Vec<ClassConstraint>> {
        // The element indices of each object array the solve holds.
        let mut elems: HashMap<String, Vec<i64>> = HashMap::default();
        for (p, _) in subs {
            if let Some((arr, k)) = p
                .split_once('[')
                .and_then(|(a, r)| Some((a, r.strip_suffix(']')?.parse::<i64>().ok()?)))
                && obj.contains(arr)
            {
                elems.entry(arr.to_string()).or_default().push(k);
            }
        }
        let mut out = Vec::with_capacity(constraints.len());
        for c in constraints {
            let mut items = Vec::with_capacity(c.items.len());
            for it in &c.items {
                let mut split = Vec::new();
                Self::csp_obj_split_picks(it, &elems, &mut split);
                for it in &split {
                    self.csp_unroll_item(csp.handle, Some((csp, obj)), it, &mut items)?;
                }
            }
            for it in &mut items {
                if !Self::csp_item_exprs_mut(it, &mut |e| self.csp_obj_canon(e, obj)) {
                    return None;
                }
            }
            let mut c2 = c.clone();
            c2.items = items;
            out.push(c2);
        }
        Some(out)
    }

    /// §18.5.9: an element of an object array picked by a variable
    /// (`probe == h[pick].x`) is one implication per element the solve
    /// holds (`pick == k -> probe == h[k].x`), and the picker stays within
    /// those indices: any other index names no object, which no assignment
    /// satisfies. Only a plain-identifier picker is split; anything else is
    /// left for `csp_obj_canon` to refuse.
    fn csp_obj_split_picks(
        it: &ConstraintItem,
        elems: &HashMap<String, Vec<i64>>,
        out: &mut Vec<ConstraintItem>,
    ) {
        // A `foreach` index is a constant per unrolled copy, not a picker.
        fn loop_vars(it: &ConstraintItem, out: &mut HashSet<String>) {
            match it {
                ConstraintItem::Foreach { vars, item, .. } => {
                    out.extend(vars.iter().flatten().map(|v| v.name.clone()));
                    loop_vars(item, out);
                }
                ConstraintItem::Implication { constraint: b, .. } | ConstraintItem::Soft(b) => {
                    loop_vars(b, out)
                }
                ConstraintItem::IfElse {
                    then_item,
                    else_item,
                    ..
                } => {
                    loop_vars(then_item, out);
                    if let Some(e) = else_item {
                        loop_vars(e, out);
                    }
                }
                ConstraintItem::Block(items) => items.iter().for_each(|i| loop_vars(i, out)),
                _ => {}
            }
        }
        // The array and the picker of the first `arr[name]` in `e`.
        fn find(
            e: &mut Expression,
            elems: &HashMap<String, Vec<i64>>,
            skip: &HashSet<String>,
        ) -> Option<(String, String)> {
            let picked = |arr: &str, sel: &Expression| -> Option<(String, String)> {
                let ExprKind::Ident(p) = &sel.kind else {
                    return None;
                };
                let [s] = p.path.as_slice() else {
                    return None;
                };
                (p.root.is_none()
                    && s.selects.is_empty()
                    && elems.contains_key(arr)
                    && !skip.contains(&s.name.name))
                .then(|| (arr.to_string(), s.name.name.clone()))
            };
            let hit = match &e.kind {
                ExprKind::Ident(h) if h.root.is_none() => h
                    .path
                    .iter()
                    .take(if h.path[0].name.name == "this" { 2 } else { 1 })
                    .find_map(|s| match s.selects.as_slice() {
                        [sel] => picked(&s.name.name, sel),
                        _ => None,
                    }),
                ExprKind::Index { expr, index } => match &expr.kind {
                    ExprKind::Ident(h)
                        if h.root.is_none() && h.path.iter().all(|s| s.selects.is_empty()) =>
                    {
                        h.path.last().and_then(|s| picked(&s.name.name, index))
                    }
                    _ => None,
                },
                _ => None,
            };
            hit.or_else(|| {
                Simulator::csp_children_mut(e)
                    .into_iter()
                    .find_map(|c| find(c, elems, skip))
            })
        }
        // `arr[name]` -> `arr[k]` throughout `e`.
        fn subst(e: &mut Expression, arr: &str, name: &str, k: i64) {
            let is_picker = |sel: &Expression| {
                matches!(&sel.kind, ExprKind::Ident(p)
                    if p.root.is_none() && p.path.len() == 1 && p.path[0].selects.is_empty()
                        && p.path[0].name.name == name)
            };
            match &mut e.kind {
                ExprKind::Ident(h) if h.root.is_none() => {
                    let n = if h.path[0].name.name == "this" { 2 } else { 1 };
                    for s in h.path.iter_mut().take(n) {
                        if s.name.name == arr && s.selects.len() == 1 && is_picker(&s.selects[0]) {
                            s.selects[0] = Simulator::csp_int_lit(k, s.selects[0].span);
                            h.cached_signal_id.set(None);
                            h.cached_resolved_name = crate::ast::cache::NameCache::new();
                            e.cached_width.set(None);
                            break;
                        }
                    }
                }
                ExprKind::Index { expr, index }
                    if is_picker(index)
                        && matches!(&expr.kind, ExprKind::Ident(h)
                            if h.path.last().is_some_and(|s| s.name.name == arr)) =>
                {
                    **index = Simulator::csp_int_lit(k, index.span);
                }
                _ => {}
            }
            for c in Simulator::csp_children_mut(e) {
                subst(c, arr, name, k);
            }
        }
        fn lower(
            mut item: ConstraintItem,
            elems: &HashMap<String, Vec<i64>>,
            skip: &HashSet<String>,
            splits_left: usize,
        ) -> ConstraintItem {
            if splits_left == 0 {
                return item;
            }
            let mut pick = None;
            // A generated index bound belongs to the item that evaluates
            // the access. A pick in the condition is unconditional here,
            // while a pick in the body belongs under that condition.
            match &mut item {
                ConstraintItem::Implication { condition, .. }
                | ConstraintItem::IfElse { condition, .. } => {
                    pick = find(condition, elems, skip);
                }
                ConstraintItem::Foreach { array, .. } => {
                    pick = find(array, elems, skip);
                }
                ConstraintItem::Block(_) | ConstraintItem::Soft(_) => {}
                _ => {
                    Simulator::csp_item_exprs_mut(&mut item, &mut |e| {
                        if pick.is_none() {
                            pick = find(e, elems, skip);
                        }
                        pick.is_none()
                    });
                }
            }
            if let Some((arr, name)) = pick {
                let span = crate::ast::Span::dummy();
                let picker = ident_expr(vec![seg(&name, span)], span);
                let keys = &elems[&arr];
                let mut items = Vec::with_capacity(keys.len() + 1);
                for &k in keys {
                    let mut body = item.clone();
                    Simulator::csp_item_exprs_mut(&mut body, &mut |e| {
                        subst(e, &arr, &name, k);
                        true
                    });
                    items.push(ConstraintItem::Implication {
                        condition: Expression::new(
                            ExprKind::Binary {
                                op: BinaryOp::Eq,
                                left: Box::new(picker.clone()),
                                right: Box::new(Simulator::csp_int_lit(k, span)),
                            },
                            span,
                        ),
                        constraint: Box::new(lower(body, elems, skip, splits_left - 1)),
                        span,
                    });
                }
                items.push(ConstraintItem::Inside {
                    expr: picker,
                    range: keys
                        .iter()
                        .map(|&k| ConstraintRange::Value(Simulator::csp_int_lit(k, span)))
                        .collect(),
                    is_dist: false,
                    dist_weights: Vec::new(),
                    span,
                });
                return ConstraintItem::Block(items);
            }

            let child = |child| lower(child, elems, skip, splits_left);
            match &mut item {
                ConstraintItem::Implication { constraint, .. }
                | ConstraintItem::Foreach { item: constraint, .. }
                | ConstraintItem::Soft(constraint) => {
                    **constraint = child((**constraint).clone());
                }
                ConstraintItem::IfElse { then_item, else_item, .. } => {
                    **then_item = child((**then_item).clone());
                    if let Some(else_item) = else_item {
                        **else_item = child((**else_item).clone());
                    }
                }
                ConstraintItem::Block(items) => {
                    *items = std::mem::take(items).into_iter().map(child).collect();
                }
                _ => {}
            }
            item
        }

        let mut skip = HashSet::default();
        loop_vars(it, &mut skip);
        match lower(it.clone(), elems, &skip, 4) {
            ConstraintItem::Block(items) => out.extend(items),
            item => out.push(item),
        }
    }

    /// A 32-bit signed decimal literal, an `int` like a constant index.
    fn csp_int_lit(k: i64, span: crate::ast::Span) -> Expression {
        Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: Some(32),
                signed: true,
                base: NumberBase::Decimal,
                value: k.to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            })),
            span,
        )
    }

    /// Unroll the `foreach` loops of `it` into `out`. With `parent` (the
    /// enclosing solve and its object arrays) only a loop whose body picks an
    /// element of an object array by a loop index is unrolled; without it
    /// (a sub-object's own items, to be rewritten through its handle) every
    /// loop is. The indices come from the loop's array: an object array, a
    /// solver array, or a fixed-shape member of `handle`.
    pub(crate) fn csp_unroll_item(
        &mut self,
        handle: usize,
        parent: Option<(&Csp, &HashSet<String>)>,
        it: &ConstraintItem,
        out: &mut Vec<ConstraintItem>,
    ) -> Option<()> {
        let one = |me: &mut Self, x: &ConstraintItem| -> Option<Box<ConstraintItem>> {
            let mut v = Vec::new();
            me.csp_unroll_item(handle, parent, x, &mut v)?;
            Some(Box::new(if v.len() == 1 {
                v.pop().unwrap()
            } else {
                ConstraintItem::Block(v)
            }))
        };
        match it {
            ConstraintItem::Foreach {
                array,
                vars,
                item,
                span,
            } => {
                if let Some(items) = self.unroll_assoc_constraint_foreach(handle, array, vars, item) {
                    for body in items {
                        self.csp_unroll_item(handle, parent, &body, out)?;
                    }
                    return Some(());
                }
                let names: Vec<String> = vars.iter().flatten().map(|v| v.name.clone()).collect();
                let unroll = match parent {
                    None => {
                        // A `foreach` over a path through another handle (such
                        // as `item.arr[i]` on the owner) stays as a `Foreach`
                        // item to be prefixed and resolved in the joint `Csp`.
                        Self::foreach_plain_member(array) || Self::csp_member_path(array).is_none()
                    }
                    Some((_, obj)) => Self::csp_obj_picked_by(item, &names, obj),
                };
                if !unroll {
                    out.push(ConstraintItem::Foreach {
                        array: array.clone(),
                        vars: vars.clone(),
                        item: one(self, item)?,
                        span: *span,
                    });
                    return Some(());
                }
                let [Some(iv)] = vars.as_slice() else {
                    return None;
                };
                let idx = self.csp_unroll_indices(handle, parent, array)?;
                for i in idx {
                    let mut body = (**item).clone();
                    let lit = Self::literal_of(&Self::signed_loop_val(i), iv.span);
                    Self::subst_ident_item(&mut body, &iv.name, &lit);
                    self.csp_unroll_item(handle, parent, &body, out)?;
                }
            }
            ConstraintItem::Block(items) => {
                let mut v = Vec::with_capacity(items.len());
                for x in items {
                    self.csp_unroll_item(handle, parent, x, &mut v)?;
                }
                out.push(ConstraintItem::Block(v));
            }
            ConstraintItem::Soft(x) => out.push(ConstraintItem::Soft(one(self, x)?)),
            ConstraintItem::Implication {
                condition,
                constraint,
                span,
            } => out.push(ConstraintItem::Implication {
                condition: condition.clone(),
                constraint: one(self, constraint)?,
                span: *span,
            }),
            ConstraintItem::IfElse {
                condition,
                then_item,
                else_item,
                span,
            } => {
                let else_item = match else_item {
                    Some(e) => Some(one(self, e)?),
                    None => None,
                };
                out.push(ConstraintItem::IfElse {
                    condition: condition.clone(),
                    then_item: one(self, then_item)?,
                    else_item,
                    span: *span,
                });
            }
            _ => out.push(it.clone()),
        }
        Some(())
    }

    /// Some object-array element in `it` is picked by an index reading one
    /// of `vars`.
    fn csp_obj_picked_by(it: &ConstraintItem, vars: &[String], obj: &HashSet<String>) -> bool {
        let reads = |x: &Expression| {
            let mut hit = false;
            Self::walk_operands(x, &mut |y| {
                if let ExprKind::Ident(h) = &y.kind
                    && h.path.len() == 1
                    && vars.contains(&h.path[0].name.name)
                {
                    hit = true;
                }
            });
            hit
        };
        let mut hit = false;
        Self::csp_item_exprs(it, &mut |e| {
            Self::walk_operands(e, &mut |x| match &x.kind {
                ExprKind::Ident(h) => {
                    for s in h.path.iter().take(2) {
                        if obj.contains(&s.name.name) && s.selects.iter().any(reads) {
                            hit = true;
                        }
                    }
                }
                ExprKind::Index { expr, index } => {
                    if let ExprKind::Ident(h) = &expr.kind
                        && h.path.last().is_some_and(|s| obj.contains(&s.name.name))
                        && reads(index)
                    {
                        hit = true;
                    }
                }
                _ => {}
            })
        });
        hit
    }

    /// The first-dimension indices of `foreach (array[i])` for unrolling.
    fn csp_unroll_indices(
        &mut self,
        handle: usize,
        parent: Option<(&Csp, &HashSet<String>)>,
        array: &Expression,
    ) -> Option<Vec<i64>> {
        let name = Self::foreach_base_name(array)?;
        if let Some((csp, obj)) = parent {
            if obj.contains(&name) {
                let keys = self.rand_child_collection_keys(csp.handle, &name)?;
                let prefix = format!("{}#{}[", csp.handle, name);
                return keys
                    .iter()
                    .map(|k| {
                        k.strip_prefix(&prefix)
                            .and_then(|r| r.strip_suffix(']'))
                            .and_then(|r| r.parse::<i64>().ok())
                    })
                    .collect();
            }
            if let Some(a) = csp.arrays.get(&name) {
                return Some(a.elems.iter().map(|e| e.0).collect());
            }
        }
        // A sub-object's state collection of handles (`foreach (ranges[i])
        // … ranges[i].min`) loops over its current elements; a rand one is
        // kept out by `rand_csp_subs`.
        if parent.is_none()
            && Self::foreach_plain_member(array)
            && self.prop_class_type(handle, &name).is_some()
            && !self.is_associative_array(&format!("{handle}#{name}"))
            && let Some(keys) = self.rand_child_collection_keys(handle, &name)
        {
            let prefix = format!("{handle}#{name}[");
            return keys
                .iter()
                .map(|k| k.strip_prefix(&prefix)?.strip_suffix(']')?.parse().ok())
                .collect();
        }
        self.csp_foreach_indices_of(handle, array, &name)
    }
}

fn csp_obj_split_set(name: &str, obj: &HashSet<String>) -> bool {
    name.split_once('[')
        .is_some_and(|(a, r)| obj.contains(a) && r.ends_with(']'))
}
