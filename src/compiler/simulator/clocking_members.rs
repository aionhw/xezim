//! Members and elements below a clockvar: `cb.s.arr[1].v`.
//!
//! §14.3 declares a clockvar with the type of the signal it stands for, so a
//! packed struct or an array of them can be read, driven and waited on by any
//! chain of member and element selects (§7.2, §7.4). `clocking_member_split`
//! finds the clockvar in a path of plain names; here the path may select an
//! element before it names a member.

use super::*;
use crate::ast::expr::HierPathSegment;

impl Simulator {
    /// `e`, a chain that selects an element below a clockvar and then names a
    /// member of it, as one hierarchical name whose segments carry the
    /// selects. None for any other expression, also for a chain that only
    /// names members or only selects, which the callers read already.
    pub(super) fn clocking_member_chain(&self, e: &Expression) -> Option<HierarchicalIdentifier> {
        fn fold(e: &Expression, path: &mut Vec<HierPathSegment>) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => {
                    path.extend(h.path.iter().cloned());
                    !path.is_empty()
                }
                ExprKind::MemberAccess(m) => {
                    let ok = fold(&m.expr, path);
                    path.push(HierPathSegment {
                        name: m.member.clone(),
                        selects: Vec::new(),
                        scoped: false,
                    });
                    ok
                }
                ExprKind::Index { expr, index } => {
                    fold(expr, path)
                        && path.last_mut().is_some_and(|last| {
                            last.selects.push((**index).clone());
                            true
                        })
                }
                _ => false,
            }
        }
        if self.clocking_meta.is_empty()
            || !matches!(e.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_))
            || !self.chain_names_clocking_block(e)
        {
            return None;
        }
        let mut path = Vec::new();
        if !fold(e, &mut path) {
            return None;
        }
        // §27.6: an index of a scope above the block belongs to its name.
        let mut names: Vec<String> = path.iter().map(|s| s.name.name.clone()).collect();
        let block = path.iter().rposition(|s| self.names_clocking_block(&s.name.name))?;
        for (name, seg) in names.iter_mut().zip(&mut path).take(block) {
            for select in seg.selects.drain(..) {
                use std::fmt::Write as _;
                let _ = write!(name, "[{}]", Self::try_const_u64(&select)?);
            }
            seg.name.name.clone_from(name);
        }
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let (_, clockvar) = self.clocking_member_split(&refs)?;
        if clockvar == 1 && self.names_visible_variable(refs[0]) {
            return None;
        }
        path[clockvar..].iter().any(|s| !s.selects.is_empty()).then(|| HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path,
            span: e.span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })
    }

    /// The net or array that clockvar `name` of block `cb` stands for.
    fn clockvar_net(&self, cb: &str, name: &str) -> Option<String> {
        let sig = self.clocking_sig_alias.get(cb).and_then(|m| m.get(name));
        let sig = sig.map_or(name, String::as_str);
        let (_, sigs) = self.clocking_meta.get(cb)?;
        let named = |n: &&(String, bool)| n.0 == sig || n.0.rsplit('.').next() == Some(sig);
        sigs.iter().find(named).map(|(net, _)| net.clone())
    }

    /// §23.9: does `name` name a local of the running subroutine or a property
    /// of its class? Either hides a clocking block of an enclosing scope.
    pub(super) fn names_visible_variable(&self, name: &str) -> bool {
        self.local_stack.last().is_some_and(|frame| frame.contains_key(name))
            || self.this_prop_names_receiver(name)
    }

    /// Does a name of the select chain `e` name a clocking block? Tested on
    /// the names as written, before a path is copied.
    fn chain_names_clocking_block(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => h.path.iter().any(|s| self.names_clocking_block(&s.name.name)),
            ExprKind::MemberAccess(m) => {
                self.names_clocking_block(&m.member.name) || self.chain_names_clocking_block(&m.expr)
            }
            ExprKind::Index { expr, .. } => self.chain_names_clocking_block(expr),
            ExprKind::RangeSelect(r) => self.chain_names_clocking_block(&r.expr),
            _ => false,
        }
    }

    /// §14.13: the value of `e`, a chain of `clocking_member_chain` under any
    /// further bit, part and element selects, taken from the clockvar's
    /// sample. None when `e` is no such chain.
    pub(super) fn clocking_member_chain_read(&mut self, e: &Expression) -> Option<Value> {
        if self.clocking_meta.is_empty() || !self.chain_names_clocking_block(e) {
            return None;
        }
        let mut base = e;
        let mut outer = Vec::new();
        loop {
            match &base.kind {
                ExprKind::Index { expr, .. } => {
                    outer.push(base);
                    base = expr;
                }
                ExprKind::RangeSelect(r) => {
                    outer.push(base);
                    base = &r.expr;
                }
                _ => break,
            }
        }
        // A plain chain of members under a select (`cb.s.v[2]`) is read here
        // too: its member has no sample of its own to select from.
        let chain = match self.clocking_member_chain(base) {
            Some(chain) => chain,
            None if outer.is_empty() => return None,
            None => {
                let flat = Self::member_chain_as_flat_ident(base);
                let ExprKind::Ident(h) = &flat.as_ref().unwrap_or(base).kind else {
                    return None;
                };
                (**h).clone()
            }
        };
        let names: Vec<&str> = chain.path.iter().map(|s| s.name.name.as_str()).collect();
        let (cb, at) = self.clocking_member_split(&names).or_else(|| {
            // An element of an array clockvar (`cb.arr[1]`).
            let at = names.len().checked_sub(1).filter(|&at| at > 0)?;
            let array = self.clocking_array_leaves.contains(names[at])
                && !chain.path[at].selects.is_empty();
            array.then(|| self.resolve_clocking_key(&names[..at])).flatten().map(|cb| (cb, at))
        })?;
        if at == 1 && self.names_visible_variable(names[0]) {
            return None;
        }
        let mut selects = chain.path[at].selects.clone();
        let (sample, net) = if self.clocking_array_leaves.contains(names[at]) && !selects.is_empty()
        {
            // §14.3: each element of an unpacked array has its own sample.
            let mut owner = chain.clone();
            owner.path.truncate(at + 1);
            owner.path[at].selects.clear();
            let owner = Expression::new(ExprKind::Ident(Box::new(owner)), e.span);
            let index = selects.remove(0);
            let sample = self.clocking_array_elem_read(&owner, &index)?;
            let index = self.eval_expr(&index).to_i64()?;
            let net = self.clockvar_net(&cb, names[at])?;
            (sample, Self::name_with_index(&net, index))
        } else {
            self.try_clocking_signal_read_with_net(&names[..=at])?
        };
        let mut target = Self::net_expression(&net, selects, e.span);
        for seg in &chain.path[at + 1..] {
            target = Self::below_net(target, seg);
        }
        for layer in outer.into_iter().rev() {
            let mut l = layer.clone();
            match &mut l.kind {
                ExprKind::Index { expr, .. } => **expr = target,
                ExprKind::RangeSelect(r) => *r.expr = target,
                _ => {}
            }
            l.cached_width = crate::ast::cache::WidthCache::new(None);
            target = l;
        }
        // The indices are the design's, not the sample's.
        let target = self.freeze_lvalue_indices(&target);
        self.eval_over_sample(&net, sample, &target)
    }

    /// The names of a chain of members and selects that selects an element
    /// somewhere, without the selects.
    pub(super) fn member_chain_names(e: &Expression) -> Option<Vec<String>> {
        fn walk(e: &Expression, out: &mut Vec<String>, selects: &mut bool) -> bool {
            match &e.kind {
                ExprKind::Ident(h) => {
                    *selects |= h.path.iter().any(|s| !s.selects.is_empty());
                    out.extend(h.path.iter().map(|s| s.name.name.clone()));
                    true
                }
                ExprKind::MemberAccess(m) => {
                    let ok = walk(&m.expr, out, selects);
                    out.push(m.member.name.clone());
                    ok
                }
                ExprKind::Index { expr, .. } => {
                    *selects = true;
                    walk(expr, out, selects)
                }
                ExprKind::RangeSelect(r) => {
                    *selects = true;
                    walk(&r.expr, out, selects)
                }
                _ => false,
            }
        }
        let (mut names, mut selects) = (Vec::new(), false);
        (walk(e, &mut names, &mut selects) && selects && names.len() >= 3).then_some(names)
    }

    /// §14.5: the signal that `e` names or is a chain of members and constant
    /// selects of (`s` for `s.n[1].a`, `arr[1]` for `arr[1].v`), and that
    /// chain on the signal's own name; None for the chain when `e` is the
    /// whole signal, and None for any other expression.
    pub(super) fn bound_net(&self, e: &Expression) -> Option<(String, Option<Expression>)> {
        fn layers(e: &Expression, out: &mut Vec<Expression>) -> Option<()> {
            match &e.kind {
                ExprKind::Paren(inner) => layers(inner, out)?,
                ExprKind::Ident(h) => {
                    for seg in &h.path {
                        let head = Simulator::net_expression(&seg.name.name, Vec::new(), e.span);
                        out.push(head);
                        for index in &seg.selects {
                            let base = Expression::new(ExprKind::Empty, e.span);
                            out.push(Simulator::select_all(base, std::slice::from_ref(index)));
                        }
                    }
                }
                ExprKind::MemberAccess(m) => {
                    layers(&m.expr, out)?;
                    out.push(Simulator::net_expression(&m.member.name, Vec::new(), e.span));
                }
                ExprKind::Index { expr, .. } => {
                    layers(expr, out)?;
                    out.push(e.clone());
                }
                ExprKind::RangeSelect(r) => {
                    layers(&r.expr, out)?;
                    out.push(e.clone());
                }
                _ => return None,
            }
            Some(())
        }
        let mut chain = Vec::new();
        layers(e, &mut chain)?;
        // The longest name along the chain that is a signal.
        let mut name = String::new();
        let mut net = None;
        for (i, layer) in chain.iter().enumerate() {
            match &layer.kind {
                ExprKind::Ident(h) => {
                    if i > 0 {
                        name.push('.');
                    }
                    name.push_str(&h.path[0].name.name);
                }
                ExprKind::Index { index, .. } => {
                    use std::fmt::Write as _;
                    let index = Self::constant_array_index(index, &self.module)?;
                    let _ = write!(name, "[{index}]");
                }
                ExprKind::RangeSelect(r) => {
                    Self::constant_array_index(&r.left, &self.module)?;
                    Self::constant_array_index(&r.right, &self.module)?;
                    name.push_str("[:]");
                }
                _ => return None,
            }
            if self.signal_name_to_id.contains_key(name.as_str()) {
                net = Some((i + 1, name.clone()));
            }
        }
        let (rest, net) = net?;
        if rest == chain.len() {
            return Some((net, None));
        }
        let mut select = Self::net_expression(&net, Vec::new(), e.span);
        for layer in chain.drain(rest..) {
            select = match layer.kind {
                ExprKind::Ident(h) => Self::below_net(select, &h.path[0]),
                ExprKind::Index { index, .. } => Self::select_all(select, &[*index]),
                ExprKind::RangeSelect(mut r) => {
                    *r.expr = select;
                    Expression::new(ExprKind::RangeSelect(r), e.span)
                }
                _ => return None,
            };
        }
        Some((net, Some(select)))
    }

    /// The value of `e`, a select of signal `net`, while the signal holds
    /// `sample`.
    pub(super) fn eval_over_sample(
        &mut self,
        net: &str,
        sample: Value,
        e: &Expression,
    ) -> Option<Value> {
        let id = self.signal_name_to_id.get(net).copied()?;
        if id >= self.signal_table.len() {
            return None;
        }
        let mut sample = sample.resize(self.signal_widths[id]);
        sample.is_signed = self.signal_table[id].is_signed;
        let live = std::mem::replace(&mut self.signal_table[id], sample);
        self.sync_mirror(id);
        let v = self.eval_expr(e);
        self.signal_table[id] = live;
        self.sync_mirror(id);
        Some(v)
    }

    /// The name of signal `net` as an expression, with `selects`. The index of
    /// an array element (`arr[1]`) is a select of the array.
    pub(super) fn net_expression(
        net: &str,
        selects: Vec<Expression>,
        span: crate::ast::Span,
    ) -> Expression {
        let mut array = net;
        let mut indices = Vec::new();
        while let Some((base, index)) = array.strip_suffix(']').and_then(|n| n.rsplit_once('['))
            && let Ok(index) = index.parse::<i64>()
        {
            indices.push(Self::int_literal_expr(index, span));
            array = base;
        }
        indices.reverse();
        indices.extend(selects);
        let base = Expression::new(
            ExprKind::Ident(Box::new(HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![HierPathSegment {
                    name: crate::ast::Identifier { name: array.to_string(), span },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        );
        Self::select_all(base, &indices)
    }

    /// Member `seg`, with its selects, of `base`: one more name of a plain
    /// path, as a source writes it.
    fn below_net(mut base: Expression, seg: &HierPathSegment) -> Expression {
        let span = base.span;
        let member = if let ExprKind::Ident(h) = &mut base.kind {
            h.path.push(HierPathSegment {
                name: seg.name.clone(),
                selects: Vec::new(),
                scoped: false,
            });
            base
        } else {
            Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(base),
                    member: seg.name.clone(),
                    scoped: false,
                })),
                span,
            )
        };
        Self::select_all(member, &seg.selects)
    }

    fn select_all(base: Expression, selects: &[Expression]) -> Expression {
        selects.iter().fold(base, |base, index| {
            let span = base.span;
            Expression::new(
                ExprKind::Index { expr: Box::new(base), index: Box::new(index.clone()) },
                span,
            )
        })
    }
}
