//! Simulator assertions.

use super::*;
use crate::ast::Span;

/// What one `triggered` / `matched` application tracks
/// (`Simulator::seq_endpoint_spec`).
pub(super) struct SeqEndpointSpec {
    pub(super) key: String,
    pub(super) events: Vec<EventExpr>,
    pub(super) body: Expression,
    /// The actuals a match's values flow out into, with their types;
    /// they take the end-point site's first local-variable slots.
    pub(super) flow: Vec<(String, (u32, bool))>,
    pub(super) scope: String,
}

thread_local! {
    /// §16.13.6: the sequences whose end-point sites are being registered
    /// (`ensure_seq_endpoint`), so a cycle of method reads ends.
    static SEQ_ENDPOINTS_REGISTERING: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl Simulator {
    /// LRM §16.5: edge-detect each registered SVA clock, then for each
    /// fired clock site:
    ///   1. Drain any deferred consequents whose cycle counter reaches 0.
    ///   2. Evaluate the body's antecedent (or whole body if not a
    ///      `|->`/`|=>`/`##N` shape).
    ///   3. If `|=>`, push consequent with cycles_remaining=1.
    ///      If `lhs ##N rhs` (Binary{HashHash, …}), push rhs with N.
    ///      If `|->`, tally `!lhs || rhs` immediately.
    /// LRM §16.5 — run a concurrent assertion's pass/fail action block at a
    /// clock fire (`assert property (...) <pass> else <fail>;`). Cloned out of
    /// the site first so the exec holds no borrow on `sva_sites`. A vacuous pass
    /// must NOT run the pass action, so callers pass `passed=false`/skip there.
    /// §16.8: expand named sequence / property instances (no formals)
    /// nested anywhere in an SVA body, so `a |=> s` sees `s`'s body.
    /// A named sequence/property body without its `@(clk)` wrapper.
    /// §16.13.7: a body carrying local variable initialisers keeps its
    /// wrapper, so the copies initialise at that clock's earliest tick
    /// rather than at the expanding site's leading tick.
    pub(super) fn sva_unclocked(e: &Expression) -> Expression {
        match &e.kind {
            ExprKind::SvaClocked(bx_sva_clocked) => {
                let body = &bx_sva_clocked.body;
                let mut inner = &**body;
                while let ExprKind::Paren(p) = &inner.kind {
                    inner = p;
                }
                if matches!(&inner.kind, ExprKind::SystemCall(bx) if bx.name == "$sva_locals") {
                    e.clone()
                } else {
                    (**body).clone()
                }
            }
            _ => e.clone(),
        }
    }

    /// §16.5 (#1717): an assertion whose antecedent or consequent is a
    /// *referenced* (not inline) sequence or property carries that
    /// declaration's clock inside the body as `SvaClocked{…}` subtrees —
    /// `sa |-> pb` expands to `@(posedge clk) a |-> @(posedge clk) b`. The
    /// parser cannot peel these because it never sees the referenced bodies.
    /// Recover that shared clock from the RAW body — from literal `SvaClocked`
    /// subtrees and from the top-level clocks of the referenced sequence /
    /// property declarations (`sa`, `pb`) — so the assertion routes to a
    /// clocked site (otherwise the operand clock is invisible and the
    /// assertion is silently dropped by the unclocked observed-probe path).
    /// The body itself is returned unchanged: `register_sva_site` expands it,
    /// which strips each referenced declaration's clock (`sva_unclocked`) to
    /// the bare inline form under the site's clock. Returns `None` when there
    /// is no such clock, or more than one distinct clock (a true multi-clock
    /// property, which keeps the current handling).
    pub(super) fn sva_lift_embedded_clock(
        &self,
        e: &Expression,
    ) -> Option<(Vec<crate::ast::stmt::EventExpr>, Expression)> {
        let mut lists: Vec<(String, Vec<crate::ast::stmt::EventExpr>)> = Vec::new();
        let mut seen_subtrees: std::collections::HashSet<String> = Default::default();
        Self::collect_sva_clocks(e, self, &mut lists, &mut seen_subtrees);
        if lists.is_empty() {
            return None;
        }
        let (first_key, _) = &lists[0];
        for (key, _) in &lists[1..] {
            if key != first_key {
                return None;
            }
        }
        // The site's clock is the shared (deduped) event list.
        let site_events = lists[0].1.clone();
        Some((site_events, e.clone()))
    }

    /// §16.16.1: the unique semantic leading clock of a multiclocked
    /// sequence or property, with that clocking event removed from the
    /// body it led: `(@(c) a) ##1 (@(d) b)` leads with `c`, as do
    /// `(@(c) a ##1 @(d) b) |=> e` and `strong(@(c) a ##1 @(d) b)`.
    /// `None` when the leading clock is inherited or not unique.
    pub(super) fn sva_semantic_leading_clock(
        &self,
        e: &Expression,
    ) -> Option<(Vec<crate::ast::stmt::EventExpr>, Expression)> {
        use crate::ast::expr::BinaryOp;
        let (events, body) = match &e.kind {
            ExprKind::Paren(inner) => return self.sva_semantic_leading_clock(inner),
            ExprKind::SvaClocked(bx) => {
                // §16.13.3: a juxtaposed clock nullifies the first.
                let mut events = bx.events.clone();
                let mut body = (*bx.body).clone();
                loop {
                    let mut inner = &body;
                    while let ExprKind::Paren(p) = &inner.kind {
                        inner = p;
                    }
                    match &inner.kind {
                        ExprKind::SvaClocked(bx_inner) => {
                            events = bx_inner.events.clone();
                            body = (*bx_inner.body).clone();
                        }
                        _ => break,
                    }
                }
                (events, body)
            }
            ExprKind::Binary { op, left, right }
                if matches!(
                    op,
                    BinaryOp::SeqAnd | BinaryOp::OrMinusArrow | BinaryOp::OrFatArrow
                ) =>
            {
                let (events, left) = self.sva_semantic_leading_clock(left)?;
                (
                    events,
                    Expression::new(
                        ExprKind::Binary {
                            op: op.clone(),
                            left: Box::new(left),
                            right: right.clone(),
                        },
                        e.span,
                    ),
                )
            }
            ExprKind::Binary {
                op: BinaryOp::SvaDisableIff,
                left,
                right,
            } => {
                let (events, right) = self.sva_semantic_leading_clock(right)?;
                (
                    events,
                    Expression::new(
                        ExprKind::Binary {
                            op: BinaryOp::SvaDisableIff,
                            left: left.clone(),
                            right: Box::new(right),
                        },
                        e.span,
                    ),
                )
            }
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::SvaAnd | BinaryOp::SeqOr) =>
            {
                // The set of leading clocks is the union of the operands';
                // unique only when both lead with the identical clock.
                let (events, left) = self.sva_semantic_leading_clock(left)?;
                let (other, right) = self.sva_semantic_leading_clock(right)?;
                let key = |evs: &[crate::ast::stmt::EventExpr]| {
                    evs.iter()
                        .map(|ev| Self::sva_event_key(ev) + ";")
                        .collect::<String>()
                };
                if key(&events) != key(&other) {
                    return None;
                }
                (
                    events,
                    Expression::new(
                        ExprKind::Binary {
                            op: op.clone(),
                            left: Box::new(left),
                            right: Box::new(right),
                        },
                        e.span,
                    ),
                )
            }
            ExprKind::SystemCall(bx)
                if matches!(
                    bx.name.as_str(),
                    "$sva_strong" | "$sva_weak" | "$sva_not"
                ) && bx.args.len() == 1 =>
            {
                let (events, arg) = self.sva_semantic_leading_clock(&bx.args[0])?;
                (
                    events,
                    Expression::new(
                        ExprKind::SystemCall(Box::new(SystemCallData {
                            name: bx.name.clone(),
                            args: vec![arg],
                        })),
                        e.span,
                    ),
                )
            }
            ExprKind::Unary {
                op: crate::ast::expr::UnaryOp::LogNot,
                operand,
            } => {
                let (events, operand) = self.sva_semantic_leading_clock(operand)?;
                (
                    events,
                    Expression::new(
                        ExprKind::Unary {
                            op: crate::ast::expr::UnaryOp::LogNot,
                            operand: Box::new(operand),
                        },
                        e.span,
                    ),
                )
            }
            // A named instance: the leading clock of its declaration body
            // with actuals substituted (§16.16.1, last rule).
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                let name = self.sva_named_key(e)?;
                let body = self.sva_body_with_defaults(&name)?;
                return self.sva_semantic_leading_clock(&body);
            }
            ExprKind::Call(bx) => {
                let name = self.sva_named_key(&bx.func)?;
                let decl = self.module.property_decls.get(&name)?.clone();
                let map = self.sva_bind_actuals(&name, &bx.args);
                let body = super::elaborate::rewrite_expr(
                    &decl,
                    "",
                    &map,
                    &std::collections::HashSet::new(),
                    &HashMap::default(),
                );
                return self.sva_semantic_leading_clock(&body);
            }
            _ => return None,
        };
        if events.is_empty() || events.iter().any(Self::sva_is_inferred_clock) {
            return None;
        }
        Some((events, body))
    }

    /// §16.13.2: the leading clock of a multiclocked `and`/`or` whose
    /// operands carry their own clocks — `(@(posedge c0) a) and
    /// (@(posedge c1) b)` has no clock of its own, so an attempt starts
    /// at the first operand's clock and each operand then runs on its
    /// own. `None` for any other shape, whose clock is inferred as
    /// usual.
    pub(super) fn sva_leading_embedded_clock(
        &self,
        e: &Expression,
    ) -> Option<Vec<crate::ast::stmt::EventExpr>> {
        use crate::ast::expr::BinaryOp;
        let mut e = e;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ExprKind::Binary { op, left, right } = &e.kind else {
            return None;
        };
        if !matches!(op, BinaryOp::SvaAnd | BinaryOp::SeqOr) {
            return None;
        }
        let mut lists: Vec<(String, Vec<crate::ast::stmt::EventExpr>)> = Vec::new();
        let mut seen: std::collections::HashSet<String> = Default::default();
        Self::collect_sva_clocks(left, self, &mut lists, &mut seen);
        if lists.is_empty() {
            return None;
        }
        let mut right_lists: Vec<(String, Vec<crate::ast::stmt::EventExpr>)> = Vec::new();
        Self::collect_sva_clocks(right, self, &mut right_lists, &mut seen);
        if right_lists.is_empty() {
            return None;
        }
        Some(lists.into_iter().next().unwrap().1)
    }

    /// Collect every clock event vector reachable from `e` as a
    /// canonical-keyed entry in `lists`: literal `SvaClocked` subtrees and
    /// the top-level clock of each referenced named sequence/property. The
    /// `seen` set stops a self-referential declaration from recurring
    /// forever.
    fn collect_sva_clocks(
        e: &Expression,
        sim: &Self,
        lists: &mut Vec<(String, Vec<crate::ast::stmt::EventExpr>)>,
        seen: &mut std::collections::HashSet<String>,
    ) {
        match &e.kind {
            ExprKind::SvaClocked(bx_sva_clocked1) => {let (events, body) = (&bx_sva_clocked1.events, &bx_sva_clocked1.body);
                let evs: Vec<crate::ast::stmt::EventExpr> =
                    events.iter().map(|ev| ev.clone()).collect();
                let mut key = String::new();
                for ev in &evs {
                    key.push_str(&Self::sva_event_key(ev));
                    key.push(';');
                }
                lists.push((key, evs));
                Self::collect_sva_clocks(body, sim, lists, seen);
            }
            // A referenced sequence/property: take the top-level clock of its
            // declaration body, both for a bare `sa` and an instance `sa(…)`.
            // §14.3: `cb.p` names a property declared in clocking block `cb`,
            // kept as `cb::p`; a package-qualified name likewise.
            ExprKind::Ident(h) if h.path.iter().all(|p| p.selects.is_empty()) => {
                let key = sim
                    .sva_named_key(e)
                    .or_else(|| h.path.last().map(|s| s.name.name.clone()));
                if let Some(name) = key {
                    if let Some(body) = sim.sva_instance_clock_body(&name, &[]) {
                        if seen.insert(name.clone()) {
                            Self::collect_sva_clocks(&body, sim, lists, seen);
                        }
                    }
                }
            }
            ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                if let Some(name) = sim.sva_named_key(func) {
                    if let Some(body) = sim.sva_instance_clock_body(&name, args) {
                        if seen.insert(name.clone()) {
                            Self::collect_sva_clocks(&body, sim, lists, seen);
                        }
                    }
                }
                Self::collect_sva_clocks(func, sim, lists, seen);
            }
            ExprKind::Paren(p) => Self::collect_sva_clocks(p, sim, lists, seen),
            ExprKind::Unary { operand, .. } => {
                Self::collect_sva_clocks(operand, sim, lists, seen)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::collect_sva_clocks(left, sim, lists, seen);
                Self::collect_sva_clocks(right, sim, lists, seen);
            }
            ExprKind::SystemCall(bx_system_call) => {let args = &bx_system_call.args;
                for a in args {
                    Self::collect_sva_clocks(a, sim, lists, seen);
                }
            }
            _ => {}
        }
    }

    /// The body of the named sequence or property `key` as instantiated with
    /// `args`, for reading its clock: each formal bound to its actual or its
    /// default. §16.14.7: a clock that is a defaulted `$inferred_clock` is
    /// the clock inferred at the instance, which for an assertion's top-level
    /// instance is the assertion's own inferred clock, so that clocking
    /// event is dropped and the assertion keeps the clock it infers.
    fn sva_instance_clock_body(&self, key: &str, args: &[Expression]) -> Option<Expression> {
        let body = self.module.property_decls.get(key)?;
        if !self.module.property_param_defaults.contains_key(key) && args.is_empty() {
            return Some(body.as_ref().clone());
        }
        let map = self.sva_bind_actuals(key, args);
        let body = super::elaborate::rewrite_expr(
            body,
            "",
            &map,
            &std::collections::HashSet::new(),
            &HashMap::default(),
        );
        Some(Self::sva_drop_inferred_clock(body))
    }

    /// `@($inferred_clock) p` read as `p`.
    pub(super) fn sva_drop_inferred_clock(e: Expression) -> Expression {
        match e.kind {
            ExprKind::SvaClocked(bx_sva_clocked2)
                if !bx_sva_clocked2.events.is_empty()
                    && bx_sva_clocked2.events.iter().all(Self::sva_is_inferred_clock) =>
            {let (_events, body) = (&bx_sva_clocked2.events, &bx_sva_clocked2.body);
                Self::sva_drop_inferred_clock((**body).clone())
            }
            kind => Expression { kind, ..e },
        }
    }

    fn sva_is_inferred_clock(ev: &EventExpr) -> bool {
        ev.edge.is_none()
            && matches!(&ev.expr.kind, ExprKind::SystemCall(__z)
                if matches!(&**__z, SystemCallData { name, args, .. } if name == "$inferred_clock" && args.is_empty()))
    }

    /// Resolve clock defaults at the assertion while retaining any filter
    /// on the property event and on the assertion's own inferred clock.
    pub(in crate::compiler::simulator) fn sva_resolve_inferred_events(
        &self,
        events: &mut [EventExpr],
        inferred: Option<&EventExpr>,
        span: Span,
    ) {
        let scope = self.running_instance_scope();
        for event in events.iter_mut().filter(|ev| Self::sva_is_inferred_clock(ev)) {
            if let Some(mut actual) = self.sva_assertion_clock(inferred, span, scope) {
                if let Some(filter) = event.iff.take() {
                    actual.iff = Some(match actual.iff.take() {
                        Some(outer) => Expression::new(ExprKind::Binary {
                            op: BinaryOp::LogAnd,
                            left: Box::new(outer),
                            right: Box::new(filter),
                        }, span),
                        None => filter,
                    });
                }
                *event = actual;
            }
        }
    }

    /// The clock of an assertion in `scope` that names none: the one
    /// `inferred` from its procedure, else the default clocking's.
    pub(in crate::compiler::simulator) fn sva_assertion_clock(
        &self,
        inferred: Option<&EventExpr>,
        span: Span,
        scope: &str,
    ) -> Option<EventExpr> {
        if let Some(inferred) = inferred {
            return Some(inferred.clone());
        }
        let (clk, edge) = self.default_clocking_in(scope)?;
        let edge = match edge {
            EdgeKind::Negedge => Some(Edge::Negedge),
            EdgeKind::LsbEdge => Some(Edge::Edge),
            EdgeKind::AnyEdge => None,
            EdgeKind::Posedge => Some(Edge::Posedge),
        };
        // `clk` is the signal's full name. Resolved in the instance, it could
        // name a port there instead.
        let expr = match self.signal_name_to_id.get(clk.trim()) {
            Some(&id) => Self::sva_signal_marker(id, span),
            None => Self::flat_name_ident(clk.clone(), span),
        };
        Some(EventExpr {
            expr,
            edge,
            iff: None,
            span,
        })
    }

    /// A canonical, span-independent string for a clock event
    /// (`@(posedge x iff g)`), used to tell whether two embedded clock event
    /// lists describe the same clock. Comparing raw `Debug` output would
    /// differ on every iterator's `Span`, so the clock expression is reduced
    /// to its flat name, a signal marker to its signal.
    fn sva_event_key(ev: &crate::ast::stmt::EventExpr) -> String {
        let edge = match ev.edge {
            Some(crate::ast::stmt::Edge::Posedge) => "posedge ",
            Some(crate::ast::stmt::Edge::Negedge) => "negedge ",
            Some(crate::ast::stmt::Edge::Edge) => "edge ",
            None => "",
        };
        // §16.13.1: two bits of the same vector can be independent
        // clocks. Include the select and guard, without source locations.
        fn hier_name(e: &Expression) -> String {
            match &e.kind {
                ExprKind::Ident(h) => {
                    let mut name = String::new();
                    for seg in &h.path {
                        if !name.is_empty() {
                            name.push_str(if seg.scoped { "::" } else { "." });
                        }
                        name.push_str(&seg.name.name);
                        for select in &seg.selects {
                            name.push_str(&format!("[{}]", hier_name(select)));
                        }
                    }
                    name
                }
                ExprKind::Index { expr, index } => {
                    format!("{}[{}]", hier_name(expr), hier_name(index))
                }
                ExprKind::Number(n) => match &**n {
                    NumberLiteral::Integer { size, signed, base, value, .. } =>
                        format!("{size:?}:{signed}:{base:?}:{value}"),
                    _ => format!("{n:?}"),
                },
                ExprKind::Paren(x) => hier_name(x),
                ExprKind::Binary { op, left, right } =>
                    format!("({}{op:?}{})", hier_name(left), hier_name(right)),
                ExprKind::Unary { op, operand } => format!("{op:?}({})", hier_name(operand)),
                crate::ast::expr::ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                    format!("{}.{}", hier_name(expr), member.name)
                }
                crate::ast::expr::ExprKind::SystemCall(call) if call.name == SVA_SIG_MARKER => {
                    format!("#{:?}", Simulator::sva_signal_marker_id(&call.args))
                }
                _ => format!("{:?}", std::mem::discriminant(&e.kind)),
            }
        }
        let expr = hier_name(&ev.expr);
        match &ev.iff {
            Some(iff) => format!("{}{} iff {}", edge, expr, hier_name(iff)),
            None => format!("{}{}", edge, expr),
        }
    }

    /// §16.5.1: the operands of a named property or sequence are sampled like
    /// those of an assertion written inline. The parser spells `u.st` as a
    /// member access, which the elaborator folds into a hierarchical name in
    /// the top-level process bodies and in every declaration of an inlined
    /// instance, but not in a top-level or package declaration. Unfolded, a
    /// reference rooted at the top module (`t.u.st`) is not among the signals
    /// a concurrent assertion samples, so it read the value the clock edge's
    /// nonblocking assignments had just written, and a hierarchical clock
    /// (`@(posedge u.clk)`) named no signal, so the property never ticked.
    /// Fold those bodies the same way. A body without a member
    /// access is left alone: rebuilding it changes nothing but where it lives
    /// in memory, which cost 0.6% more instructions on a design with 288
    /// named properties.
    pub(super) fn fold_named_sva_members(module: &mut ElaboratedModule) {
        if !module
            .property_decls
            .values()
            .any(|body| Self::has_member_access(body))
        {
            return;
        }
        // §3.12.1: keep `$unit::x` where the scope shadows `x`, as the
        // elaborator's pass over the process bodies does.
        let unit: std::collections::HashSet<String> = module
            .signals
            .keys()
            .filter(|k| k.starts_with("$unit::"))
            .cloned()
            .collect();
        for body in module.property_decls.values_mut() {
            if Self::has_member_access(body) {
                *body = super::elaborate::rewrite_expr(
                    body,
                    "",
                    &HashMap::default(),
                    &unit,
                    &HashMap::default(),
                )
                .into();
            }
        }
    }

    /// Does `e` hold a member access (`u.st`), clocked bodies included?
    pub(super) fn has_member_access(e: &Expression) -> bool {
        let mut hit = false;
        Self::walk_operands(e, &mut |x| match &x.kind {
            ExprKind::MemberAccess(_bx_member_access1) => { hit = true },
            ExprKind::SvaClocked(bx_sva_clocked3) => {let (events, body) = (&bx_sva_clocked3.events, &bx_sva_clocked3.body);
                hit |= Self::has_member_access(body)
                    || events.iter().any(|ev| {
                        Self::has_member_access(&ev.expr)
                            || ev.iff.as_ref().is_some_and(Self::has_member_access)
                    });
            }
            ExprKind::NamedArg(bx_named_arg) => {let expr = &bx_named_arg.expr;
                hit |= expr.as_deref().is_some_and(Self::has_member_access)
            }
            _ => {}
        });
        hit
    }

    /// §16.5.1: a reference into a generate block or an instance-array
    /// element (`blk[1].sig`, `blk[1].mem[2]`) parses as a member access over
    /// a select, which the elaborator leaves alone even in a process body.
    /// Unfolded, the assertion neither sampled it nor kept a `$past` history
    /// of it. Fold each one with constant selects that names a signal or an
    /// unpacked array into the flat name the scope's own code uses
    /// (`blk[1].sig`).
    pub(super) fn sva_fold_scopes(&self, e: &mut Expression) {
        if matches!(e.kind, ExprKind::MemberAccess(_)) {
            if let Some(name) = self.sva_scope_name(e) {
                let span = e.span;
                let seg = crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier { name, span },
                    selects: Vec::new(),
                    scoped: false,
                };
                *e = Self::hier_ident_expr(vec![seg], span);
                return;
            }
        }
        let mut sub = |x: &mut Expression| self.sva_fold_scopes(x);
        match &mut e.kind {
            ExprKind::Unary { operand: x, .. } => { sub(x) },
            ExprKind::Paren(x) => { sub(x) },
            ExprKind::MemberAccess(bx_member_access2) => { let x = &mut bx_member_access2.expr; sub(x) },
            ExprKind::SvaClocked(bx_sva_clocked4) => { let x = &mut bx_sva_clocked4.body; sub(x) },
            ExprKind::Binary { left, right, .. }
            | ExprKind::Index {
                expr: left,
                index: right,
            }
            | ExprKind::Range(left, right) => {
                sub(left);
                sub(right);
            }
            ExprKind::Conditional {
                condition: a,
                then_expr: b,
                else_expr: c,
            } => {
                sub(a);
                sub(b);
                sub(c);
             },
            ExprKind::RangeSelect(bx_range_select) => {let (a, b, c) = (&mut bx_range_select.expr, &mut bx_range_select.left, &mut bx_range_select.right);
                sub(a);
                sub(b);
                sub(c);
             }
            ExprKind::Concatenation(xs) => { xs.iter_mut().for_each(&mut sub) },
            ExprKind::SystemCall(bx_system_call1) => { let xs = &mut bx_system_call1.args; xs.iter_mut().for_each(&mut sub) },
            ExprKind::Call(bx_call1) => { let xs = &mut bx_call1.args; xs.iter_mut().for_each(&mut sub) },
            ExprKind::Replication(bx_replication) => {let (x, xs) = (&mut bx_replication.count, &mut bx_replication.exprs);
                sub(x);
                xs.iter_mut().for_each(&mut sub);
             },
            ExprKind::Inside(bx_inside) => {let (x, xs) = (&mut bx_inside.expr, &mut bx_inside.ranges);
                sub(x);
                xs.iter_mut().for_each(&mut sub);
             }
            _ => {}
        }
    }

    /// The storage `blk[1].sig` names (see `sva_fold_scopes`): `None` unless
    /// the chain has a select, every select is a constant (a generate-block
    /// or instance-array index fixed at elaboration), and it names a signal
    /// or an unpacked array. A variable index (`a[i].f`) is evaluated at
    /// every tick, so folding it would freeze the element it picked.
    pub(super) fn sva_scope_name(&self, e: &Expression) -> Option<String> {
        let chain = Self::member_chain_as_hier_ident(e)?;
        let ExprKind::Ident(h) = &chain.kind else {
            return None;
        };
        let mut sels = h.path.iter().flat_map(|s| &s.selects).peekable();
        if sels.peek().is_none()
            || !sels.all(|x| super::elaborate::const_eval_i64_with_params(x, None).is_some())
        {
            return None;
        }
        let flat = self.member_chain_ident(e)?;
        let ExprKind::Ident(h) = &flat.kind else {
            return None;
        };
        let path = h
            .path
            .iter()
            .map(|s| s.name.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        // §23.8: the name is looked up in the assertion's scope, then in each
        // enclosing one (`cg[1].y` in instance `c` is `c.cg[1].y`).
        let scope = self.active_instance_scope();
        let mut up = scope.as_str();
        loop {
            let name = match up {
                "" => path.clone(),
                _ => format!("{up}.{path}"),
            };
            if self.signal_name_to_id.contains_key(name.as_str())
                || self.array_first_id.contains_key(name.as_str())
                || self.has_array_entry(&name)
                || self.has_array_2d_or_nd(&name)
            {
                return Some(name);
            }
            if up.is_empty() {
                return None;
            }
            up = up.rsplit_once('.').map_or("", |(p, _)| p);
        }
    }

    /// §16.8, §16.12, §26.3: the `property_decls` key of the named sequence
    /// or property a reference names: `name`, or `pkg::name` when it is
    /// qualified by its package (as written, or as the elaborator spells a
    /// reference to a name two packages declare), so each package keeps its
    /// own body.
    pub(super) fn sva_named_key(&self, e: &Expression) -> Option<String> {
        Self::sva_named_key_in(&self.module, e)
    }

    pub(super) fn sva_named_key_in(module: &ElaboratedModule, e: &Expression) -> Option<String> {
        if let ExprKind::Ident(h) = &e.kind
            && let [one] = h.path.as_slice()
        {
            return one.selects.is_empty().then(|| one.name.name.clone());
        }
        let decls = &module.property_decls;
        if decls.is_empty() {
            return None;
        }
        if let ExprKind::Ident(h) = &e.kind
            && let [pkg, leaf] = h.path.as_slice()
            && pkg.selects.is_empty()
            && leaf.selects.is_empty()
        {
            let q = format!("{}::{}", pkg.name.name, leaf.name.name);
            if decls.contains_key(&q) {
                return Some(q);
            }
        }
        if let ExprKind::MemberAccess(m) = &e.kind
            && let ExprKind::Ident(h) = &m.expr.kind
            && let [pkg] = h.path.as_slice()
            && pkg.selects.is_empty()
        {
            let q = format!("{}::{}", pkg.name.name, m.member.name);
            if decls.contains_key(&q) {
                return Some(q);
            }
        }
        // §23.6: one that an instance, an interface or a generate block
        // declares is keyed by its path (`u.s`, `g[1].s`).
        let mut path = String::new();
        Self::sva_path_text(module, e, &mut path)?;
        if decls.contains_key(path.as_str()) {
            return Some(path);
        }
        // §14.3: a sequence or property declared in a clocking block is
        // keyed under the block (`bus.sb::p1`); a hierarchical reference
        // through the block (`bus.sb.p1`, or `b1.sb.p1` through a modport
        // that exposes the block, §25.5.4) replaces the last dot.
        if let Some((scope, leaf)) = path.rsplit_once('.') {
            let q = format!("{scope}::{leaf}");
            if decls.contains_key(&q) {
                return Some(q);
            }
        }
        None
    }

    /// `e` as the hierarchical name of a declaration, its selects constant.
    fn sva_path_text(module: &ElaboratedModule, e: &Expression, out: &mut String) -> Option<()> {
        use std::fmt::Write as _;
        match &e.kind {
            ExprKind::Paren(x) => Self::sva_path_text(module, x, out)?,
            ExprKind::Ident(h) => {
                for (i, seg) in h.path.iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    out.push_str(&seg.name.name);
                    for select in &seg.selects {
                        let _ = write!(out, "[{}]", Self::constant_array_index(select, module)?);
                    }
                }
            }
            ExprKind::MemberAccess(m) => {
                Self::sva_path_text(module, &m.expr, out)?;
                out.push('.');
                out.push_str(&m.member.name);
            }
            ExprKind::Index { expr, index } => {
                Self::sva_path_text(module, expr, out)?;
                let _ = write!(out, "[{}]", Self::constant_array_index(index, module)?);
            }
            _ => return None,
        }
        Some(())
    }

    /// §16.9.11 / §16.13.5 / §16.13.6: what a `head.triggered` /
    /// `head.matched` application tracks: the instance body to run as a
    /// hidden cover-sequence site, the clock it runs on (its own, or the
    /// one inferred from the context where the method appears), and the
    /// actual arguments a match's local values flow out into (§16.10),
    /// each with the width and signedness of the receiving variable.
    /// `None` when `head` names no sequence: a struct or class member, an
    /// event, a plain signal.
    pub(super) fn seq_endpoint_spec(
        &self,
        head: &Expression,
        context: Option<&[EventExpr]>,
        flow_types: &HashMap<String, (u32, bool)>,
    ) -> Option<SeqEndpointSpec> {
        let mut e = head;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        // The declaration key a reference names, including an inlined
        // instance's path key (`dut.s`).
        let decl_key = |x: &Expression| -> Option<String> {
            if let Some(k) = self.sva_named_key(x)
                && self.module.property_decls.contains_key(k.as_str())
            {
                return Some(k);
            }
            let ExprKind::Ident(h) = &x.kind else {
                return None;
            };
            if h.root.is_some() || h.path.iter().any(|s| !s.selects.is_empty()) {
                return None;
            }
            let joined = h
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect::<Vec<_>>()
                .join(".");
            self.module
                .property_decls
                .contains_key(joined.as_str())
                .then_some(joined)
        };
        let mut flow: Vec<(String, (u32, bool))> = Vec::new();
        let mut named_key: Option<String> = None;
        let body = match &e.kind {
            // `s.triggered`: a named sequence read without arguments takes
            // every default actual argument (§16.8).
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                let key = decl_key(e)?;
                let params: &[String] = self
                    .module
                    .property_params
                    .get(key.as_str())
                    .map_or(&[], |v| v.as_ref());
                if !params.is_empty() {
                    // Every formal needs a default, or the instance is
                    // not legal and there is nothing to track.
                    let defaults = self.module.property_param_defaults.get(key.as_str())?;
                    if params
                        .iter()
                        .zip(defaults.iter())
                        .any(|(_, d)| d.is_none())
                    {
                        return None;
                    }
                }
                named_key = Some(key.clone());
                self.sva_body_with_defaults(&key)?
            }
            // `s(actuals).triggered` (§16.9.11): the declaration body with
            // the actuals substituted, as a plain instance expands.
            ExprKind::Call(bx_call) => {
                let (func, args) = (&bx_call.func, &bx_call.args);
                let key = decl_key(func)?;
                let decl = self.module.property_decls.get(key.as_str())?.clone();
                let map = self.sva_bind_actuals(&key, args);
                // §16.10: a local variable passed as an entire actual
                // argument flows out of the application when the formal
                // it binds is assigned in the sequence and the
                // application is a maximal boolean expression (the
                // caller decides maximality; the values are recorded
                // either way). A module variable passed the same way
                // receives the value when the reading thread passes.
                let assigned = Self::seq_assigned_formals(&self.module, &key, 0, &mut Vec::new());
                let formals: &[String] = self
                    .module
                    .property_params
                    .get(key.as_str())
                    .map_or(&[], |v| v.as_ref());
                for formal in formals.iter().filter(|f| assigned.contains(*f)) {
                    let Some(actual) = map.get(formal) else {
                        continue;
                    };
                    let mut a = actual;
                    while let ExprKind::Paren(inner) = &a.kind {
                        a = inner;
                    }
                    let ExprKind::Ident(h) = &a.kind else {
                        continue;
                    };
                    if h.root.is_some()
                        || h.path.len() != 1
                        || !h.path[0].selects.is_empty()
                    {
                        continue;
                    }
                    let name = h.path[0].name.name.clone();
                    if flow.iter().any(|(n, _)| *n == name) {
                        continue;
                    }
                    let ty = flow_types
                        .get(name.as_str())
                        .copied()
                        .unwrap_or((64, false));
                    flow.push((name, ty));
                }
                super::elaborate::rewrite_expr(
                    &decl,
                    "",
                    &map,
                    &std::collections::HashSet::new(),
                    &HashMap::default(),
                )
            }
            // A formal argument of type sequence, or an untyped formal,
            // after substitution: the actual sequence expression itself
            // (§16.9.11). A plain boolean actual arrives as an identifier
            // and is not told apart from a variable here.
            ExprKind::SvaClocked(_)
            | ExprKind::Binary { .. }
            | ExprKind::Unary { .. }
            | ExprKind::SystemCall(_) => e.clone(),
            _ => return None,
        };
        // The ending clock: the sequence's own when it has one, else the
        // clock of the context where the method appears (§16.13.6: the
        // sequence shall either be clocked or infer the clock from the
        // context; `$inferred_clock` binds to that same clock).
        let own_clock = match &body.kind {
            ExprKind::SvaClocked(bx_sva_clocked) => Some((
                bx_sva_clocked.events.clone(),
                (*bx_sva_clocked.body).clone(),
            )),
            _ => None,
        };
        let (events, body) = match own_clock {
            Some((mut events, inner)) => {
                if events.iter().any(Self::sva_is_inferred_clock) {
                    let inferred = context.and_then(|c| c.first());
                    self.sva_resolve_inferred_events(&mut events, inferred, body.span);
                    if events.iter().any(Self::sva_is_inferred_clock) {
                        return None;
                    }
                }
                (events, inner)
            }
            None => (context?.to_vec(), body),
        };
        if events.is_empty() {
            return None;
        }
        // A clocked named sequence read without arguments keeps its
        // declaration key, so the standalone-sequence monitor
        // (`register_sequence_monitors`) and the end-point site are one.
        let scope = self.active_instance_scope();
        // An instance with actuals that an event control declared
        // (`declare_sequence_events`) is keyed by that declaration, so
        // its monitor and this end-point site are one evaluation.
        let declared_instance = if flow.is_empty() {
            self.seq_ref(head)
                .map(|seq| seq.key)
                .filter(|k| self.module.property_decls.contains_key(k.as_str()))
        } else {
            None
        };
        let key = match declared_instance.or(named_key) {
            Some(k)
                if flow.is_empty()
                    && matches!(
                        self.module.property_decls.get(k.as_str()).map(|b| &b.kind),
                        Some(ExprKind::SvaClocked(_))
                    ) =>
            {
                k
            }
            _ => {
                let mut ev_key = String::new();
                for ev in &events {
                    ev_key.push_str(&Self::sva_event_key(ev));
                    ev_key.push(';');
                }
                format!(
                    "{scope}|{ev_key}|{}",
                    Self::seq_endpoint_body_key(&body)
                )
            }
        };
        Some(SeqEndpointSpec {
            key,
            events,
            body,
            flow,
            scope,
        })
    }

    /// A span-free structural key for an instance body, so two readings
    /// of the same instance share one end-point site and two instances
    /// with different actuals do not.
    fn seq_endpoint_body_key(body: &Expression) -> String {
        let dbg = format!("{body:?}");
        let mut out = String::with_capacity(dbg.len());
        let mut rest = dbg.as_str();
        // Drop `start: N` / `end: N` span fields; literal values stay.
        loop {
            let cut = ["start: ", "end: "]
                .iter()
                .filter_map(|pat| rest.find(pat).map(|i| (i, pat.len())))
                .min_by_key(|(i, _)| *i);
            let Some((i, len)) = cut else {
                out.push_str(rest);
                break;
            };
            out.push_str(&rest[..i]);
            let after = &rest[i + len..];
            let digits = after
                .char_indices()
                .find(|(_, c)| !c.is_ascii_digit())
                .map_or(after.len(), |(j, _)| j);
            rest = &after[digits..];
        }
        out
    }

    /// §16.10: the formal arguments of the named sequence `key` that a
    /// match assigns: a match-item lvalue or increment (§16.10), an
    /// actual argument of a nested instance whose formal is assigned,
    /// or an actual of a nested `triggered` / `matched` application.
    fn seq_assigned_formals(
        module: &ElaboratedModule,
        key: &str,
        depth: u32,
        seen: &mut Vec<String>,
    ) -> HashSet<String> {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        let mut out: HashSet<String> = HashSet::default();
        if depth > 8 || seen.iter().any(|k| k == key) {
            return out;
        }
        let Some(decl) = module.property_decls.get(key) else {
            return out;
        };
        let formals: &[String] = module
            .property_params
            .get(key)
            .map_or(&[], |v| v.as_ref());
        if formals.is_empty() {
            return out;
        }
        let is_formal = |e: &Expression| -> Option<String> {
            let mut e = e;
            while let ExprKind::Paren(inner) = &e.kind {
                e = inner;
            }
            let ExprKind::Ident(h) = &e.kind else {
                return None;
            };
            if h.path.len() != 1 || !h.path[0].selects.is_empty() {
                return None;
            }
            let n = &h.path[0].name.name;
            formals.contains(n).then(|| n.clone())
        };
        seen.push(key.to_string());
        Self::walk_operands(decl, &mut |x| match &x.kind {
            // `(seq, lv = e, lv++)`: the match items after the sequence.
            ExprKind::SystemCall(bx_system_call)
                if bx_system_call.name == "$sva_match" =>
            {
                for item in bx_system_call.args.iter().skip(1) {
                    match &item.kind {
                        ExprKind::AssignExpr { lvalue, .. }
                        | ExprKind::Binary {
                            op: BinaryOp::Assign,
                            left: lvalue,
                            ..
                        } => {
                            if let Some(f) = is_formal(lvalue) {
                                out.insert(f);
                            }
                        }
                        ExprKind::Unary { op, operand }
                            if matches!(
                                op,
                                UnaryOp::PostIncr
                                    | UnaryOp::PreIncr
                                    | UnaryOp::PostDecr
                                    | UnaryOp::PreDecr
                            ) =>
                        {
                            if let Some(f) = is_formal(operand) {
                                out.insert(f);
                            }
                        }
                        _ => {}
                    }
                }
            }
            // `inner(lv)` / `inner(lv).triggered`: `lv` is assigned when
            // the formal it binds in `inner` is.
            ExprKind::Call(bx_call) => {
                let (func, args) = (&bx_call.func, &bx_call.args);
                let Some(inner_key) = Self::sva_named_key_in(module, func)
                    .filter(|k| module.property_decls.contains_key(k.as_str()))
                else {
                    return;
                };
                let inner_assigned =
                    Self::seq_assigned_formals(module, &inner_key, depth + 1, seen);
                if inner_assigned.is_empty() {
                    return;
                }
                let map = Self::sva_raw_actuals(module, &inner_key, args);
                for formal in &inner_assigned {
                    if let Some(actual) = map.get(formal)
                        && let Some(f) = is_formal(actual)
                    {
                        out.insert(f);
                    }
                }
            }
            _ => {}
        });
        seen.pop();
        out
    }

    /// §16.13.6: the hidden site that tracks the end points of one
    /// sequence instance, registered on first use. It runs every attempt
    /// of the instance like `cover sequence` (§16.14.3) and reports
    /// nothing: no tally, action block, assertion control (§20.12) or
    /// VPI callback, and no `default disable iff` (§16.15).
    pub(super) fn ensure_seq_endpoint_spec(
        &mut self,
        spec: SeqEndpointSpec,
    ) -> Option<usize> {
        if let Some(i) = self
            .sva_sites
            .iter()
            .position(|s| s.seq_endpoint.as_ref().is_some_and(|ep| ep.key == spec.key))
        {
            return Some(i);
        }
        // A sequence reading its own methods, directly or through another
        // one, registers once (§16.13.6: no circular dependencies).
        if SEQ_ENDPOINTS_REGISTERING.with(|r| r.borrow().iter().any(|k| *k == spec.key)) {
            return None;
        }
        let stmt = crate::ast::stmt::AssertionStatement {
            kind: crate::ast::stmt::AssertionKind::Cover,
            expr: spec.body.clone(),
            action: None,
            else_action: None,
            is_property: true,
            is_sequence: true,
            deferred: None,
            label: None,
            procedural: false,
            inferred_clock: None,
            span: spec.body.span,
        };
        // A sequence lives in a module or interface, never in a class: as
        // at a tick, register it without the reading process's class
        // context. A named sequence's body resolves in the scope that
        // declares it (its key's instance path); an instance with
        // actuals, or a substituted formal, in the reader's scope, where
        // the actuals were written.
        let decl_scope = if spec.key.contains('|') {
            spec.scope.clone()
        } else {
            spec.key.rsplit_once('.').map_or("", |(p, _)| p).to_string()
        };
        let saved_this = std::mem::take(&mut self.this_stack);
        let saved_cls = std::mem::take(&mut self.class_context_stack);
        let saved_scope = std::mem::replace(&mut self.current_scope, decl_scope.clone());
        let saved_block = std::mem::replace(&mut self.m_block_scope, decl_scope.clone());
        let saved_m = std::mem::take(&mut self.m_scope_stack);
        let saved_act = self.activation_scope.replace(Some(decl_scope));
        SEQ_ENDPOINTS_REGISTERING.with(|r| r.borrow_mut().push(spec.key.clone()));
        self.register_sva_site(&stmt, spec.events, spec.body, None, &spec.flow);
        SEQ_ENDPOINTS_REGISTERING.with(|r| r.borrow_mut().pop());
        *self.activation_scope.borrow_mut() = saved_act;
        self.m_scope_stack = saved_m;
        self.m_block_scope = saved_block;
        self.current_scope = saved_scope;
        self.this_stack = saved_this;
        self.class_context_stack = saved_cls;
        let i = self.sva_sites.len() - 1;
        let site = &mut self.sva_sites[i];
        // No assertion statement deduplicates onto it, no VPI assertion
        // handle binds to it and no assertion control selects it.
        site.span_key = usize::MAX;
        site.kind = 3;
        site.ctl.ident.atype = 0;
        site.ctl.ident.dtype = 0;
        site.disable = None;
        site.explicit_disable = true;
        site.quiet_disable = false;
        site.guard_memo = None;
        site.seq_endpoint = Some(Box::new(SeqEndpoint {
            key: spec.key,
            last_end: None,
            ends: Vec::new(),
            consumed: Vec::new(),
        }));
        Some(i)
    }

    /// §16.9.11 / §16.13.5: replace every `head.triggered` /
    /// `head.matched` in an assertion body with a marker naming the
    /// hidden end-point site that tracks the instance, registering that
    /// site first so it ticks before the reader at a shared clock tick.
    /// The marker's remaining arguments are the actuals the match values
    /// flow out into (§16.10), still spelled as names for the reader's
    /// local-variable binding to slot. `context` is the clock flow
    /// reaches this point on.
    pub(super) fn sva_transform_seq_methods(
        &mut self,
        e: &mut Expression,
        context: &[EventExpr],
        seq_reads: &mut Vec<usize>,
        flow_types: &HashMap<String, (u32, bool)>,
    ) {
        // `s.triggered` / `s(actuals).matched`, with or without `()`.
        let method_of = |x: &Expression| -> Option<(Expression, bool)> {
            let mut x = x;
            if let ExprKind::Call(bx_call) = &x.kind
                && bx_call.args.is_empty()
            {
                x = &bx_call.func;
            }
            match &x.kind {
                ExprKind::MemberAccess(bx_member_access)
                    if matches!(
                        bx_member_access.member.name.as_str(),
                        "triggered" | "matched"
                    ) =>
                {
                    Some((
                        (*bx_member_access.expr).clone(),
                        bx_member_access.member.name == "matched",
                    ))
                }
                ExprKind::Ident(h)
                    if h.path.len() >= 2
                        && h.path.last().is_some_and(|s| {
                            s.selects.is_empty()
                                && matches!(s.name.name.as_str(), "triggered" | "matched")
                        }) =>
                {
                    let matched = h.path.last().unwrap().name.name == "matched";
                    let head = Expression::new(
                        ExprKind::Ident(Box::new(hier_prefix(h))),
                        x.span,
                    );
                    Some((head, matched))
                }
                _ => None,
            }
        };
        if let Some((head, matched)) = method_of(e)
            && let Some(spec) = self.seq_endpoint_spec(&head, Some(context), flow_types)
        {
            let flow_names: Vec<String> =
                spec.flow.iter().map(|(n, _)| n.clone()).collect();
            if let Some(site) = self.ensure_seq_endpoint_spec(spec) {
                if !seq_reads.contains(&site) {
                    seq_reads.push(site);
                }
                let span = e.span;
                let num = |v: usize| {
                    Expression::new(
                        ExprKind::Number(Box::new(NumberLiteral::Integer {
                            size: None,
                            signed: false,
                            base: NumberBase::Decimal,
                            value: v.to_string(),
                            cached_val: crate::ast::cache::LiteralCache::new(None),
                        })),
                        span,
                    )
                };
                let mut args = vec![num(site), num(usize::from(matched))];
                for name in flow_names {
                    args.push(Self::hier_ident_expr(
                        vec![HierPathSegment {
                            name: crate::ast::Identifier { name, span },
                            selects: Vec::new(),
                            scoped: false,
                        }],
                        span,
                    ));
                }
                *e = Expression::new(
                    ExprKind::SystemCall(Box::new(SystemCallData {
                        name: SEQ_ENDPOINT_MARKER.to_string(),
                        args,
                    })),
                    span,
                );
                return;
            }
        }
        match &mut e.kind {
            ExprKind::SvaClocked(bx_sva_clocked) => {
                let (events, body) = (&bx_sva_clocked.events, &mut bx_sva_clocked.body);
                let inner_context;
                let context = if events.iter().any(Self::sva_is_inferred_clock) {
                    context
                } else {
                    inner_context = events.clone();
                    &inner_context
                };
                self.sva_transform_seq_methods(body, context, seq_reads, flow_types);
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.sva_transform_seq_methods(x, context, seq_reads, flow_types)
            }
            ExprKind::Binary { left, right, .. }
            | ExprKind::AssignExpr {
                lvalue: left,
                rvalue: right,
            }
            | ExprKind::Range(left, right) => {
                self.sva_transform_seq_methods(left, context, seq_reads, flow_types);
                self.sva_transform_seq_methods(right, context, seq_reads, flow_types);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_transform_seq_methods(condition, context, seq_reads, flow_types);
                self.sva_transform_seq_methods(then_expr, context, seq_reads, flow_types);
                self.sva_transform_seq_methods(else_expr, context, seq_reads, flow_types);
            }
            ExprKind::Call(bx_call) => {
                for a in &mut bx_call.args {
                    self.sva_transform_seq_methods(a, context, seq_reads, flow_types);
                }
            }
            ExprKind::SystemCall(bx_system_call) => {
                for a in &mut bx_system_call.args {
                    self.sva_transform_seq_methods(a, context, seq_reads, flow_types);
                }
            }
            ExprKind::MemberAccess(bx_member_access) => {
                self.sva_transform_seq_methods(
                    &mut bx_member_access.expr,
                    context,
                    seq_reads,
                    flow_types,
                );
            }
            ExprKind::Concatenation(args) => {
                for a in args {
                    self.sva_transform_seq_methods(a, context, seq_reads, flow_types);
                }
            }
            ExprKind::Index { expr, index } => {
                self.sva_transform_seq_methods(expr, context, seq_reads, flow_types);
                self.sva_transform_seq_methods(index, context, seq_reads, flow_types);
            }
            ExprKind::RangeSelect(bx_range_select) => {
                self.sva_transform_seq_methods(
                    &mut bx_range_select.expr,
                    context,
                    seq_reads,
                    flow_types,
                );
            }
            ExprKind::Inside(bx_inside) => {
                self.sva_transform_seq_methods(
                    &mut bx_inside.expr,
                    context,
                    seq_reads,
                    flow_types,
                );
                for r in &mut bx_inside.ranges {
                    self.sva_transform_seq_methods(r, context, seq_reads, flow_types);
                }
            }
            _ => {}
        }
    }

    /// The declared types of the local variables an assertion body
    /// declares (§16.10), by name: the width a value flowing out of a
    /// `triggered` / `matched` application is assigned with.
    pub(super) fn sva_local_decl_types(
        &self,
        e: &Expression,
        out: &mut HashMap<String, (u32, bool)>,
    ) {
        Self::walk_operands(e, &mut |x| {
            let ExprKind::SystemCall(bx_system_call) = &x.kind else {
                return;
            };
            if bx_system_call.name != "$sva_locals" {
                return;
            }
            for decl in &bx_system_call.args {
                let ExprKind::SystemCall(bx_decl) = &decl.kind else {
                    continue;
                };
                let d = &bx_decl.args;
                let (Some(ExprKind::TypeLiteral(dt)), Some(ExprKind::Ident(h))) =
                    (d.first().map(|x| &x.kind), d.get(1).map(|x| &x.kind))
                else {
                    continue;
                };
                let Some(seg) = h.path.last() else {
                    continue;
                };
                let w = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1);
                out.entry(seg.name.name.clone())
                    .or_insert((w, self.type_is_signed_concrete(dt)));
            }
        });
    }

    /// §16.13.6: the match valuations a `triggered` / `matched` read of
    /// end-point site `site` reports now: for `triggered`, the matches
    /// that ended in this time step; for `matched` read by a sequence or
    /// property, the matches stored for the reader's current tick
    /// (§16.13.5). Empty when the method is false.
    pub(super) fn seq_endpoint_envs(&self, site: usize, matched: bool) -> Vec<SvaEnv> {
        let Some(ep) = self
            .sva_sites
            .get(site)
            .and_then(|s| s.seq_endpoint.as_deref())
        else {
            return Vec::new();
        };
        let now = self.time;
        let reader = self
            .active_sva_site
            .filter(|&r| matched && r != site);
        match reader {
            None => ep
                .ends
                .iter()
                .filter(|(t, _)| *t == now)
                .flat_map(|(_, envs)| envs.iter().cloned())
                .collect(),
            Some(r) => {
                let Some(&(_, watermark, tick, last)) =
                    ep.consumed.iter().find(|c| c.0 == r)
                else {
                    return Vec::new();
                };
                if tick != now {
                    return Vec::new();
                }
                ep.ends
                    .iter()
                    .filter(|(t, _)| {
                        watermark.is_none_or(|w| *t > w)
                            && last.is_some_and(|l| *t <= l)
                    })
                    .flat_map(|(_, envs)| envs.iter().cloned())
                    .collect()
            }
        }
    }

    /// §16.13.6: the boolean value of a `triggered` / `matched` marker
    /// (`SEQ_ENDPOINT_MARKER`) in a boolean context, where no local
    /// values flow out (the application is not a maximal boolean
    /// expression, §16.10).
    pub(super) fn seq_endpoint_marker_value(&self, args: &[Expression]) -> Value {
        let num = |a: Option<&Expression>| -> usize {
            match a.map(|x| &x.kind) {
                Some(ExprKind::Number(bx_number))
                    if matches!(&**bx_number, NumberLiteral::Integer { .. }) =>
                {
                    let NumberLiteral::Integer { value, .. } = &**bx_number else {
                        unreachable!()
                    };
                    value.parse().unwrap_or(usize::MAX)
                }
                _ => usize::MAX,
            }
        };
        let site = num(args.first());
        let matched = num(args.get(1)) != 0;
        if self.seq_endpoint_envs(site, matched).is_empty() {
            Value::zero(1)
        } else {
            Value::ones(1)
        }
    }

    /// §16.13.6: `head.triggered` / `head.matched` read outside an
    /// assertion body (a procedure, a wait statement): the instance is
    /// tracked on its own clock, or on the default clocking where the
    /// context infers one. `None` for anything that names no sequence.
    pub(super) fn seq_method_value(&mut self, head: &Expression, method: &str) -> Option<Value> {
        // A name bound in a class method (a property of `this`) or in a
        // procedural frame (a local struct or handle) hides the sequence.
        // Concurrent assertions run without either (`tick_sva_sites`).
        if self.active_sva_site.is_none()
            && let ExprKind::Ident(h) = &head.kind
        {
            if self
                .this_stack
                .last()
                .copied()
                .flatten()
                .is_some_and(|h| h != 0)
                || self.class_context_stack.last().is_some_and(Option::is_some)
            {
                return None;
            }
            let n = h.path.first()?.name.name.as_str();
            if !self.local_stack.is_empty() {
                // A local struct may live as its members (`s.matched`).
                let mut member = h
                    .path
                    .iter()
                    .map(|p| p.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                member.push('.');
                member.push_str(method);
                if self
                    .local_stack
                    .iter()
                    .any(|f| f.contains_key(n) || f.contains_key(member.as_str()))
                {
                    return None;
                }
            }
        }
        let context = self
            .sva_assertion_clock(None, head.span, self.running_instance_scope())
            .map(|ev| vec![ev]);
        let spec = self.seq_endpoint_spec(
            head,
            context.as_deref(),
            &HashMap::default(),
        )?;
        let site = self.ensure_seq_endpoint_spec(spec)?;
        let hit = !self.seq_endpoint_envs(site, method == "matched").is_empty();
        Some(if hit { Value::ones(1) } else { Value::zero(1) })
    }

    /// §16.13.6: `seq_method_value` for a member access `head.<method>`,
    /// turning away a head that names no sequence before any work: the
    /// last name of a named instance must be a declared sequence's.
    pub(super) fn seq_method_read(&mut self, head: &Expression, method: &str) -> Option<Value> {
        if self.seq_endpoint_leaves.is_empty() {
            return None;
        }
        let mut e = head;
        while let ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let leaf = match &e.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            ExprKind::Call(bx_call) => match &bx_call.func.kind {
                ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
                ExprKind::MemberAccess(bx_member_access) => {
                    Some(bx_member_access.member.name.as_str())
                }
                _ => None,
            },
            ExprKind::MemberAccess(bx_member_access) => {
                Some(bx_member_access.member.name.as_str())
            }
            _ => None,
        };
        if !leaf.is_some_and(|n| self.seq_endpoint_leaf_listed(n)) {
            return None;
        }
        self.seq_method_value(e, method)
    }

    /// Whether the name before `.triggered` / `.matched` ends in a
    /// declared sequence's name. A reference inside an inlined instance
    /// names the sequence by its instance-prefixed key (`dut.qa2b`) in
    /// one segment, so compare its last dotted part.
    pub(super) fn seq_endpoint_leaf_listed(&self, name: &str) -> bool {
        let leaf = name.rsplit('.').next().unwrap_or(name);
        self.seq_endpoint_leaves.contains(leaf)
    }

    /// §16.13.5: record a tick of site `r` on each end-point site whose
    /// `matched` it reads: the matches stored since the reader's last
    /// tick are the ones true at this tick, whether or not the body
    /// reads the method there (a short-circuited operand, an attempt
    /// that ended).
    pub(super) fn seq_note_reader_tick(&mut self, r: usize) {
        let now = self.time;
        let reads = std::mem::take(&mut self.sva_sites[r].seq_reads);
        for &e in &reads {
            let Some(ep) = self
                .sva_sites
                .get_mut(e)
                .and_then(|s| s.seq_endpoint.as_deref_mut())
            else {
                continue;
            };
            let last = ep.last_end;
            match ep.consumed.iter_mut().find(|c| c.0 == r) {
                Some(c) => {
                    let watermark = c.3;
                    *c = (r, watermark, now, last);
                }
                None => ep.consumed.push((r, None, now, last)),
            }
        }
        self.sva_sites[r].seq_reads = reads;
    }

    /// §16.13.6: record the matches that ended at end-point site `i`
    /// in this time step, with their local valuations (§16.10).
    pub(super) fn seq_endpoint_record(&mut self, i: usize, envs: Vec<SvaEnv>) {
        let now = self.time;
        let Some(ep) = self.sva_sites[i].seq_endpoint.as_deref_mut() else {
            return;
        };
        ep.last_end = Some(now);
        match ep.ends.iter_mut().find(|(t, _)| *t == now) {
            Some((_, have)) => {
                for env in envs {
                    if !have.contains(&env) {
                        have.push(env);
                    }
                }
            }
            None => ep.ends.push((now, envs)),
        }
        // A reader ticking slower than the source clock still sees the
        // matches stored since its last tick (§16.13.5); keep a bounded
        // window of recent ends.
        if ep.ends.len() > 64 {
            let drop = ep.ends.len() - 64;
            ep.ends.drain(..drop);
        }
    }

    /// §16.13.6: the heads of the `triggered` / `matched` applications
    /// `e` reads, clocked sub-bodies included.
    pub(super) fn seq_method_refs(&self, e: &Expression, out: &mut Vec<Expression>) {
        Self::walk_operands(e, &mut |x| match &x.kind {
            ExprKind::Ident(h)
                if h.path.len() >= 2
                    && h.path.last().is_some_and(|s| {
                        s.selects.is_empty()
                            && matches!(s.name.name.as_str(), "triggered" | "matched")
                    }) =>
            {
                out.push(Expression::new(
                    ExprKind::Ident(Box::new(hier_prefix(h))),
                    x.span,
                ));
            }
            ExprKind::MemberAccess(bx_member_access)
                if matches!(
                    bx_member_access.member.name.as_str(),
                    "triggered" | "matched"
                ) =>
            {
                out.push((*bx_member_access.expr).clone());
            }
            ExprKind::SvaClocked(bx_sva_clocked) => {
                self.seq_method_refs(&bx_sva_clocked.body, out)
            }
            ExprKind::NamedArg(bx_named_arg) if bx_named_arg.expr.is_some() => {
                let Some(a) = bx_named_arg.expr.as_ref() else {
                    unreachable!()
                };
                self.seq_method_refs(a, out)
            }
            _ => {}
        });
    }

    /// §16.13.6: at setup, register an end-point site for each sequence
    /// instance whose `triggered` or `matched` an initial or always
    /// procedure reads, so it runs from the first clock tick: registered
    /// at the first read, a sequence read late (`#7 wait (s.triggered)`)
    /// lost the attempts that started before. A read elsewhere (a
    /// subroutine) registers at its first evaluation.
    pub(super) fn register_seq_endpoints(&mut self) {
        let mut leaves: HashSet<String> = HashSet::default();
        for key in self.module.property_decls.keys() {
            let leaf = key.rsplit(['.', ':']).next().unwrap_or(key.as_str());
            leaves.insert(leaf.to_string());
        }
        self.seq_endpoint_leaves = leaves;
        if self.seq_endpoint_leaves.is_empty() {
            return;
        }
        let mut refs = Vec::new();
        let mut add = |st: &Statement, scope: &str| {
            let mut heads = Vec::new();
            self.seq_method_refs_stmt(st, &mut heads);
            refs.extend(heads.into_iter().map(|head| {
                let clock = self.sva_assertion_clock(None, Span::dummy(), scope);
                (head, clock.map(|ev| vec![ev]))
            }));
        };
        for ib in &self.module.initial_blocks {
            add(&ib.stmt, &ib.scope);
        }
        for p in &self.module.pending_initial {
            add(&p.source, &format!("{}{}", p.ctx.prefix, p.gen_scope));
        }
        for ab in &self.module.always_blocks {
            add(&ab.stmt, &ab.scope);
        }
        for b in self.edge_blocks.iter() {
            add(&b.stmt, &b.scope);
        }
        for (st, scope, _) in &self.proc_sampled_blocks {
            add(st, scope);
        }
        for (head, context) in refs {
            if let Some(spec) = self.seq_endpoint_spec(
                &head,
                context.as_deref(),
                &HashMap::default(),
            ) {
                self.ensure_seq_endpoint_spec(spec);
            }
        }
    }

    /// `seq_method_refs` over the expressions of a procedural statement.
    pub(super) fn seq_method_refs_stmt(&self, st: &Statement, out: &mut Vec<Expression>) {
        use crate::ast::stmt::StatementKind as SK;
        match &st.kind {
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                for s in stmts {
                    self.seq_method_refs_stmt(s, out);
                }
            }
            SK::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.seq_method_refs(condition, out);
                self.seq_method_refs_stmt(then_stmt, out);
                if let Some(e) = else_stmt {
                    self.seq_method_refs_stmt(e, out);
                }
            }
            SK::Case { expr, items, .. } => {
                self.seq_method_refs(expr, out);
                for it in items {
                    self.seq_method_refs_stmt(&it.stmt, out);
                }
            }
            SK::For {
                condition, body, ..
            } => {
                if let Some(c) = condition {
                    self.seq_method_refs(c, out);
                }
                self.seq_method_refs_stmt(body, out);
            }
            SK::While { condition, body } | SK::DoWhile { body, condition } => {
                self.seq_method_refs(condition, out);
                self.seq_method_refs_stmt(body, out);
            }
            SK::Repeat { count, body } => {
                self.seq_method_refs(count, out);
                self.seq_method_refs_stmt(body, out);
            }
            SK::Foreach { body, .. } | SK::Forever { body } => self.seq_method_refs_stmt(body, out),
            SK::TimingControl { stmt, .. } => self.seq_method_refs_stmt(stmt, out),
            SK::Wait { condition, stmt } => {
                self.seq_method_refs(condition, out);
                self.seq_method_refs_stmt(stmt, out);
            }
            SK::BlockingAssign { rvalue, .. } => self.seq_method_refs(rvalue, out),
            SK::NonblockingAssign { rvalue, .. } => self.seq_method_refs(rvalue, out),
            SK::Expr(e) => self.seq_method_refs(e, out),
            SK::Return(Some(e)) => self.seq_method_refs(e, out),
            _ => {}
        }
    }

    /// §16.8, §16.12: the actual argument of each formal of the named
    /// sequence or property `key` in an instance with the arguments `args`:
    /// bound by position or by name (`.x(a)`), and the declaration's default
    /// actual argument for a formal the instance leaves out. A default may
    /// name an earlier formal, which takes that formal's actual.
    pub(super) fn sva_bind_actuals(
        &self,
        key: &str,
        args: &[Expression],
    ) -> HashMap<String, Expression> {
        Self::sva_bind_actuals_in(&self.module, key, args)
    }

    fn sva_raw_actuals(
        module: &ElaboratedModule,
        key: &str,
        args: &[Expression],
    ) -> HashMap<String, Expression> {
        let formals: &[String] = module
            .property_params
            .get(key)
            .map_or(&[], |v| v.as_ref());
        let mut map: HashMap<String, Expression> = HashMap::default();
        for (i, a) in args.iter().enumerate() {
            match &a.kind {
                ExprKind::NamedArg(bx_named_arg2) => {let (name, expr) = (&bx_named_arg2.name, &bx_named_arg2.expr);
                    if let Some(e) = expr
                        && !matches!(e.kind, ExprKind::Empty)
                    {
                        map.insert(name.name.clone(), (**e).clone());
                    }
                }
                ExprKind::Empty => {}
                _ => {
                    if let Some(f) = formals.get(i) {
                        map.insert(f.clone(), a.clone());
                    }
                }
            }
        }
        if let Some(defaults) = module.property_param_defaults.get(key) {
            for (f, d) in formals.iter().zip(defaults) {
                if let Some(d) = d
                    && !map.contains_key(f)
                {
                    let d = super::elaborate::rewrite_expr(
                        d,
                        "",
                        &map,
                        &std::collections::HashSet::new(),
                        &HashMap::default(),
                    );
                    map.insert(f.clone(), d);
                }
            }
        }
        map
    }

    pub(super) fn sva_bind_actuals_in(
        module: &ElaboratedModule,
        key: &str,
        args: &[Expression],
    ) -> HashMap<String, Expression> {
        let formals: &[String] = module
            .property_params
            .get(key)
            .map_or(&[], |v| v.as_ref());
        let mut map = Self::sva_raw_actuals(module, key, args);
        // §16.8.1: bind each typed input after resolving named and default
        // actuals. A signal used as an input needs the same conversion
        // as a literal. Keep only assigned formals intact for writeback.
        if let Some(types) = module.property_param_types.get(key) {
            let assigned = Self::seq_assigned_formals(module, key, 0, &mut Vec::new());
            for (formal, ty) in formals.iter().zip(types) {
                let (Some(ty), Some(actual)) = (ty, map.get_mut(formal)) else { continue };
                if assigned.contains(formal) {
                    continue;
                }
                let span = actual.span;
                let target = Expression::new(ExprKind::TypeLiteral(Box::new(ty.clone())), span);
                *actual = Expression::new(ExprKind::SystemCall(Box::new(
                    crate::ast::expr::SystemCallData {
                        name: "$__xz_type_cast".into(),
                        args: vec![target, actual.clone()],
                    },
                )), span);
            }
        }
        map
    }

    /// §16.8: the body of the named sequence or property `key` for an
    /// instance written without an argument list: each formal with a default
    /// actual argument replaced by it.
    pub(super) fn sva_body_with_defaults(&self, key: &str) -> Option<Expression> {
        let body = self.module.property_decls.get(key)?;
        if !self.module.property_param_defaults.contains_key(key) {
            return Some(body.as_ref().clone());
        }
        let map = self.sva_bind_actuals(key, &[]);
        Some(super::elaborate::rewrite_expr(
            body,
            "",
            &map,
            &std::collections::HashSet::new(),
            &HashMap::default(),
        ))
    }

    pub(super) fn sva_expand_named(&self, e: &Expression, depth: u32) -> Expression {
        if depth > 16 {
            return e.clone();
        }
        match &e.kind {
            ExprKind::Ident(_) | ExprKind::MemberAccess(_)
                if let Some(key) = self.sva_named_key(e) =>
            {
                let name = key.as_str();
                if self.module.has_named_sva(name)
                    && self
                        .module
                        .property_params
                        .get(name)
                        .map_or(true, |p| p.is_empty())
                {
                    if let Some(body) = self.module.property_decls.get(name) {
                        let inner = Self::sva_unclocked(body);
                        return self.sva_expand_named(&inner, depth + 1);
                    }
                }
                // §16.8: an instance without an argument list takes every
                // default actual argument.
                if self.module.has_named_sva(name)
                    && self.module.property_param_defaults.contains_key(name)
                    && let Some(body) = self.sva_body_with_defaults(name)
                {
                    let inner = Self::sva_unclocked(&body);
                    return self.sva_expand_named(&inner, depth + 1);
                }
                e.clone()
            }
            // `s(x, y)`: a named sequence / property with formals — the
            // body with the actuals substituted.
            ExprKind::Call(bx_call2) => {let (func, args) = (&bx_call2.func, &bx_call2.args);
                let name = self.sva_named_key(func);
                if let Some(name) = name {
                    if let Some(body) = self.module.property_decls.get(&name).cloned() {
                        let map = self.sva_bind_actuals(&name, args);
                        let body = super::elaborate::rewrite_expr(
                            &body,
                            "",
                            &map,
                            &std::collections::HashSet::new(),
                            &HashMap::default(),
                        );
                        let inner = Self::sva_unclocked(&body);
                        return self.sva_expand_named(&inner, depth + 1);
                    }
                }
                Expression::new(
                    ExprKind::Call(Box::new(CallData {
                        func: func.clone(),
                        args: args
                            .iter()
                            .map(|a| self.sva_expand_named(a, depth))
                            .collect(),
                    })),
                    e.span,
                )
            }
            ExprKind::SystemCall(bx_system_call2) => { let (name, args) = (&bx_system_call2.name, &bx_system_call2.args); Expression::new(
                ExprKind::SystemCall(Box::new(SystemCallData {
                    name: name.clone(),
                    args: args
                        .iter()
                        .map(|a| self.sva_expand_named(a, depth))
                        .collect(),
                })),
                e.span,
            ) },
            // §16.13: a named sequence under its own clocking event
            // (`s1 intersect @(posedge c1) s2`) expands under that clock.
            ExprKind::SvaClocked(bx) => Expression::new(
                ExprKind::SvaClocked(Box::new(crate::ast::expr::SvaClockedData {
                    events: bx.events.clone(),
                    body: Box::new(self.sva_expand_named(&bx.body, depth)),
                })),
                e.span,
            ),
            ExprKind::Binary { op, left, right } => Expression::new(
                ExprKind::Binary {
                    op: op.clone(),
                    left: Box::new(self.sva_expand_named(left, depth)),
                    right: Box::new(self.sva_expand_named(right, depth)),
                },
                e.span,
            ),
            ExprKind::Unary { op, operand } => Expression::new(
                ExprKind::Unary {
                    op: op.clone(),
                    operand: Box::new(self.sva_expand_named(operand, depth)),
                },
                e.span,
            ),
            ExprKind::Paren(inner) => Expression::new(
                ExprKind::Paren(Box::new(self.sva_expand_named(inner, depth))),
                e.span,
            ),
            _ => e.clone(),
        }
    }

    /// §16.9.2 delay bounds of a `##` count: `N`, `[m:n]`, `[m:$]`.
    pub(super) fn sva_delay_bounds(&mut self, d: &Expression) -> (u64, u64) {
        match &d.kind {
            ExprKind::Range(lo, hi) => self.sva_bounds_pair(lo, hi),
            ExprKind::Dollar => (0, u64::MAX),
            ExprKind::Paren(inner) => self.sva_delay_bounds(inner),
            _ => {
                let n = self.eval_expr(d).to_u64().unwrap_or(1);
                (n, n)
            }
        }
    }

    pub(super) fn sva_bounds_pair(&mut self, lo: &Expression, hi: &Expression) -> (u64, u64) {
        let l = self.eval_expr(lo).to_u64().unwrap_or(0);
        let h = if matches!(hi.kind, ExprKind::Dollar) {
            u64::MAX
        } else {
            self.eval_expr(hi).to_u64().unwrap_or(l)
        };
        (l, h.max(l))
    }

    pub(super) fn sva_concat(a: SvaSeq, b: SvaSeq) -> SvaSeq {
        let mut items = match a {
            SvaSeq::Concat(v) => v,
            other => vec![other],
        };
        match b {
            SvaSeq::Concat(v) => items.extend(v),
            other => items.push(other),
        }
        SvaSeq::Concat(items)
    }

    /// A sequence expression (§16.9) as an `SvaSeq`: `a ##1 b ##[2:3] c`
    /// (parsed `SeqAnd(SeqAnd(a, ##1 b), ##[2:3] c)`) becomes
    /// `Concat[a, Delay(1,1), b, Delay(2,3), c]`.
    pub(super) fn sva_seq_from_expr(&mut self, e: &Expression) -> SvaSeq {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        match &e.kind {
            ExprKind::Paren(inner) => self.sva_seq_from_expr(inner),
            // §16.13.1: the rest of a multiclocked sequence, on its own clock
            // (`sva_mc_clocks` collects the site's clocks, 0 the leading one).
            ExprKind::SvaClocked(bx_sva_clocked7) if self.sva_mc_clocks.is_some() => {let (events, body) = (&bx_sva_clocked7.events, &bx_sva_clocked7.body);
                // The same clocking event named again is the same clock
                // (§16.13.1: identical clocks do not change the clock), so
                // `s1 intersect @(posedge c1) s2` under `@(posedge c1)`
                // stays on clock 0.
                let key: Vec<String> = events.iter().map(Self::sva_event_key).collect();
                let clocks = self.sva_mc_clocks.as_mut().unwrap();
                let k = match clocks.iter().position(|c| {
                    c.iter().map(Self::sva_event_key).collect::<Vec<_>>() == key
                }) {
                    Some(k) => k,
                    None => {
                        clocks.push(events.clone());
                        clocks.len() - 1
                    }
                };
                let k = u8::try_from(k).unwrap_or(u8::MAX);
                SvaSeq::Clocked(k, Box::new(self.sva_seq_from_expr(body)))
            }
            // Outside a multiclocked site an inner clock is not modelled: its
            // operand runs on the leading clock.
            ExprKind::SvaClocked(bx_sva_clocked8) => { let body = &bx_sva_clocked8.body; self.sva_seq_from_expr(body) },
            ExprKind::Binary { op, left, right } => match op {
                BinaryOp::SeqAnd => {
                    let l = self.sva_seq_from_expr(left);
                    let r = self.sva_seq_from_expr(right);
                    Self::sva_concat(l, r)
                }
                BinaryOp::HashHash => {
                    let (mn, mx) = self.sva_delay_bounds(left);
                    let r = self.sva_seq_from_expr(right);
                    Self::sva_concat(SvaSeq::Delay(mn, mx), r)
                }
                BinaryOp::SeqOr => SvaSeq::Or(
                    Box::new(self.sva_seq_from_expr(left)),
                    Box::new(self.sva_seq_from_expr(right)),
                ),
                BinaryOp::SvaAnd => SvaSeq::And(
                    Box::new(self.sva_seq_from_expr(left)),
                    Box::new(self.sva_seq_from_expr(right)),
                ),
                BinaryOp::Intersect => SvaSeq::Intersect(
                    Box::new(self.sva_seq_from_expr(left)),
                    Box::new(self.sva_seq_from_expr(right)),
                ),
                BinaryOp::Throughout => {
                    SvaSeq::Throughout((**left).clone(), Box::new(self.sva_seq_from_expr(right)))
                }
                BinaryOp::Within => SvaSeq::Within(
                    Box::new(self.sva_seq_from_expr(left)),
                    Box::new(self.sva_seq_from_expr(right)),
                ),
                // §16.12.12. `s_until` (strong) must eventually match; the
                // plain `until` (weak) holds regardless if it never does.
                BinaryOp::Until | BinaryOp::SUntil => SvaSeq::Until(
                    Box::new(self.sva_seq_from_expr(left)),
                    Box::new(self.sva_seq_from_expr(right)),
                ),
                _ => SvaSeq::Bool(e.clone()),
            },
            // A trailing bare `##N`: a delay with nothing to check.
            ExprKind::Unary { op, operand } if matches!(op, UnaryOp::HashHash) => {
                let (mn, mx) = self.sva_delay_bounds(operand);
                Self::sva_concat(
                    SvaSeq::Delay(mn, mx),
                    SvaSeq::Bool(SvaNfaBuilder::true_lit(e.span)),
                )
            }
            ExprKind::SystemCall(bx_system_call3) if bx_system_call3.name.starts_with("$sva_") => {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                let bounds = |this: &mut Self| -> (u64, u64) {
                    match (args.get(1), args.get(2)) {
                        (Some(lo), Some(hi)) => this.sva_bounds_pair(lo, hi),
                        _ => (1, 1),
                    }
                };
                match (name.as_str(), args.first()) {
                    ("$sva_rep_consec", Some(s)) => {
                        let (min, max) = bounds(self);
                        SvaSeq::Rep {
                            seq: Box::new(self.sva_seq_from_expr(s)),
                            min,
                            max,
                        }
                    }
                    ("$sva_rep_goto", Some(s)) => {
                        let (min, max) = bounds(self);
                        SvaSeq::Goto {
                            cond: s.clone(),
                            min,
                            max,
                        }
                    }
                    ("$sva_rep_noncon", Some(s)) => {
                        let (min, max) = bounds(self);
                        SvaSeq::NonCon {
                            cond: s.clone(),
                            min,
                            max,
                        }
                    }
                    ("$sva_first_match", Some(s)) => {
                        SvaSeq::FirstMatch(Box::new(self.sva_seq_from_expr(s)))
                    }
                    ("$sva_strong", Some(s)) | ("$sva_weak", Some(s)) => self.sva_seq_from_expr(s),
                    // §16.10 / §16.11 `(seq, item...)`: the items run when
                    // `seq` matches.
                    ("$sva_match", Some(s)) => {
                        let items = self.sva_match_items(&args[1..]);
                        Self::sva_concat(self.sva_seq_from_expr(s), SvaSeq::Assign(items))
                    }
                    // §16.10: a sequence's local variable initialisers run
                    // when its evaluation starts.
                    ("$sva_locals", Some(_)) => {
                        let (body, inits) = args.split_last().unwrap();
                        let items = self.sva_match_items(inits);
                        Self::sva_concat(SvaSeq::Assign(items), self.sva_seq_from_expr(body))
                    }
                    _ => SvaSeq::Bool(e.clone()),
                }
            }
            // §16.9.11 / §16.13.5: a maximal `triggered` / `matched`
            // application is its own sequence term, so the thread forks
            // over the matches' local valuations (§16.10).
            ExprKind::SystemCall(bx_system_call)
                if bx_system_call.name == SEQ_ENDPOINT_MARKER =>
            {
                let args = &bx_system_call.args;
                let num = |a: Option<&Expression>| -> usize {
                    match a.map(|x| &x.kind) {
                        Some(ExprKind::Number(bx_number))
                            if matches!(&**bx_number, NumberLiteral::Integer { .. }) =>
                        {
                            let NumberLiteral::Integer { value, .. } = &**bx_number
                            else {
                                unreachable!()
                            };
                            value.parse().unwrap_or(usize::MAX)
                        }
                        _ => usize::MAX,
                    }
                };
                let mut flow = Vec::new();
                for (slot, actual) in args.iter().skip(2).enumerate() {
                    let target = if let Some(k) = Self::sva_lv_slot(actual) {
                        Some(SvaEndpointFlow::Local(k))
                    } else if let ExprKind::SystemCall(bx_sig) = &actual.kind
                        && bx_sig.name == SVA_SIG_MARKER
                        && bx_sig.args.len() == 1
                    {
                        Self::sva_signal_marker_id(&bx_sig.args)
                            .map(SvaEndpointFlow::Signal)
                    } else if let ExprKind::Ident(h) = &actual.kind {
                        Some(SvaEndpointFlow::Name(
                            self.resolve_hier_name(h).into_owned(),
                        ))
                    } else {
                        None
                    };
                    if let Some(target) = target {
                        flow.push((slot, target));
                    }
                }
                SvaSeq::Endpoint {
                    site: num(args.first()),
                    matched: num(args.get(1)) != 0,
                    flow,
                }
            }
            _ => SvaSeq::Bool(e.clone()),
        }
    }

    pub(super) fn sva_build_seq(&mut self, e: &Expression) -> SvaNfa {
        let seq = self.sva_seq_from_expr(e);
        SvaNfaBuilder::build(&seq)
    }

    /// Does the expression use a sequence/property operator (so a `not` in
    /// front of it is property negation rather than a boolean `!`)?
    pub(super) fn sva_is_temporal(e: &Expression) -> bool {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        match &e.kind {
            ExprKind::Paren(inner) => Self::sva_is_temporal(inner),
            ExprKind::Binary { op, left, right } => {
                matches!(
                    op,
                    BinaryOp::HashHash
                        | BinaryOp::SeqAnd
                        | BinaryOp::SvaAnd
                        | BinaryOp::SeqOr
                        | BinaryOp::Intersect
                        | BinaryOp::Throughout
                        | BinaryOp::Within
                        | BinaryOp::OrMinusArrow
                        | BinaryOp::OrFatArrow
                        | BinaryOp::Until
                        | BinaryOp::SUntil
                ) || Self::sva_is_temporal(left)
                    || Self::sva_is_temporal(right)
            }
            ExprKind::Unary { op, operand } => {
                matches!(
                    op,
                    UnaryOp::HashHash | UnaryOp::SEventually | UnaryOp::SAlways
                ) || Self::sva_is_temporal(operand)
            }
            ExprKind::SystemCall(bx_system_call4) => { let name = &bx_system_call4.name; name.starts_with("$sva_") },
            _ => false,
        }
    }

    /// The match items of a sequence. A monitor that no event control waits on
    /// runs no subroutine calls (§16.11): the assertion that evaluates the
    /// sequence does.
    fn sva_match_items(&self, items: &[Expression]) -> Vec<SvaMatchItem> {
        let mut items: Vec<_> = items.iter().map(|a| self.sva_match_item(a)).collect();
        if self.sva_calls_off {
            items.retain(|i| i.slot.is_some());
        }
        items
    }

    /// A §16.10 / §16.11 match item: an assignment (`v = e`, `v += e`,
    /// `v++`) to a local variable slot bound by `sva_bind_locals`, or a
    /// subroutine call.
    pub(super) fn sva_match_item(&self, e: &Expression) -> SvaMatchItem {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        let slot_of = |lv: &Expression| -> Option<(usize, u32, bool)> {
            let k = Self::sva_lv_slot(lv)?;
            let (w, signed, _) = self.sva_lv_types.get(k).copied()?;
            Some((k, w, signed))
        };
        let one = |span| SvaNfaBuilder::true_lit(span);
        match &e.kind {
            ExprKind::Paren(inner) => return self.sva_match_item(inner),
            ExprKind::AssignExpr { lvalue, rvalue }
            | ExprKind::Binary {
                op: BinaryOp::Assign,
                left: lvalue,
                right: rvalue,
            } => {
                if let Some(slot) = slot_of(lvalue) {
                    return SvaMatchItem {
                        slot: Some(slot),
                        expr: (**rvalue).clone(),
                    };
                }
            }
            ExprKind::Unary { op, operand }
                if matches!(
                    op,
                    UnaryOp::PostIncr | UnaryOp::PreIncr | UnaryOp::PostDecr | UnaryOp::PreDecr
                ) =>
            {
                if let Some(slot) = slot_of(operand) {
                    let bop = if matches!(op, UnaryOp::PostIncr | UnaryOp::PreIncr) {
                        BinaryOp::Add
                    } else {
                        BinaryOp::Sub
                    };
                    return SvaMatchItem {
                        slot: Some(slot),
                        expr: Expression::new(
                            ExprKind::Binary {
                                op: bop,
                                left: operand.clone(),
                                right: Box::new(one(e.span)),
                            },
                            e.span,
                        ),
                    };
                }
            }
            _ => {}
        }
        SvaMatchItem {
            slot: None,
            expr: e.clone(),
        }
    }

    /// The slot of a local variable read bound by `sva_bind_locals`.
    pub(super) fn sva_lv_slot(e: &Expression) -> Option<usize> {
        match &e.kind {
            ExprKind::Paren(inner) => Self::sva_lv_slot(inner),
            ExprKind::SystemCall(bx_system_call5) if bx_system_call5.name == SVA_SIG_MARKER && bx_system_call5.args.len() == 2 => {let (_name, args) = (&bx_system_call5.name, &bx_system_call5.args);
                match &args[0].kind {
                    ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {  value, ..  } = &**bx_number else { unreachable!() }; value.parse().ok() },
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// §16.10: run `init` (a property's local variable initialisers) when
    /// each evaluation of `node` starts — ahead of its leading sequences.
    /// §16.13.7: with two or more semantic leading clocks each subproperty
    /// gets its own copy, initialised at the earliest tick of its clock at
    /// or after the attempt begins, so the injected assign state carries
    /// the clock of the sequence it leads rather than the leading clock.
    pub(super) fn sva_inject_init(node: &mut SvaNode, init: &[SvaMatchItem]) {
        let inject = |nfa: &mut SvaNfa| {
            let clock = nfa.clock_of(nfa.start);
            nfa.states
                .push(vec![SvaEdge::Assign(init.to_vec(), nfa.start)]);
            nfa.start = nfa.states.len() - 1;
            if clock != 0 {
                nfa.clk.resize(nfa.states.len(), 0);
                let start = nfa.start;
                nfa.clk[start] = clock;
            }
        };
        match node {
            SvaNode::Seq(nfa, _) => inject(nfa),
            SvaNode::Impl { ante, .. } | SvaNode::Followed { ante, .. } => inject(ante),
            SvaNode::Not(inner) => Self::sva_inject_init(inner, init),
            SvaNode::And(a, b)
            | SvaNode::Or(a, b)
            | SvaNode::Iff(a, b)
            | SvaNode::Implies(a, b)
            | SvaNode::Until {
                left: a, right: b, ..
            } => {
                Self::sva_inject_init(a, init);
                Self::sva_inject_init(b, init);
            }
            SvaNode::Abort { body, .. } => Self::sva_inject_init(body, init),
            // Not modelled: initialisers ahead of `s_eventually` /
            // `s_always` of a boolean.
            SvaNode::Eventually(_) | SvaNode::Always(_) => {}
            SvaNode::AlwaysProp(inner) | SvaNode::EventuallyProp(inner) => Self::sva_inject_init(inner, init),
        }
    }

    /// Compile a property body (§16.12) into an `SvaNode`.
    pub(super) fn sva_compile_node(&mut self, e: &Expression) -> SvaNode {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        match &e.kind {
            ExprKind::Paren(inner) => self.sva_compile_node(inner),
            // §16.10: a property's local variables; their initialisers run
            // at the start of each evaluation.
            ExprKind::SystemCall(bx_system_call6) if bx_system_call6.name == "$sva_locals" && !bx_system_call6.args.is_empty() => {let (_name, args) = (&bx_system_call6.name, &bx_system_call6.args);
                let (body, inits) = args.split_last().unwrap();
                let items = self.sva_match_items(inits);
                let mut node = self.sva_compile_node(body);
                if !items.is_empty() {
                    Self::sva_inject_init(&mut node, &items);
                }
                node
            }
            ExprKind::SystemCall(bx_system_call7)
                if matches!(
                    bx_system_call7.name.as_str(),
                    "$sva_follow_overlap" | "$sva_follow_nonoverlap"
                ) && bx_system_call7.args.len() == 2 =>
            {let (name, args) = (&bx_system_call7.name, &bx_system_call7.args);
                SvaNode::Followed {
                    ante: self.sva_build_seq(&args[0]),
                    overlap: name == "$sva_follow_overlap",
                    cons: Box::new(self.sva_compile_node(&args[1])),
                }
            }
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::OrMinusArrow | BinaryOp::OrFatArrow) =>
            {
                let ante = self.sva_build_seq(left);
                SvaNode::Impl {
                    ante,
                    overlap: matches!(op, BinaryOp::OrMinusArrow),
                    cons: Box::new(self.sva_compile_node(right)),
                }
            }
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::SvaAnd)
                    && (Self::sva_has_property_op(left)
                        || Self::sva_has_property_op(right)
                        // §16.13.2: `(@(posedge c0) a) and (@(posedge c1) b)`
                        // joins two properties on their own clocks, not one
                        // sequence compound stepped on the leading clock.
                        || self.sva_mc_clocks.is_some()) =>
            {
                SvaNode::And(
                    Box::new(self.sva_compile_node(left)),
                    Box::new(self.sva_compile_node(right)),
                )
            }
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::SeqOr)
                    && (Self::sva_has_property_op(left)
                        || Self::sva_has_property_op(right)
                        || self.sva_mc_clocks.is_some()) =>
            {
                SvaNode::Or(
                    Box::new(self.sva_compile_node(left)),
                    Box::new(self.sva_compile_node(right)),
                )
            }
            ExprKind::SystemCall(bx_system_call8) if bx_system_call8.name == "$sva_not" && bx_system_call8.args.len() == 1 => {let (_name, args) = (&bx_system_call8.name, &bx_system_call8.args);
                SvaNode::Not(Box::new(self.sva_compile_node(&args[0])))
            }
            ExprKind::Unary { op, operand }
                if matches!(op, UnaryOp::LogNot) && Self::sva_is_temporal(operand) =>
            {
                SvaNode::Not(Box::new(self.sva_compile_node(operand)))
            }
            ExprKind::Unary { op, operand } if matches!(op, UnaryOp::SEventually) => {
                if Self::sva_has_inner_clock(operand) {
                    // §16.13.2: the operand is a multiclocked property,
                    // started afresh at every leading tick.
                    SvaNode::EventuallyProp(Box::new(self.sva_compile_node(operand)))
                } else {
                    SvaNode::Eventually((**operand).clone())
                }
            }
            ExprKind::Unary { op, operand } if matches!(op, UnaryOp::SAlways) => {
                if Self::sva_has_inner_clock(operand) {
                    SvaNode::AlwaysProp(Box::new(self.sva_compile_node(operand)))
                } else {
                    SvaNode::Always((**operand).clone())
                }
            }
            ExprKind::Binary { op, left, right }
                if matches!(op, BinaryOp::Until | BinaryOp::SUntil) =>
            {
                let strong = matches!(op, BinaryOp::SUntil);
                if !Self::sva_is_temporal(left)
                    && !Self::sva_is_temporal(right)
                    && !Self::sva_has_property_op(left)
                    && !Self::sva_has_property_op(right)
                {
                    // Keep the constant-space NFA for Boolean operands.
                    SvaNode::Seq(self.sva_build_seq(e), strong)
                } else {
                    SvaNode::Until {
                        left: Box::new(self.sva_compile_node(left)),
                        right: Box::new(self.sva_compile_node(right)),
                        strong,
                    }
                }
            }
            ExprKind::Binary {
                op: BinaryOp::Iff,
                left,
                right,
            } if Self::sva_is_temporal(left)
                || Self::sva_is_temporal(right)
                || Self::sva_has_property_op(left)
                || Self::sva_has_property_op(right) =>
            {
                SvaNode::Iff(
                    Box::new(self.sva_compile_node(left)),
                    Box::new(self.sva_compile_node(right)),
                )
            }
            // §16.12.8 `p implies q`, kept by the parser as `$sva_implies(p, q)`.
            ExprKind::SystemCall(bx_system_call9) if bx_system_call9.name == "$sva_implies" && bx_system_call9.args.len() == 2 => {let (_name, args) = (&bx_system_call9.name, &bx_system_call9.args);
                SvaNode::Implies(
                    Box::new(self.sva_compile_node(&args[0])),
                    Box::new(self.sva_compile_node(&args[1])),
                )
            }
            // §16.12.14 abort properties, `$sva_<operator>(cond, body)`.
            ExprKind::SystemCall(bx_system_call10)
                if Self::sva_abort_marker(&bx_system_call10.name) && bx_system_call10.args.len() == 2 =>
            {let (name, args) = (&bx_system_call10.name, &bx_system_call10.args);
                SvaNode::Abort {
                    cond: args[0].clone(),
                    accept: name.ends_with("accept_on"),
                    sync: name.starts_with("$sva_sync_"),
                    body: Box::new(self.sva_compile_node(&args[1])),
                }
            }
            // §16.12.2 `strong(seq)` / `weak(seq)` as a property.
            ExprKind::SystemCall(bx_system_call11)
                if matches!(bx_system_call11.name.as_str(), "$sva_strong" | "$sva_weak") && bx_system_call11.args.len() == 1 =>
            {let (name, args) = (&bx_system_call11.name, &bx_system_call11.args);
                let nfa = self.sva_build_seq(&args[0]);
                SvaNode::Seq(nfa, name == "$sva_strong")
            }
            _ => SvaNode::Seq(self.sva_build_seq(e), false),
        }
    }

    /// Whether one `and`/`or` operand fails at the end of simulation: a
    /// resolved Pass/Vacuous holds, a resolved Fail already failed, and a
    /// still-pending operand fails iff its own evaluation would fail once the
    /// clock stops.
    fn sva_op_fails(resolved: &Option<SvaOutcome>, node: &SvaNode, st: &SvaState) -> bool {
        match resolved {
            Some(SvaOutcome::Fail) => true,
            Some(_) => false, // Pass / Vacuous
            None => Self::sva_fails_at_end(node, st),
        }
    }

    /// §16.14.8: whether a body operand's attempt is nonvacuous, given how
    /// far it has resolved. `SvaOutcome` only separates a vacuous success
    /// from a nonvacuous one; a failure must be judged from the node/state
    /// itself, because `not` of a vacuous success fails vacuously while a
    /// failing sequence or implication whose antecedent matched is nonvacuous.
    pub(super) fn sva_op_nonvacuous(
        resolved: &Option<SvaOutcome>,
        node: &SvaNode,
        st: &SvaState,
    ) -> bool {
        match resolved {
            Some(SvaOutcome::Pass) => true,
            Some(SvaOutcome::Vacuous) => false,
            Some(SvaOutcome::Fail) | None => Self::sva_attempt_nonvacuous(node, st),
        }
    }

    /// §16.14.8: the nonvacuity of an attempt in its current state, whether
    /// or not it has resolved. A sequence attempt is always nonvacuous; an
    /// implication is nonvacuous iff some consequent started by a match was
    /// nonvacuous; each compound operator keeps a recursive rule. For a
    /// pending operand the value is how far the attempt has established
    /// nonvacuity; an `or` that already holds settles on it without waiting
    /// for the operand to resolve.
    fn sva_attempt_nonvacuous(node: &SvaNode, st: &SvaState) -> bool {
        match (node, st) {
            // §16.14.8: an evaluation attempt of a sequence expression is
            // always nonvacuous, whether the sequence matched or failed.
            (SvaNode::Seq(..), SvaState::Seq(_)) => true,
            // A match that started a consequent whose attempt is nonvacuous
            // (a sequence always is) makes the implication nonvacuous before
            // that consequent resolves. A nonoverlapped consequent still
            // waiting for its first clock tick has not started yet.
            (
                SvaNode::Impl { cons: cn, .. } | SvaNode::Followed { cons: cn, .. },
                SvaState::Impl {
                    nonvacuous, cons, ..
                }
                | SvaState::Followed {
                    nonvacuous, cons, ..
                },
            ) => {
                *nonvacuous
                    || cons
                        .iter()
                        .any(|(delay, cs)| *delay == 0 && Self::sva_attempt_nonvacuous(cn, cs))
            }
            (SvaNode::Not(inner), SvaState::Not(ist)) => Self::sva_attempt_nonvacuous(inner, ist),
            (SvaNode::Or(na, nb), SvaState::Or { a, b, ra, rb }) => {
                Self::sva_op_nonvacuous(ra, na, a) || Self::sva_op_nonvacuous(rb, nb, b)
            }
            (SvaNode::And(na, nb), SvaState::And { a, b, ra, rb }) => {
                Self::sva_op_nonvacuous(ra, na, a) || Self::sva_op_nonvacuous(rb, nb, b)
            }
            // §16.14.8: either operand makes `iff` nonvacuous.
            (SvaNode::Iff(na, nb), SvaState::And { a, b, ra, rb }) => {
                Self::sva_op_nonvacuous(ra, na, a) || Self::sva_op_nonvacuous(rb, nb, b)
            }
            // §16.14.8 (z): `p implies q` is nonvacuous iff `p` holds
            // nonvacuously and `q`'s attempt is nonvacuous.
            (SvaNode::Implies(_, nb), SvaState::And { b, ra, rb, .. }) => {
                *ra == Some(SvaOutcome::Pass) && Self::sva_op_nonvacuous(rb, nb, b)
            }
            (SvaNode::Until { .. }, SvaState::Until { nonvacuous, .. }) => *nonvacuous,
            (SvaNode::Eventually(_), SvaState::Leaf(_))
            | (SvaNode::Always(_), SvaState::Leaf(_)) => true,
            (SvaNode::AlwaysProp(inner), SvaState::PropRuns { runs, .. })
            | (SvaNode::EventuallyProp(inner), SvaState::PropRuns { runs, .. }) => {
                runs.iter().any(|st| Self::sva_attempt_nonvacuous(inner, st))
            }
            // §16.14.8: an aborted attempt is vacuous; otherwise the body's
            // attempt decides.
            (
                SvaNode::Abort { body, .. },
                SvaState::Abort {
                    body: bst, aborted, ..
                },
            ) => !*aborted && Self::sva_attempt_nonvacuous(body, bst),
            _ => false,
        }
    }

    /// Whether a pending property fails at the end of simulation (§16.12.2–3).
    /// A weak sequence holds when the clock stops; property `not` inverts
    /// that result just as it inverts a completed operand's result.
    pub(super) fn sva_fails_at_end(node: &SvaNode, st: &SvaState) -> bool {
        match (node, st) {
            (SvaNode::Seq(_, strong), SvaState::Seq(_)) => *strong,
            (SvaNode::Not(inner), SvaState::Not(ist)) => !Self::sva_fails_at_end(inner, ist),
            (SvaNode::Eventually(_), SvaState::Leaf(_)) => true,
            (SvaNode::EventuallyProp(_), SvaState::PropRuns { .. }) => true,
            (SvaNode::AlwaysProp(inner), SvaState::PropRuns { runs, .. }) => {
                runs.iter().any(|st| Self::sva_fails_at_end(inner, st))
            }
            (SvaNode::Impl { cons: cn, .. }, SvaState::Impl { cons, .. })
            | (SvaNode::Followed { cons: cn, .. }, SvaState::Followed { cons, .. }) => {
                // A nonoverlapped consequent still waiting for its first
                // clock tick has not started an evaluation yet.
                cons.iter()
                    .any(|(delay, cs)| *delay == 0 && Self::sva_fails_at_end(cn, cs))
            }
            // §16.12.6: `p && q` (And) fails at end when EITHER operand fails;
            // `p or q` (Or) fails only when BOTH operands fail. An operand
            // already resolved to Pass/Vacuous can't fail; one already
            // resolved to Fail already failed; one still pending fails iff
            // its own evaluation would fail once the clock stops.
            (SvaNode::And(na, nb), SvaState::And { a, b, ra, rb }) => {
                Self::sva_op_fails(ra, na, a) || Self::sva_op_fails(rb, nb, b)
            }
            (SvaNode::Or(na, nb), SvaState::Or { a, b, ra, rb }) => {
                Self::sva_op_fails(ra, na, a) && Self::sva_op_fails(rb, nb, b)
            }
            (SvaNode::Iff(na, nb), SvaState::And { a, b, ra, rb }) => {
                Self::sva_op_fails(ra, na, a) != Self::sva_op_fails(rb, nb, b)
            }
            (SvaNode::Implies(na, nb), SvaState::And { a, b, ra, rb }) => {
                !Self::sva_op_fails(ra, na, a) && Self::sva_op_fails(rb, nb, b)
            }
            (
                SvaNode::Until {
                    left,
                    right,
                    strong,
                },
                SvaState::Until { ticks, .. },
            ) => Self::sva_until_fails_at_end(left, right, *strong, ticks),
            // §16.12.14: an abort in flight has its operand's result; one
            // its condition settled is no longer in flight.
            (SvaNode::Abort { body, .. }, SvaState::Abort { body: bst, .. }) => {
                Self::sva_fails_at_end(body, bst)
            }
            _ => false,
        }
    }

    /// `--sva-or-settle-early`: is the evaluation `st` of `node`, still
    /// running, already known to be nonvacuous (§16.14.8)? A sequence's
    /// always is; an implication's once an antecedent match has queued a
    /// consequent whose evaluation is. Unlike `sva_attempt_nonvacuous`, a
    /// consequent still waiting for its first tick counts, and so does any
    /// other operator.
    fn sva_known_nonvacuous(node: &SvaNode, st: &SvaState) -> bool {
        match (node, st) {
            (SvaNode::Not(n), SvaState::Not(s)) => Self::sva_known_nonvacuous(n, s),
            (
                SvaNode::Impl { cons: cn, .. },
                SvaState::Impl {
                    nonvacuous, cons, ..
                },
            ) => {
                *nonvacuous
                    || cons
                        .iter()
                        .any(|(_, cs)| Self::sva_known_nonvacuous(cn, cs))
            }
            (SvaNode::And(na, nb), SvaState::And { a, b, ra, rb })
            | (SvaNode::Or(na, nb), SvaState::Or { a, b, ra, rb }) => {
                ra.map_or_else(|| Self::sva_known_nonvacuous(na, a), |r| r.nonvacuous())
                    || rb.map_or_else(|| Self::sva_known_nonvacuous(nb, b), |r| r.nonvacuous())
            }
            _ => true,
        }
    }

    /// End of simulation (§16.12.2–3): settle pending failures before final
    /// procedures inspect the assertion actions' results.
    pub(super) fn sva_end_of_sim(&mut self) {
        for i in 0..self.sva_sites.len() {
            // Sequence monitors and end-point sites are not assertions.
            if self.sva_sites[i].kind == 3 || self.sva_sites[i].seq_endpoint.is_some() {
                continue;
            }
            // Guards and fail actions may call functions after `$finish`:
            // lift the flag as final procedures do.
            let was_finished = self.finished;
            self.finished = false;
            let disabled = self.sva_site_disabled(i);
            self.sva_end_deferred(i);
            let node = self.sva_sites[i].node.clone();
            let span_key = self.sva_sites[i].stat_key;
            let attempts = std::mem::take(&mut self.sva_sites[i].attempts);
            let metas = self.sva_take_meta(i, attempts.len());
            let settled = std::mem::take(&mut self.sva_sites[i].settled);
            let settled_meta = std::mem::take(&mut self.sva_sites[i].settled_meta);
            let prev_active = self.active_sva_site.replace(i);
            // §16.12.14: an abort that settled an attempt after the last tick.
            self.sva_report_outcomes(i, settled, settled_meta);
            if disabled {
                self.finished = was_finished;
                self.active_sva_site = prev_active;
                continue;
            }
            for (st, meta) in attempts.iter().zip(&metas) {
                if Self::sva_fails_at_end(&node, st) {
                    if self.vpi_assert_on {
                        self.vpi_assert_fire(i, vpi_assert::CB_STEP_FAILURE, meta.start_time);
                        self.vpi_assert_fire(i, vpi_assert::CB_FAILURE, meta.start_time);
                    }
                    self.sva_tally(i, span_key, false);
                }
            }
            self.finished = was_finished;
            self.active_sva_site = prev_active;
        }
    }

    /// §16.12: `disable iff` uses the current value in the assertion's
    /// scope, independently of its sampling clock.
    pub(super) fn sva_site_disabled(&mut self, i: usize) -> bool {
        // A guard of signal reads and operators gives the same result while
        // none of its cells moves (#1654).
        if let Some(memo) = &self.sva_sites[i].guard_memo
            && let Some(last) = memo.last
            && memo
                .ids
                .iter()
                .zip(&memo.seen)
                .all(|(&id, seen)| self.signal_table[id] == *seen)
        {
            return last;
        }
        let Some(guard) = self.sva_sites[i].disable.take() else {
            return false;
        };
        self.sva_edge_counts[2] += 1;
        let prev_active = self.active_sva_site.replace(i);
        let prev_scope = self.activation_scope.borrow().clone();
        *self.activation_scope.borrow_mut() = Some(self.sva_sites[i].scope.clone());
        let disabled = self.eval_expr(&guard).is_true();
        self.sva_sites[i].disable = Some(guard);
        self.active_sva_site = prev_active;
        *self.activation_scope.borrow_mut() = prev_scope;
        if let Some(mut memo) = self.sva_sites[i].guard_memo.take() {
            memo.seen.clear();
            memo.seen
                .extend(memo.ids.iter().map(|&id| self.signal_table[id].clone()));
            memo.last = Some(disabled);
            self.sva_sites[i].guard_memo = Some(memo);
        }
        disabled
    }

    /// The cells a quiet guard reads, when they are all in the signal table
    /// (`SvaClockedSite::guard_memo`).
    pub(super) fn sva_guard_memo(&self, guard: &Expression) -> Option<SvaGuardMemo> {
        fn cells(e: &Expression, out: &mut Vec<usize>) -> bool {
            match &e.kind {
                ExprKind::Number(_) => true,
                ExprKind::SystemCall(bx_system_call12) if bx_system_call12.name == SVA_SIG_MARKER => {let (_name, args) = (&bx_system_call12.name, &bx_system_call12.args);
                    match Simulator::sva_signal_marker_id(args) {
                        Some(id) if args.len() == 1 => {
                            out.push(id);
                            true
                        }
                        _ => false,
                    }
                }
                ExprKind::Paren(inner) => cells(inner, out),
                ExprKind::Unary { operand, .. } => cells(operand, out),
                ExprKind::Binary { left, right, .. } => cells(left, out) && cells(right, out),
                _ => false,
            }
        }
        if !Self::sva_quiet_disable(guard) {
            return None;
        }
        let mut ids = Vec::new();
        if !cells(guard, &mut ids) {
            return None;
        }
        ids.sort_unstable();
        ids.dedup();
        if ids.iter().any(|&id| id >= self.signal_table.len()) {
            return None;
        }
        Some(SvaGuardMemo {
            ids,
            ..Default::default()
        })
    }

    /// A guard made of reads and operators has nothing to do when there
    /// are no attempts or matured procedural instances (§16.12).
    pub(super) fn sva_quiet_disable(expr: &Expression) -> bool {
        use crate::ast::expr::{BinaryOp as B, UnaryOp as U};
        match &expr.kind {
            ExprKind::Number(_) => true,
            ExprKind::SystemCall(bx_system_call13) => { let (name, args) = (&bx_system_call13.name, &bx_system_call13.args); name == SVA_SIG_MARKER && args.len() == 1 },
            ExprKind::Paren(inner) => Self::sva_quiet_disable(inner),
            ExprKind::Unary { op, operand } if matches!(op, U::LogNot | U::BitNot) => {
                Self::sva_quiet_disable(operand)
            }
            ExprKind::Binary { op, left, right }
                if matches!(
                    op,
                    B::LogAnd
                        | B::LogOr
                        | B::BitAnd
                        | B::BitOr
                        | B::BitXor
                        | B::BitXnor
                        | B::Eq
                        | B::Neq
                        | B::CaseEq
                        | B::CaseNeq
                        | B::Lt
                        | B::Leq
                        | B::Gt
                        | B::Geq
                ) =>
            {
                Self::sva_quiet_disable(left) && Self::sva_quiet_disable(right)
            }
            _ => false,
        }
    }

    pub(super) fn sva_cancel_disabled(&mut self, i: usize) -> bool {
        let disabled = self.sva_site_disabled(i);
        if disabled && self.sva_defer_cancel(i, sva_future::SvaDeferred::Disable) {
            self.sva_sites[i].matured.clear();
        } else if disabled {
            self.sva_drop_attempts(i);
            self.sva_sites[i].matured.clear();
        }
        disabled
    }

    /// Drop the attempts in flight a `disable iff` disables.
    pub(super) fn sva_drop_attempts(&mut self, i: usize) {
        // IEEE 1800-2017 Clause 39: each attempt `disable iff` discards
        // is a cbAssertionDisabledEvaluation.
        if self.vpi_assert_on && !self.sva_sites[i].attempts.is_empty() {
            let n = self.sva_sites[i].attempts.len();
            let metas = self.sva_take_meta(i, n);
            self.sva_sites[i].attempts.clear();
            for meta in metas {
                self.vpi_assert_fire(i, vpi_assert::CB_DISABLED_EVALUATION, meta.start_time);
            }
        }
        self.sva_sites[i].attempts.clear();
        self.sva_sites[i].attempt_meta.clear();
    }

    /// Does the expression contain a property-only operator (implication,
    /// `not` of a sequence, `s_eventually`, ...)? Decides whether an
    /// `and`/`or` joins properties or sequences.
    pub(super) fn sva_has_property_op(e: &Expression) -> bool {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        match &e.kind {
            ExprKind::Paren(inner) => Self::sva_has_property_op(inner),
            ExprKind::SystemCall(bx_system_call14) if bx_system_call14.name == "$sva_locals" => {let (_name, args) = (&bx_system_call14.name, &bx_system_call14.args);
                args.last().is_some_and(Self::sva_has_property_op)
            }
            ExprKind::SystemCall(bx_system_call15)
                if matches!(
                    bx_system_call15.name.as_str(),
                    "$sva_follow_overlap" | "$sva_follow_nonoverlap" | "$sva_implies" | "$sva_not"
                ) || Self::sva_abort_marker(&bx_system_call15.name) =>
            {let _name = &bx_system_call15.name;
                true
            }
            ExprKind::Binary { op, left, right } => {
                matches!(
                    op,
                    BinaryOp::OrMinusArrow
                        | BinaryOp::OrFatArrow
                        | BinaryOp::Until
                        | BinaryOp::SUntil
                        | BinaryOp::Iff
                ) || (matches!(op, BinaryOp::SvaAnd | BinaryOp::SeqOr)
                    && (Self::sva_has_property_op(left) || Self::sva_has_property_op(right)))
            }
            ExprKind::Unary { op, operand } => {
                matches!(op, UnaryOp::SEventually | UnaryOp::SAlways)
                    || (matches!(op, UnaryOp::LogNot) && Self::sva_is_temporal(operand))
            }
            _ => false,
        }
    }

    /// The markers the parser emits for the §16.12.14 abort properties.
    pub(super) fn sva_abort_marker(name: &str) -> bool {
        matches!(
            name,
            "$sva_accept_on" | "$sva_reject_on" | "$sva_sync_accept_on" | "$sva_sync_reject_on"
        )
    }

    /// Whether a compiled property holds an asynchronous abort (§16.12.14).
    pub(super) fn sva_has_async_abort(node: &SvaNode) -> bool {
        match node {
            SvaNode::Abort { sync, body, .. } => !*sync || Self::sva_has_async_abort(body),
            SvaNode::Not(inner) => Self::sva_has_async_abort(inner),
            SvaNode::Impl { cons, .. } | SvaNode::Followed { cons, .. } => {
                Self::sva_has_async_abort(cons)
            }
            SvaNode::And(a, b)
            | SvaNode::Or(a, b)
            | SvaNode::Iff(a, b)
            | SvaNode::Implies(a, b)
            | SvaNode::Until {
                left: a, right: b, ..
            } => Self::sva_has_async_abort(a) || Self::sva_has_async_abort(b),
            SvaNode::Seq(..) | SvaNode::Eventually(_) | SvaNode::Always(_) => false,
            SvaNode::AlwaysProp(inner) | SvaNode::EventuallyProp(inner) => {
                Self::sva_has_async_abort(inner)
            }
        }
    }

    /// Split a site body into its `disable iff` guard and compiled property.
    pub(super) fn sva_compile_site(&mut self, body: &Expression) -> (Option<Expression>, SvaNode) {
        let mut inner = body;
        while let ExprKind::Paren(p) = &inner.kind {
            inner = p;
        }
        if let ExprKind::Binary { op, left, right } = &inner.kind {
            if matches!(op, crate::ast::expr::BinaryOp::SvaDisableIff) {
                let node = self.sva_compile_node(right);
                return (Some((**left).clone()), node);
            }
        }
        (None, self.sva_compile_node(inner))
    }

    pub(super) fn sva_new_state(node: &SvaNode, env: &SvaEnv) -> SvaState {
        match node {
            SvaNode::Seq(..) => SvaState::Seq(SvaRun::with_env(env.clone())),
            SvaNode::Not(inner) => SvaState::Not(Box::new(Self::sva_new_state(inner, env))),
            SvaNode::Impl { .. } => SvaState::Impl {
                ante: SvaRun::with_env(env.clone()),
                ante_alive: true,
                nonvacuous: false,
                cons: Vec::new(),
            },
            SvaNode::Followed { .. } => SvaState::Followed {
                ante: SvaRun::with_env(env.clone()),
                ante_alive: true,
                nonvacuous: false,
                cons: Vec::new(),
            },
            SvaNode::And(a, b) | SvaNode::Iff(a, b) | SvaNode::Implies(a, b) => SvaState::And {
                a: Box::new(Self::sva_new_state(a, env)),
                b: Box::new(Self::sva_new_state(b, env)),
                ra: None,
                rb: None,
            },
            SvaNode::Or(a, b) => SvaState::Or {
                a: Box::new(Self::sva_new_state(a, env)),
                b: Box::new(Self::sva_new_state(b, env)),
                ra: None,
                rb: None,
            },
            SvaNode::Until { .. } => SvaState::Until {
                env: env.clone(),
                ticks: VecDeque::new(),
                nonvacuous: false,
                closed: false,
            },
            SvaNode::Eventually(_) | SvaNode::Always(_) => SvaState::Leaf(env.clone()),
            SvaNode::AlwaysProp(_) | SvaNode::EventuallyProp(_) => SvaState::PropRuns {
                env: env.clone(),
                runs: Vec::new(),
            },
            SvaNode::Abort { body, .. } => SvaState::Abort {
                body: Box::new(Self::sva_new_state(body, env)),
                env: env.clone(),
                started: false,
                aborted: false,
            },
        }
    }

    /// Evaluate `e` for a thread whose local variables (§16.10) are `env`:
    /// they are installed as `sva_lv` for the reads of their slot markers.
    pub(super) fn sva_eval_env(&mut self, e: &Expression, env: &mut SvaEnv) -> Value {
        if let ExprKind::SystemCall(bx_system_call16) = &e.kind
            && bx_system_call16.name == "$sva_not"
            && bx_system_call16.args.len() == 1
        {let (_name, args) = (&bx_system_call16.name, &bx_system_call16.args);
            return Value::from_u64(u64::from(!self.sva_eval_env(&args[0], env).is_true()), 1);
        }
        if env.is_empty() {
            return self.eval_expr(e);
        }
        std::mem::swap(&mut self.sva_lv, env);
        let v = self.eval_expr(e);
        std::mem::swap(&mut self.sva_lv, env);
        v
    }

    /// Run match items on a copy of `env` (§16.10 assignments in order,
    /// §16.11 subroutine calls for their side effects).
    pub(super) fn sva_run_match_items(&mut self, items: &[SvaMatchItem], env: &SvaEnv) -> SvaEnv {
        let mut env = env.clone();
        for it in items {
            match it.slot {
                Some((k, w, signed)) => {
                    // §11.6.1: the right-hand side of an assignment is sized
                    // with its target, so `x = a + b` keeps the carry when
                    // `x` is wider than `a` and `b`.
                    std::mem::swap(&mut self.sva_lv, &mut env);
                    let v = self.eval_expr_ctx(&it.expr, w);
                    std::mem::swap(&mut self.sva_lv, &mut env);
                    let mut v = v.resize_for_assign(w);
                    v.is_signed = signed;
                    if let Some(slot) = env.get_mut(k) {
                        *slot = v;
                    }
                }
                None => {
                    let stmt = Statement::new(StatementKind::Expr(it.expr.clone()), it.expr.span);
                    // §21.2.1.7: the call runs in the assertion's scope, as
                    // its action block does, so `%m` names the instance
                    // (and the assertion's label), not the root.
                    let site = self
                        .active_sva_site
                        .and_then(|i| self.sva_sites.get(i))
                        .map(|s| (s.action_pid, s.scope.clone(), s.m_chain.clone()));
                    let saved = site.map(|(pid, scope, m_chain)| {
                        (
                            std::mem::replace(&mut self.current_pid, pid),
                            std::mem::replace(&mut self.current_scope, scope),
                            std::mem::take(&mut self.m_block_scope),
                            std::mem::replace(&mut self.m_block_active, false),
                            std::mem::replace(&mut self.m_scope_stack, m_chain),
                        )
                    });
                    std::mem::swap(&mut self.sva_lv, &mut env);
                    self.exec_statement(&stmt);
                    std::mem::swap(&mut self.sva_lv, &mut env);
                    if let Some((pid, scope, block_scope, block_active, m_scope)) = saved {
                        self.current_pid = pid;
                        self.current_scope = scope;
                        self.m_block_scope = block_scope;
                        self.m_block_active = block_active;
                        self.m_scope_stack = m_scope;
                    }
                }
            }
        }
        env
    }

    /// §16.10: the local variables after both operands of an `and` /
    /// `intersect` matched: `a`'s, with every slot `b` assigned (changed from
    /// the values the compound was entered with) taken from `b`.
    pub(super) fn sva_merge_env(a: &SvaEnv, b: &SvaEnv, base: &SvaEnv) -> SvaEnv {
        let mut out = a.clone();
        for (k, v) in b.iter().enumerate() {
            if base.get(k) != Some(v) {
                if let Some(o) = out.get_mut(k) {
                    *o = v.clone();
                }
            }
        }
        out
    }

    /// Advance a sequence automaton by one clock tick (the first call is the
    /// start tick). Returns the local variables of each thread that matched
    /// at this tick (none: no match), and whether the run is still alive.
    /// With `first_match` the run stops after the tick of its first match:
    /// every match ending at that tick is still explored (§16.9.8), so the
    /// match items attached to each of them run (§16.11), but no thread is
    /// carried into a later tick.
    pub(super) fn sva_run_advance(
        &mut self,
        nfa: &SvaNfa,
        run: &mut SvaRun,
        first_match: bool,
    ) -> (Vec<SvaEnv>, bool) {
        self.sva_run_advance_ex(nfa, run, first_match, false)
    }

    /// `sva_run_advance` for an implication or followed-by antecedent:
    /// with `nonempty` an empty match (one reached at the start tick
    /// without checking a boolean) is not reported. Annex F (§F.5.3, the
    /// `|->` and `#-#` clauses range over nonempty prefixes) and §16.12.7:
    /// an empty match of the antecedent starts no consequent.
    pub(super) fn sva_run_advance_ex(
        &mut self,
        nfa: &SvaNfa,
        run: &mut SvaRun,
        first_match: bool,
        nonempty: bool,
    ) -> (Vec<SvaEnv>, bool) {
        self.sva_run_paths(nfa, run, first_match, nonempty, &mut Vec::new())
    }

    // Preserve zero-length paths across a compound edge. Only the outer
    // antecedent discards them, since a following term can consume a tick.
    fn sva_run_paths(
        &mut self,
        nfa: &SvaNfa,
        run: &mut SvaRun,
        first_match: bool,
        nonempty: bool,
        empty_hits: &mut Vec<SvaEnv>,
    ) -> (Vec<SvaEnv>, bool) {
        // Each work item carries whether its path is still empty: only
        // tracked for a `nonempty` run at its start tick.
        let mut work: Vec<(usize, SvaEnv, bool)> = Vec::new();
        let mut subs: Vec<SvaSubRun> = Vec::new();
        let mut carried: Vec<(usize, SvaEnv)> = Vec::new();
        if !run.started {
            // §16.13.2: a subproperty clocked by another clock starts at
            // that clock's nearest tick at or after the point its
            // evaluation began (an `and` operand, an overlapping
            // implication's consequent), not at the leading tick that
            // happened to advance the attempt first.
            let mask = self.sva_clk_mask;
            if mask != u64::MAX && mask & (1u64 << nfa.clock_of(nfa.start)) == 0 {
                return (Vec::new(), true);
            }
            run.started = true;
            work.push((nfa.start, std::mem::take(&mut run.init_env), nonempty));
        } else {
            // §16.13: a thread waiting for a clock that did not tick goes on
            // waiting.
            let mask = self.sva_clk_mask;
            for (pc, env) in run.pcs.drain(..) {
                if mask & (1u64 << nfa.clock_of(pc)) == 0 {
                    carried.push((pc, env));
                    continue;
                }
                for e in &nfa.states[pc] {
                    if let SvaEdge::Tick(t) | SvaEdge::Sync(t) = e {
                        work.push((*t, env.clone(), false));
                    }
                }
            }
            for mut sub in run.subs.drain(..) {
                if mask & (1u64 << nfa.clock_of(sub.at.0)) == 0 {
                    subs.push(sub);
                    continue;
                }
                let (m, alive) = self.sva_sub_advance(nfa, &mut sub, false, &mut Vec::new());
                for env in m {
                    work.push((sub.target, env, false));
                }
                if alive {
                    subs.push(sub);
                }
            }
        }
        // A state is visited once per distinct set of local values; a run
        // with no locals (every env empty) needs only the state.
        // An empty path and a nonempty one through the same state are
        // visited separately.
        let mut visited = vec![[false; 2]; nfa.states.len()];
        let mut seen: Vec<(usize, SvaEnv, bool)> = Vec::new();
        let mut tick_pcs: Vec<(usize, SvaEnv)> = Vec::new();
        let mut matched: Vec<SvaEnv> = Vec::new();
        while let Some((pc, mut env, empty)) = work.pop() {
            if env.is_empty() {
                if visited[pc][empty as usize] {
                    continue;
                }
                visited[pc][empty as usize] = true;
            } else {
                if seen.iter().any(|(p, e, m)| *p == pc && *e == env && *m == empty) {
                    continue;
                }
                seen.push((pc, env.clone(), empty));
            }
            if pc == nfa.accept && empty {
                empty_hits.push(env.clone());
            }
            if pc == nfa.accept && !empty && !matched.contains(&env) {
                matched.push(env.clone());
            }
            // §16.9.7 / §16.9.8 / §16.11: a `first_match` run (a sequence
            // used as a property, §16.12.2, or an explicit `first_match`)
            // is decided by its earliest ending tick, but every match
            // ending at that tick counts: the union of `or` operands can
            // hold two matches at one tick, each with its own attached
            // subroutine calls, and all of them execute. So the rest of
            // this tick's paths are explored even after a match; the run
            // is then terminated below instead of carrying threads into a
            // later tick, whose matches `first_match` discards.
            for ei in 0..nfa.states[pc].len() {
                match &nfa.states[pc][ei] {
                    SvaEdge::Eps(t) => work.push((*t, env.clone(), empty)),
                    SvaEdge::Check(c, t, code) => {
                        if self.sva_eval_leaf(c, code, &mut env) {
                            work.push((*t, env.clone(), false));
                        }
                    }
                    SvaEdge::Tick(_) => {
                        if !tick_pcs.iter().any(|(p, e)| *p == pc && *e == env) {
                            tick_pcs.push((pc, env.clone()));
                        }
                    }
                    // §16.13.1 `##0 @(c)`: on now if `c` ticked in this
                    // time step, else at its next tick.
                    SvaEdge::Sync(t) => {
                        if self.sva_clk_mask & (1u64 << nfa.clock_of(pc)) != 0 {
                            work.push((*t, env.clone(), empty));
                        } else if !tick_pcs.iter().any(|(p, e)| *p == pc && *e == env) {
                            tick_pcs.push((pc, env.clone()));
                        }
                    }
                    // §16.9.11 / §16.13.5: the thread forks over the
                    // matches the end-point site reports at this cycle,
                    // each with its flowing local values (§16.10).
                    SvaEdge::Endpoint {
                        site,
                        matched,
                        flow,
                        target,
                    } => {
                        let (site, matched, target) = (*site, *matched, *target);
                        let flow = flow.clone();
                        for menv in self.seq_endpoint_envs(site, matched) {
                            let mut next = env.clone();
                            for (slot, tgt) in &flow {
                                let Some(v) = menv.get(*slot) else {
                                    continue;
                                };
                                match tgt {
                                    SvaEndpointFlow::Local(k) => {
                                        if let Some(dst) = next.get_mut(*k) {
                                            let (w, signed) =
                                                (dst.width, dst.is_signed);
                                            let mut v = v.clone().resize_for_assign(w);
                                            v.is_signed = signed;
                                            *dst = v;
                                        }
                                    }
                                    SvaEndpointFlow::Signal(id) => {
                                        if *id < self.signal_table.len() {
                                            let w = self
                                                .signal_widths
                                                .get(*id)
                                                .copied()
                                                .unwrap_or(32);
                                            let v =
                                                v.clone().resize_for_assign(w);
                                            self.signal_table[*id] = v;
                                            self.mark_dirty_id(*id);
                                        }
                                    }
                                    SvaEndpointFlow::Name(name) => {
                                        let name = name.clone();
                                        self.set_signal_value_by_name(&name, v.clone());
                                    }
                                }
                            }
                            work.push((target, next, false));
                        }
                    }
                    SvaEdge::Assign(items, t) => {
                        let items = items.clone();
                        let next = self.sva_run_match_items(&items, &env);
                        work.push((*t, next, empty));
                    }
                    SvaEdge::Sub(comp, t) => {
                        let n = match &**comp {
                            SvaCompound::And(..) | SvaCompound::Intersect(..) => 2,
                            SvaCompound::Until { .. } => 2,
                            _ => 1,
                        };
                        let mut sub = SvaSubRun {
                            at: (pc, ei),
                            target: *t,
                            runs: vec![SvaRun::with_env(env.clone()); n],
                            ever: [false, false],
                            env: env.clone(),
                            ever_env: [Vec::new(), Vec::new()],
                            ticks: 0,
                            repeated: Vec::new(),
                        };
                        let mut zero = Vec::new();
                        let (m, alive) = self.sva_sub_advance(nfa, &mut sub, empty, &mut zero);
                        for menv in zero {
                            work.push((*t, menv, true));
                        }
                        for menv in m {
                            work.push((*t, menv, false));
                        }
                        if alive {
                            subs.push(sub);
                        }
                    }
                }
            }
        }
        if !matched.is_empty() && first_match {
            run.pcs.clear();
            run.subs.clear();
            return (matched, false);
        }
        for c in carried {
            if !tick_pcs.contains(&c) {
                tick_pcs.push(c);
            }
        }
        run.pcs = tick_pcs;
        run.subs = subs;
        let alive = !run.pcs.is_empty() || !run.subs.is_empty();
        (matched, alive)
    }

    /// Advance one compound edge: the local variables of each match at this
    /// tick, and whether it is still alive.
    pub(super) fn sva_sub_advance(
        &mut self,
        nfa: &SvaNfa,
        sub: &mut SvaSubRun,
        track: bool,
        zero: &mut Vec<SvaEnv>,
    ) -> (Vec<SvaEnv>, bool) {
        // §16.13: a compound is stepped only at ticks of its own clock, and
        // everything inside it is on that clock.
        let mask = std::mem::replace(&mut self.sva_clk_mask, u64::MAX);
        let out = self.sva_sub_step(nfa, sub, track, zero);
        self.sva_clk_mask = mask;
        out
    }

    fn sva_sub_step(&mut self, nfa: &SvaNfa, sub: &mut SvaSubRun, track: bool, zero: &mut Vec<SvaEnv>) -> (Vec<SvaEnv>, bool) {
        let SvaEdge::Sub(comp, _) = &nfa.states[sub.at.0][sub.at.1] else {
            return (Vec::new(), false);
        };
        match &**comp {
            SvaCompound::Delay(min, max) => {
                let out = if sub.ticks >= *min {
                    vec![sub.env.clone()]
                } else {
                    Vec::new()
                };
                let alive = *max == u64::MAX || sub.ticks < *max;
                sub.ticks = sub.ticks.saturating_add(1);
                (out, alive)
            }
            SvaCompound::Repeat(unit, min, max) => {
                let mut out = Vec::new();
                if sub.ticks == 0 {
                    sub.ticks = 1;
                    if *min == 0 && track {
                        zero.push(sub.env.clone());
                    } else if *min == 0 {
                        out.push(sub.env.clone());
                    }
                    if *max > 0 {
                        sub.repeated.push((0, SvaRun::with_env(sub.env.clone())));
                    }
                }
                let mut keep = Vec::new();
                for (count, mut run) in std::mem::take(&mut sub.repeated) {
                    let (matches, alive) = self.sva_run_paths(unit, &mut run, false, track, zero);
                    if alive {
                        keep.push((count, run));
                    }
                    for env in matches {
                        let next = count.saturating_add(1);
                        if next >= *min {
                            out.push(env.clone());
                        }
                        if *max == u64::MAX || next < *max {
                            let next = if *max == u64::MAX {
                                next.min((*min).max(1))
                            } else {
                                next
                            };
                            keep.push((next, SvaRun::with_env(env)));
                        }
                    }
                }
                sub.repeated = keep;
                (out, !sub.repeated.is_empty())
            }
            SvaCompound::FirstMatch(inner) => {
                let (m, alive) = self.sva_run_paths(inner, &mut sub.runs[0], true, track, zero);
                if !zero.is_empty() {
                    // §16.9.8: the empty match ends before any that takes a
                    // tick, so it is the only first match.
                    (Vec::new(), false)
                } else if !m.is_empty() {
                    (m, false)
                } else {
                    (m, alive)
                }
            }
            SvaCompound::Throughout(e, inner) => {
                let mut env = std::mem::take(&mut sub.env);
                let holds = self.sva_eval_env(e, &mut env).is_true();
                sub.env = env;
                if !holds {
                    return (Vec::new(), false);
                }
                self.sva_run_paths(inner, &mut sub.runs[0], false, track, zero)
            }
            SvaCompound::And(n1, n2) => {
                let (mut z1, mut z2) = (Vec::new(), Vec::new());
                let (m1, a1) = self.sva_run_paths(n1, &mut sub.runs[0], false, track, &mut z1);
                let (m2, a2) = self.sva_run_paths(n2, &mut sub.runs[1], false, track, &mut z2);
                if let (Some(l), Some(r)) = (z1.first(), z2.first()) {
                    zero.push(Self::sva_merge_env(l, r, &sub.env));
                }
                for (i, hits) in [z1, z2].into_iter().enumerate() {
                    if let Some(e) = hits.into_iter().next() {
                        sub.ever[i] = true;
                        sub.ever_env[i] = e;
                    }
                }
                let mut out: Vec<SvaEnv> = Vec::new();
                if !m1.is_empty() && !m2.is_empty() {
                    out.push(Self::sva_merge_env(&m1[0], &m2[0], &sub.env));
                } else if !m1.is_empty() && sub.ever[1] {
                    out.push(Self::sva_merge_env(&m1[0], &sub.ever_env[1], &sub.env));
                } else if !m2.is_empty() && sub.ever[0] {
                    out.push(Self::sva_merge_env(&sub.ever_env[0], &m2[0], &sub.env));
                }
                if let Some(e) = m1.into_iter().next() {
                    sub.ever[0] = true;
                    sub.ever_env[0] = e;
                }
                if let Some(e) = m2.into_iter().next() {
                    sub.ever[1] = true;
                    sub.ever_env[1] = e;
                }
                let dead = (!a1 && !sub.ever[0]) || (!a2 && !sub.ever[1]) || (!a1 && !a2);
                (out, !dead)
            }
            SvaCompound::Intersect(n1, n2) => {
                let (mut z1, mut z2) = (Vec::new(), Vec::new());
                let (m1, a1) = self.sva_run_paths(n1, &mut sub.runs[0], false, track, &mut z1);
                let (m2, a2) = self.sva_run_paths(n2, &mut sub.runs[1], false, track, &mut z2);
                if let (Some(l), Some(r)) = (z1.first(), z2.first()) {
                    zero.push(Self::sva_merge_env(l, r, &sub.env));
                }
                let out = if !m1.is_empty() && !m2.is_empty() {
                    vec![Self::sva_merge_env(&m1[0], &m2[0], &sub.env)]
                } else {
                    Vec::new()
                };
                (out, a1 && a2)
            }
            SvaCompound::Until { left, right } => {
                // §16.12.12. The whole matches the tick `right` first
                // matches, provided `left` held at every earlier tick.
                // `sub.ever[0]` tracks whether `left` has held so far; on
                // the first tick (`ticks == 0`) there are no earlier ticks,
                // so `left` held vacuously. Both operands are re-armed each
                // tick so a single-cycle boolean operand is re-checked
                // fresh.
                let env = std::mem::take(&mut sub.env);
                let mut out: Vec<SvaEnv> = Vec::new();
                let on_first_tick = sub.ticks == 0;
                sub.ticks = sub.ticks.saturating_add(1);
                let left_held = sub.ever[0] || on_first_tick;
                let (m2, alive_r) = self.sva_run_advance(right, &mut sub.runs[1], false);
                if !m2.is_empty() {
                    if left_held {
                        for e in &m2 {
                            out.push(e.clone());
                        }
                    }
                    // The `until` matched (or was broken by `left`); either
                    // way this compound is done for this attempt.
                    return (out, false);
                }
                // `right` did not match this tick; `left` must hold here.
                let (m1, alive_l) = self.sva_run_advance(left, &mut sub.runs[0], false);
                let left_holds_here = !m1.is_empty() || alive_l;
                if left_holds_here {
                    // Left holds here: record it and re-arm both operands so
                    // they are re-checked afresh next tick.
                    sub.ever[0] = true;
                    sub.runs[0] = SvaRun::with_env(env.clone());
                    if !alive_r {
                        sub.runs[1] = SvaRun::with_env(env.clone());
                    }
                    // §16.10: the local variables last as long as the attempt.
                    sub.env = env;
                    return (out, true);
                }
                // `left` failed before `right` matched: the compound is
                // broken. The weak/strong distinction for whether this is a
                // hard failure is owned by the enclosing `SvaNode`'s strong
                // flag (§16.12.12); here the attempt simply produces no
                // match and dies.
                sub.ever[0] = false;
                (out, false)
            }
        }
    }

    /// §16.16.1: the clock a property node's evaluation starts on (an
    /// index into the site's clocks, 0 the leading one).
    fn sva_node_leading_clock(node: &SvaNode) -> u8 {
        match node {
            SvaNode::Seq(nfa, _) => nfa.clock_of(nfa.start),
            SvaNode::Not(inner) | SvaNode::Abort { body: inner, .. } => {
                Self::sva_node_leading_clock(inner)
            }
            SvaNode::Impl { ante, .. } | SvaNode::Followed { ante, .. } => {
                ante.clock_of(ante.start)
            }
            _ => 0,
        }
    }

    /// Whether a consequent attempt has begun stepping.
    fn sva_state_started(st: &SvaState) -> bool {
        match st {
            SvaState::Seq(run) => run.started,
            SvaState::Impl { ante, .. } | SvaState::Followed { ante, .. } => ante.started,
            SvaState::Not(inner) => Self::sva_state_started(inner),
            _ => true,
        }
    }

    /// Advance one attempt by one clock tick; `Some` when it is decided.
    pub(super) fn sva_advance(&mut self, node: &SvaNode, st: &mut SvaState) -> Option<SvaOutcome> {
        // §16.12.14: between ticks (`sva_abort_step`) only an asynchronous
        // abort condition is checked; sequences, delays and the strong
        // leaves advance at ticks only.
        let abort_step = self.sva_abort_step;
        match (node, st) {
            (SvaNode::Seq(nfa, _), SvaState::Seq(run)) => {
                if abort_step {
                    return None;
                }
                let (m, alive) = self.sva_run_advance(nfa, run, true);
                if !m.is_empty() {
                    Some(SvaOutcome::Pass)
                } else if !alive {
                    Some(SvaOutcome::Fail)
                } else {
                    None
                }
            }
            (SvaNode::Not(inner), SvaState::Not(ist)) => match self.sva_advance(inner, ist) {
                Some(SvaOutcome::Fail) => Some(SvaOutcome::Pass),
                Some(_) => Some(SvaOutcome::Fail),
                None => None,
            },
            (
                SvaNode::Impl {
                    ante,
                    overlap,
                    cons: cons_node,
                },
                SvaState::Impl {
                    ante: arun,
                    ante_alive,
                    nonvacuous,
                    cons,
                },
            ) => {
                // Every match of the antecedent starts one evaluation of the
                // consequent, with the local variables of that match.
                let mut fresh: Vec<SvaState> = Vec::new();
                if *ante_alive && !abort_step {
                    let (m, alive) = self.sva_run_advance_ex(ante, arun, false, true);
                    *ante_alive = alive;
                    if !m.is_empty() {
                        for env in &m {
                            fresh.push(Self::sva_new_state(cons_node, env));
                        }
                    }
                }
                // §16.14.8: a matching antecedent is not enough. At least
                // one consequent must succeed nonvacuously; remember that
                // success while other matches and consequents remain pending.
                let mut failed = false;
                let mut keep: Vec<(u32, SvaState)> = Vec::new();
                for (mut delay, mut cst) in cons.drain(..) {
                    // A consequent waiting for its first tick has not
                    // started: an abort step leaves it alone. §16.13.2:
                    // a nonoverlapped consequent starts at the nearest
                    // strictly future tick of its own leading clock.
                    if delay > 0
                        && !abort_step
                        && self.sva_clk_mask
                            & (1u64 << Self::sva_node_leading_clock(cons_node))
                            != 0
                    {
                        delay -= 1;
                    }
                    if delay > 0
                        || (!abort_step
                            && !Self::sva_state_started(&cst)
                            && self.sva_clk_mask
                                & (1u64 << Self::sva_node_leading_clock(cons_node))
                                == 0)
                    {
                        keep.push((delay, cst));
                        continue;
                    }
                    match self.sva_advance(cons_node, &mut cst) {
                        Some(SvaOutcome::Fail) => {
                            failed = true;
                            // §16.14.8: a nonvacuous consequent keeps the
                            // implication's attempt nonvacuous even when it
                            // fails (`a |-> b` with `a` matched is nonvacuous,
                            // and it decides the vacuity of an enclosing `or`).
                            if Self::sva_attempt_nonvacuous(cons_node, &cst) {
                                *nonvacuous = true;
                            }
                        }
                        Some(SvaOutcome::Pass) => *nonvacuous = true,
                        Some(SvaOutcome::Vacuous) => {}
                        None => keep.push((0, cst)),
                    }
                }
                for mut cst in fresh {
                    if *overlap
                        && self.sva_clk_mask
                            & (1u64 << Self::sva_node_leading_clock(cons_node))
                            == 0
                    {
                        // §16.13.2: the consequent's clock has not ticked
                        // at the antecedent's end point; it starts at
                        // that clock's next tick.
                        keep.push((0, cst));
                    } else if *overlap {
                        match self.sva_advance(cons_node, &mut cst) {
                            Some(SvaOutcome::Fail) => {
                                failed = true;
                                if Self::sva_attempt_nonvacuous(cons_node, &cst) {
                                    *nonvacuous = true;
                                }
                            }
                            Some(SvaOutcome::Pass) => *nonvacuous = true,
                            Some(SvaOutcome::Vacuous) => {}
                            None => keep.push((0, cst)),
                        }
                    } else {
                        keep.push((1, cst));
                    }
                }
                *cons = keep;
                if failed {
                    cons.clear();
                    *ante_alive = false;
                    return Some(SvaOutcome::Fail);
                }
                if !*ante_alive && cons.is_empty() {
                    Some(if *nonvacuous {
                        SvaOutcome::Pass
                    } else {
                        SvaOutcome::Vacuous
                    })
                } else {
                    None
                }
            }
            (
                SvaNode::Followed {
                    ante,
                    overlap,
                    cons: cons_node,
                },
                SvaState::Followed {
                    ante: arun,
                    ante_alive,
                    nonvacuous,
                    cons,
                },
            ) => {
                // Unlike implication, one successful match suffices. Failure of
                // one consequent must not discard other possible match points.
                let mut fresh = Vec::new();
                if *ante_alive && !abort_step {
                    let (matches, alive) = self.sva_run_advance_ex(ante, arun, false, true);
                    *ante_alive = alive;
                    for env in matches {
                        fresh.push(Self::sva_new_state(cons_node, &env));
                    }
                }
                // §16.12.9 / §16.14.8: a vacuous success decides the
                // attempt at this tick too. Check every evaluation at this
                // tick so a simultaneous nonvacuous success takes priority.
                let mut vacuous = false;
                let mut keep = Vec::new();
                for (mut delay, mut cst) in cons.drain(..) {
                    if !abort_step
                        && self.sva_clk_mask
                            & (1u64 << Self::sva_node_leading_clock(cons_node))
                            != 0
                    {
                        delay = delay.saturating_sub(1);
                    }
                    if delay > 0
                        || (!abort_step
                            && !Self::sva_state_started(&cst)
                            && self.sva_clk_mask
                                & (1u64 << Self::sva_node_leading_clock(cons_node))
                                == 0)
                    {
                        keep.push((delay, cst));
                        continue;
                    }
                    match self.sva_advance(cons_node, &mut cst) {
                        Some(SvaOutcome::Pass) => return Some(SvaOutcome::Pass),
                        Some(SvaOutcome::Vacuous) => vacuous = true,
                        Some(SvaOutcome::Fail) => {
                            // §16.14.8: a subsequent compound that resolves
                            // this `Followed` needs to know whether a failing
                            // consequent's attempt was nonvacuous.
                            if Self::sva_attempt_nonvacuous(cons_node, &cst) {
                                *nonvacuous = true;
                            }
                        }
                        None => keep.push((0, cst)),
                    }
                }
                for mut cst in fresh {
                    if *overlap
                        && self.sva_clk_mask
                            & (1u64 << Self::sva_node_leading_clock(cons_node))
                            == 0
                    {
                        // §16.13.2: the consequent's clock has not ticked
                        // at the antecedent's end point; it starts at
                        // that clock's next tick.
                        keep.push((0, cst));
                    } else if *overlap {
                        match self.sva_advance(cons_node, &mut cst) {
                            Some(SvaOutcome::Pass) => return Some(SvaOutcome::Pass),
                            Some(SvaOutcome::Vacuous) => vacuous = true,
                            Some(SvaOutcome::Fail) => {
                                if Self::sva_attempt_nonvacuous(cons_node, &cst) {
                                    *nonvacuous = true;
                                }
                            }
                            None => keep.push((0, cst)),
                        }
                    } else {
                        keep.push((1, cst));
                    }
                }
                *cons = keep;
                if vacuous {
                    Some(SvaOutcome::Vacuous)
                } else if !*ante_alive && cons.is_empty() {
                    Some(SvaOutcome::Fail)
                } else {
                    None
                }
            }
            (SvaNode::And(na, nb), SvaState::And { a, b, ra, rb }) => {
                if ra.is_none() {
                    *ra = self.sva_advance(na, a);
                }
                if rb.is_none() {
                    *rb = self.sva_advance(nb, b);
                }
                if *ra == Some(SvaOutcome::Fail) || *rb == Some(SvaOutcome::Fail) {
                    return Some(SvaOutcome::Fail);
                }
                match (*ra, *rb) {
                    (Some(x), Some(y)) => {
                        Some(if x == SvaOutcome::Vacuous && y == SvaOutcome::Vacuous {
                            SvaOutcome::Vacuous
                        } else {
                            SvaOutcome::Pass
                        })
                    }
                    _ => None,
                }
            }
            (SvaNode::Or(na, nb), SvaState::Or { a, b, ra, rb }) => {
                if ra.is_none() {
                    *ra = self.sva_advance(na, a);
                }
                if rb.is_none() {
                    *rb = self.sva_advance(nb, b);
                }
                // §16.12.6: `p or q` holds as soon as either operand holds,
                // whatever the other still owes. §16.14.8: it is nonvacuous if
                // either operand's attempt is, so once an operand holds and
                // either attempt has established nonvacuity, the `or` is a
                // nonvacuous success even while the other operand is pending
                // (say a strong obligation that may never resolve).
                let holds = |r: &Option<SvaOutcome>| {
                    matches!(r, Some(SvaOutcome::Pass | SvaOutcome::Vacuous))
                };
                if (holds(ra) || holds(rb))
                    && (Self::sva_op_nonvacuous(ra, na, a) || Self::sva_op_nonvacuous(rb, nb, b))
                {
                    return Some(SvaOutcome::Pass);
                }
                // Otherwise the `or` succeeds unless both operands fail, and
                // it is nonvacuous if either operand's attempt is nonvacuous
                // (a failing but nonvacuous operand still makes the `or`
                // nonvacuous when it succeeds). Do not decide on a vacuous
                // success while an operand is still pending: a later
                // nonvacuous result would change the vacuity.
                match (*ra, *rb) {
                    (Some(_), Some(_)) => {
                        let fails = *ra == Some(SvaOutcome::Fail) && *rb == Some(SvaOutcome::Fail);
                        let nonvacuous = Self::sva_op_nonvacuous(ra, na, a)
                            || Self::sva_op_nonvacuous(rb, nb, b);
                        Some(if fails {
                            SvaOutcome::Fail
                        } else if nonvacuous {
                            SvaOutcome::Pass
                        } else {
                            SvaOutcome::Vacuous
                        })
                    }
                    // `--sva-or-settle-early`: an operand that held vacuously
                    // settles the `or` at once beside one still pending,
                    // nonvacuous only if the pending operand's evaluation is
                    // already known to be.
                    (Some(SvaOutcome::Vacuous), None) if sva_or_settle_early() => {
                        Some(SvaOutcome::held(Self::sva_known_nonvacuous(nb, b)))
                    }
                    (None, Some(SvaOutcome::Vacuous)) if sva_or_settle_early() => {
                        Some(SvaOutcome::held(Self::sva_known_nonvacuous(na, a)))
                    }
                    _ => None,
                }
            }
            (SvaNode::Iff(na, nb), SvaState::And { a, b, ra, rb }) => {
                if ra.is_none() {
                    *ra = self.sva_advance(na, a);
                }
                if rb.is_none() {
                    *rb = self.sva_advance(nb, b);
                }
                let nonvacuous =
                    Self::sva_op_nonvacuous(ra, na, a) || Self::sva_op_nonvacuous(rb, nb, b);
                match (*ra, *rb) {
                    (Some(a), Some(b)) => {
                        Some(if (a == SvaOutcome::Fail) != (b == SvaOutcome::Fail) {
                            SvaOutcome::Fail
                        } else if !nonvacuous {
                            SvaOutcome::Vacuous
                        } else {
                            SvaOutcome::Pass
                        })
                    }
                    _ => None,
                }
            }
            // §16.12.8: `p implies q` evaluates both from this tick. A
            // failing `p` decides it as a vacuous success (§16.14.8 z);
            // otherwise `q` decides it, nonvacuous only when both are.
            (SvaNode::Implies(na, nb), SvaState::And { a, b, ra, rb }) => {
                if ra.is_none() {
                    *ra = self.sva_advance(na, a);
                }
                if *ra == Some(SvaOutcome::Fail) {
                    return Some(SvaOutcome::Vacuous);
                }
                if rb.is_none() {
                    *rb = self.sva_advance(nb, b);
                }
                match (*ra, *rb) {
                    (Some(_), Some(SvaOutcome::Fail)) => Some(SvaOutcome::Fail),
                    (Some(SvaOutcome::Pass), Some(SvaOutcome::Pass)) => Some(SvaOutcome::Pass),
                    (Some(_), Some(_)) => Some(SvaOutcome::Vacuous),
                    _ => None,
                }
            }
            (
                SvaNode::Until { left, right, .. },
                SvaState::Until {
                    env,
                    ticks,
                    nonvacuous,
                    closed,
                },
            ) => self.sva_advance_until(left, right, env, nonvacuous, ticks, closed),
            (SvaNode::Eventually(e), SvaState::Leaf(env)) => {
                if !abort_step && self.sva_eval_env(e, env).is_true() {
                    Some(SvaOutcome::Pass)
                } else {
                    None
                }
            }
            (SvaNode::Always(e), SvaState::Leaf(env)) => {
                if abort_step || self.sva_eval_env(e, env).is_true() {
                    None
                } else {
                    Some(SvaOutcome::Fail)
                }
            }
            // §16.13.2 `always p` / `s_eventually p` with `p`
            // multiclocked: an evaluation of `p` starts at every leading
            // tick. `always` fails when one fails and otherwise never
            // resolves; `s_eventually` holds when one holds.
            (
                SvaNode::AlwaysProp(inner),
                SvaState::PropRuns { env, runs },
            ) => {
                if abort_step {
                    return None;
                }
                if self.sva_clk_mask & 1 != 0 {
                    runs.push(Self::sva_new_state(inner, env));
                }
                let mut keep = Vec::new();
                for mut st in runs.drain(..) {
                    match self.sva_advance(inner, &mut st) {
                        Some(SvaOutcome::Fail) => return Some(SvaOutcome::Fail),
                        Some(_) => {}
                        None => keep.push(st),
                    }
                }
                *runs = keep;
                None
            }
            (
                SvaNode::EventuallyProp(inner),
                SvaState::PropRuns { env, runs },
            ) => {
                if abort_step {
                    return None;
                }
                if self.sva_clk_mask & 1 != 0 {
                    runs.push(Self::sva_new_state(inner, env));
                }
                let mut keep = Vec::new();
                for mut st in runs.drain(..) {
                    match self.sva_advance(inner, &mut st) {
                        Some(SvaOutcome::Pass) => return Some(SvaOutcome::Pass),
                        Some(_) => {}
                        None => keep.push(st),
                    }
                }
                *runs = keep;
                None
            }
            // §16.12.14: the condition's sampled value, at a tick or (for
            // `accept_on` / `reject_on`) in a time step between ticks,
            // settles the evaluation without advancing the body in that
            // time step: an abort takes precedence over the body's result,
            // and an outer abort over an inner one (lexical order). An
            // inner abort that settled the body earlier ended its
            // evaluation, so a later outer condition no longer applies. An
            // accept is a vacuous success (§16.14.8 ab-ae).
            //
            // Annex F.5.3.1: an abort in time step i settles the evaluation
            // on the steps before i, continued as if every Boolean held
            // (accept) or none did (reject). At the first tick nothing
            // precedes it, so the operand decides structurally: an implication
            // holds when nothing matches its antecedent, so `reject_on (rst)
            // req |=> ack` is not rejected at the tick it starts in while
            // `rst` holds; the attempt goes on (vacuous when `req` is 0).
            (
                SvaNode::Abort {
                    cond,
                    accept,
                    sync,
                    body,
                },
                SvaState::Abort {
                    body: bst,
                    env,
                    started,
                    aborted,
                },
            ) => {
                let first = !*started;
                *started |= !abort_step;
                if !(abort_step && *sync)
                    && (!first
                        || if *accept {
                            Self::sva_holds_on(body, true)
                        } else {
                            !Self::sva_holds_on(body, false)
                        })
                    && self.sva_eval_env(cond, env).is_true()
                {
                    *aborted = true;
                    return Some(if *accept {
                        SvaOutcome::Vacuous
                    } else {
                        SvaOutcome::Fail
                    });
                }
                self.sva_advance(body, bst)
            }
            _ => Some(SvaOutcome::Vacuous),
        }
    }

    /// Annex F.5.3.1: whether a fresh evaluation of `node` holds on a word
    /// whose every letter satisfies every Boolean (`top`) or none (`!top`).
    /// A sequence matches only on the first; an implication holds on the
    /// second because its antecedent cannot match.
    pub(super) fn sva_holds_on(node: &SvaNode, top: bool) -> bool {
        match node {
            SvaNode::Seq(..) | SvaNode::Eventually(_) | SvaNode::Always(_) => top,
            SvaNode::AlwaysProp(inner) | SvaNode::EventuallyProp(inner) => {
                Self::sva_holds_on(inner, top)
            }
            SvaNode::Impl { cons, .. } | SvaNode::Followed { cons, .. } => {
                let follows = matches!(node, SvaNode::Followed { .. });
                if top {
                    Self::sva_holds_on(cons, true)
                } else {
                    !follows
                }
            }
            SvaNode::Not(inner) => !Self::sva_holds_on(inner, !top),
            SvaNode::And(a, b) => Self::sva_holds_on(a, top) && Self::sva_holds_on(b, top),
            SvaNode::Or(a, b) => Self::sva_holds_on(a, top) || Self::sva_holds_on(b, top),
            SvaNode::Iff(a, b) => Self::sva_holds_on(a, top) == Self::sva_holds_on(b, top),
            SvaNode::Implies(a, b) => !Self::sva_holds_on(a, top) || Self::sva_holds_on(b, top),
            SvaNode::Until {
                left,
                right,
                strong,
            } => Self::sva_holds_on(right, top) || (!*strong && Self::sva_holds_on(left, top)),
            // An accept holds on either word exactly when its operand does,
            // and so does a reject: `reject_on(b) p` is `not accept_on(b)
            // not p`, whose `not` turns the word into the other one.
            SvaNode::Abort { body, .. } => Self::sva_holds_on(body, top),
        }
    }

    /// §16.12.14: in a time step without a tick of site `i`, check the
    /// asynchronous abort conditions of its attempts with sampled values
    /// (`accept_on` and `reject_on` are evaluated at the granularity of the
    /// time step). Only evaluations that have started are checked: a
    /// nonoverlapped consequent waiting for its first tick has not. An
    /// attempt an abort settles is reported at the next tick, with that
    /// tick's results, or at the end of simulation.
    fn sva_abort_step_site(&mut self, i: usize) {
        let node = self.sva_sites[i].node.clone();
        let sampled_ids = std::mem::take(&mut self.sva_sites[i].sampled_ids);
        let sampled_names = std::mem::take(&mut self.sva_sites[i].sampled_names);
        let mut attempts = std::mem::take(&mut self.sva_sites[i].attempts);
        let metas = self.sva_take_meta(i, attempts.len());
        let prev_active = self.active_sva_site.replace(i);
        let prev_scope = self.activation_scope.borrow().clone();
        *self.activation_scope.borrow_mut() = Some(self.sva_sites[i].scope.clone());
        let saved = self.install_preponed(&sampled_ids);
        let saved_names = self.install_preponed_names(&sampled_names);
        self.sva_abort_step = true;
        let mut settled = Vec::new();
        let mut settled_meta = Vec::new();
        let mut live_meta = Vec::with_capacity(metas.len());
        let mut k = 0;
        attempts.retain_mut(|st| {
            let meta = metas[k].clone();
            k += 1;
            match self.sva_advance(&node, st) {
                Some(r) => {
                    settled.push(r);
                    settled_meta.push(meta);
                    false
                }
                None => {
                    live_meta.push(meta);
                    true
                }
            }
        });
        self.sva_abort_step = false;
        self.restore_preponed_names(saved_names);
        self.restore_preponed(saved);
        self.sva_sites[i].attempts = attempts;
        self.sva_sites[i].attempt_meta = live_meta;
        // The metas of the attempts already settled, in step with them.
        let n_settled = self.sva_sites[i].settled.len();
        let now = self.time;
        self.sva_sites[i].settled_meta.resize(
            n_settled,
            SvaAttemptMeta {
                start_time: now,
                clock_steps: 0,
                locals: None,
            },
        );
        self.sva_sites[i].settled.extend(settled);
        self.sva_sites[i].settled_meta.extend(settled_meta);
        self.sva_sites[i].sampled_ids = sampled_ids;
        self.sva_sites[i].sampled_names = sampled_names;
        self.active_sva_site = prev_active;
        *self.activation_scope.borrow_mut() = prev_scope;
    }

    /// The cell a clock event compares at each pass: a one-bit signal
    /// (`SVA_SIG_MARKER`), or a one-bit packed struct member that would
    /// otherwise be read by name at every pass (§7.2.1).
    fn sva_clock_cell(
        &self,
        expr: &Expression,
        signal: Option<&str>,
    ) -> (Option<usize>, Option<u32>) {
        match &expr.kind {
            ExprKind::SystemCall(call) if call.name == SVA_SIG_MARKER && call.args.len() == 1 => (
                Self::sva_signal_marker_id(&call.args)
                    .filter(|&id| self.signal_widths.get(id) == Some(&1) && !self.signal_real[id]),
                None,
            ),
            ExprKind::Ident(_) => match signal.and_then(|n| self.packed_member_bit_cell(n)) {
                Some((id, bit)) => (Some(id), Some(bit)),
                None => (None, None),
            },
            _ => (None, None),
        }
    }

    /// A clock event on a clock cell whose bit is the one it saw last can
    /// have no edge and no change (#1654).
    fn sva_clock_cell_unmoved(&self, event: &SvaClockEvent) -> bool {
        event.scalar_clock_id.is_some_and(|id| {
            let bit = event.scalar_clock_bit.unwrap_or(0) as usize;
            self.signal_table[id].get_bit_code(bit) == event.previous.get_bit_code(0)
        })
    }

    fn sva_event_value(&mut self, event: &SvaClockEvent) -> Value {
        if let Some(id) = event.scalar_clock_id {
            return match event.scalar_clock_bit {
                None => self.sva_signal_value(id),
                Some(bit) => self.signal_table[id].range_select(bit as usize, bit as usize),
            };
        }
        match &event.signal {
            Some(name) => self
                .get_signal_value_by_name(name)
                .unwrap_or_else(|| Value::all_x(1)),
            None => self.eval_expr(&event.event.expr),
        }
    }

    /// §9.4.2: edge controls inspect the LSB; an unqualified expression
    /// event notices any value change, including changes above bit zero.
    pub(super) fn sva_events_fired(&mut self, events: &mut [SvaClockEvent]) -> bool {
        let mut fired = false;
        for event in events {
            if self.sva_clock_cell_unmoved(event) {
                continue;
            }
            let current = self.sva_event_value(event);
            let bit = |v: &Value| match v.get_bit(0) {
                LogicBit::Zero => 0,
                LogicBit::One => 1,
                LogicBit::X => 2,
                LogicBit::Z => 3,
            };
            let previous = bit(&event.previous);
            let now = bit(&current);
            let changed = match event.event.edge {
                Some(Edge::Posedge) => (previous == 0 && now != 0) || (previous >= 2 && now == 1),
                Some(Edge::Negedge) => (previous == 1 && now != 1) || (previous >= 2 && now == 0),
                Some(Edge::Edge) => previous != now && (previous < 2 || now < 2),
                None => current != event.previous,
            };
            event.previous = current;
            if changed
                && event
                    .event
                    .iff
                    .as_ref()
                    .is_none_or(|g| self.eval_expr(g).is_true())
            {
                fired = true;
            }
        }
        fired
    }

    /// Does `e` hold a clocking event inside its body (§16.13)?
    pub(super) fn sva_has_inner_clock(e: &Expression) -> bool {
        let mut hit = false;
        Self::walk_operands(e, &mut |x| {
            if matches!(x.kind, ExprKind::SvaClocked(_)) {
                hit = true;
            }
        });
        hit
    }

    /// §16.13: `e` is a sequence or property whose inner clocking events
    /// the multiclock evaluation models: a clock change at a `##1`/`##0`
    /// concatenation (§16.13.1), a clocked subproperty of `and`/`or`/
    /// `iff`/`implies`/`until`, of an implication or followed-by
    /// consequent, of `not`, `always` or `s_eventually`, and a clocked
    /// operand of a sequence `intersect` (§16.13.2). An inner clock
    /// anywhere else (a repetition, `throughout`, a match item, a
    /// boolean operand) keeps the leading clock.
    pub(super) fn sva_multiclock_shape(e: &Expression) -> bool {
        use crate::ast::expr::{BinaryOp, UnaryOp};
        match &e.kind {
            ExprKind::Paren(x) => Self::sva_multiclock_shape(x),
            ExprKind::SvaClocked(bx) => Self::sva_multiclock_shape(&bx.body),
            ExprKind::Binary {
                op: BinaryOp::SvaDisableIff,
                left,
                right,
            } => !Self::sva_has_inner_clock(left) && Self::sva_multiclock_shape(right),
            ExprKind::Binary { op, left, right }
                if matches!(
                    op,
                    BinaryOp::SeqAnd
                        | BinaryOp::SvaAnd
                        | BinaryOp::SeqOr
                        | BinaryOp::Intersect
                        | BinaryOp::Iff
                        | BinaryOp::OrMinusArrow
                        | BinaryOp::OrFatArrow
                        | BinaryOp::Until
                        | BinaryOp::SUntil
                ) =>
            {
                Self::sva_multiclock_shape(left) && Self::sva_multiclock_shape(right)
            }
            ExprKind::Binary {
                op: BinaryOp::HashHash,
                left,
                right,
            } => {
                let mut r = &**right;
                while let ExprKind::Paren(x) = &r.kind {
                    r = x;
                }
                match &r.kind {
                    ExprKind::SvaClocked(bx_sva_clocked9) => {let body = &bx_sva_clocked9.body;
                        Self::sva_const_delay(left).is_some_and(|d| d <= 1)
                            && Self::sva_multiclock_shape(body)
                    }
                    _ => !Self::sva_has_inner_clock(left) && Self::sva_multiclock_shape(r),
                }
            }
            ExprKind::Unary { op, operand }
                if matches!(op, UnaryOp::SAlways | UnaryOp::SEventually)
                    || (matches!(op, UnaryOp::LogNot) && Self::sva_is_temporal(operand)) =>
            {
                Self::sva_multiclock_shape(operand)
            }
            ExprKind::SystemCall(bx)
                if matches!(
                    bx.name.as_str(),
                    "$sva_not" | "$sva_strong" | "$sva_weak"
                ) && bx.args.len() == 1 =>
            {
                Self::sva_multiclock_shape(&bx.args[0])
            }
            ExprKind::SystemCall(bx)
                if matches!(
                    bx.name.as_str(),
                    "$sva_implies" | "$sva_follow_overlap" | "$sva_follow_nonoverlap"
                ) && bx.args.len() == 2 =>
            {
                Self::sva_multiclock_shape(&bx.args[0])
                    && Self::sva_multiclock_shape(&bx.args[1])
            }
            ExprKind::SystemCall(bx)
                if Self::sva_abort_marker(&bx.name) && bx.args.len() == 2 =>
            {
                !Self::sva_has_inner_clock(&bx.args[0])
                    && Self::sva_multiclock_shape(&bx.args[1])
            }
            ExprKind::SystemCall(bx) if bx.name == "$sva_locals" && !bx.args.is_empty() => {
                bx.args[..bx.args.len() - 1]
                    .iter()
                    .all(|a| !Self::sva_has_inner_clock(a))
                    && Self::sva_multiclock_shape(bx.args.last().unwrap())
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                !Self::sva_has_inner_clock(condition)
                    && Self::sva_multiclock_shape(then_expr)
                    && Self::sva_multiclock_shape(else_expr)
            }
            _ => !Self::sva_has_inner_clock(e),
        }
    }

    /// The value of a plain decimal delay literal (`##1`).
    fn sva_const_delay(e: &Expression) -> Option<u64> {
        match &e.kind {
            ExprKind::Paren(x) => Self::sva_const_delay(x),
            ExprKind::Number(bx_number1)
                if matches!(&**bx_number1, crate::ast::expr::NumberLiteral::Integer { size: None, .. }) =>
            {let crate::ast::expr::NumberLiteral::Integer {  size: None, value, ..  } = &**bx_number1 else { unreachable!() };
                value.parse().ok()
            }
            _ => None,
        }
    }

    /// Replace every clocking event inside `e` with its operand: the
    /// operand then runs on the leading clock.
    pub(super) fn sva_strip_inner_clocks(e: &mut Expression) {
        if let ExprKind::SvaClocked(bx_sva_clocked10) = &mut e.kind {let body = &mut bx_sva_clocked10.body;
            let mut inner = std::mem::replace(
                &mut **body,
                Expression::new(ExprKind::Null, e.span),
            );
            Self::sva_strip_inner_clocks(&mut inner);
            *e = inner;
            return;
        }
        match &mut e.kind {
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                Self::sva_strip_inner_clocks(x)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::sva_strip_inner_clocks(left);
                Self::sva_strip_inner_clocks(right);
            }
            ExprKind::SystemCall(bx_system_call17) => {let args = &mut bx_system_call17.args;
                args.iter_mut().for_each(Self::sva_strip_inner_clocks)
             },
            ExprKind::Call(bx_call3) => {let args = &mut bx_call3.args;
                args.iter_mut().for_each(Self::sva_strip_inner_clocks)
             }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::sva_strip_inner_clocks(condition);
                Self::sva_strip_inner_clocks(then_expr);
                Self::sva_strip_inner_clocks(else_expr);
            }
            _ => {}
        }
    }

    /// §16.13, §14.13: resolve the names of a clock event. A clocking block
    /// (`@(cb)`) stands for its clocking event, and a clocking input
    /// (`@(posedge cb.a)`) for its sample, which changes when the block
    /// samples and not with the net.
    fn sva_resolve_clock(&mut self, event: &mut EventExpr) {
        if !self.clocking_meta.is_empty() {
            if event.edge.is_none()
                && let Some(segs) = Self::flatten_member_path(&event.expr)
                && let Some(cb) =
                    self.resolve_clocking_key(&segs.iter().map(String::as_str).collect::<Vec<_>>())
                && let Some((clk, _)) = self.clocking_meta.get(&cb)
            {
                event.edge = match self.clocking_edge.get(&cb) {
                    Some(EdgeKind::Negedge) => Some(Edge::Negedge),
                    Some(EdgeKind::LsbEdge) => Some(Edge::Edge),
                    Some(EdgeKind::AnyEdge) => None,
                    _ => Some(Edge::Posedge),
                };
                event.expr = Self::flat_name_ident(clk.clone(), event.expr.span);
            }
            self.sva_sample_clockvars(&mut event.expr);
            if let Some(guard) = &mut event.iff {
                self.sva_sample_clockvars(guard);
            }
        }
        self.sva_resolve_signals(&mut event.expr);
        if let Some(guard) = &mut event.iff {
            self.sva_resolve_signals(guard);
        }
    }

    /// Does one of a site's clocks read a clocking input's sample?
    fn sva_by_sample<'e>(&self, clocks: impl Iterator<Item = &'e SvaClockEvent>) -> bool {
        let mut sampled = false;
        for clock in clocks {
            Self::walk_operands(&clock.event.expr, &mut |x| {
                sampled |= match &x.kind {
                    ExprKind::SystemCall(c) if c.name == SVA_SIG_MARKER => {
                        Self::sva_signal_marker_id(&c.args)
                            .is_some_and(|id| self.name_for_id(id).starts_with(CB_SAMPLE_PREFIX))
                    }
                    ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                        self.clocking_input_path(x).is_some()
                    }
                    _ => false,
                }
            });
        }
        sampled
    }

    /// The hidden sample a whole clocking input path (`cb.a`, `i.cb.a`)
    /// reads, or for a member of a packed structure input or an element of an
    /// array input the name of the sample it is part of.
    fn clocking_input_path(&self, e: &Expression) -> Option<(String, bool)> {
        let segs = Self::flatten_member_path(e).or_else(|| Self::clocking_term_segs(e))?;
        let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
        if let Some((cb, k)) = self.clocking_member_split(&segs) {
            return Some((Self::clocking_mirror_name(&self.module, &cb, segs[k]), false));
        }
        let (leaf, owner) = segs.split_last()?;
        let cb = self.resolve_clocking_key(owner)?;
        let sample = Self::clocking_mirror_name(&self.module, &cb, leaf);
        if self.signal_name_to_id.contains_key(sample.as_str()) {
            return Some((sample, true));
        }
        self.clocking_array_leaves
            .contains(*leaf)
            .then_some((sample, false))
    }

    /// §16.5.1, §25.9: the interface selected by a variable can change
    /// during the Active region. Sample the member through the binding at
    /// slot entry, and keep any part-select on the sampled value.
    fn sva_sample_virtual_members(&self, expr: &mut Expression) {
        match &mut expr.kind {
            ExprKind::Ident(h) if h.path.len() == 2 && h.root.is_none()
                && !h.path[1].scoped && h.path[0].selects.is_empty()
                && self.module.var_decl_types.get(&h.path[0].name.name)
                    .is_some_and(|ty| self.is_virtual_iface_type(ty)) =>
            {
                let key = format!("@sample_vif:{}:{}", h.path[0].name.name, h.path[1].name.name);
                let mut base = Self::flat_name_ident(key, expr.span);
                for index in &h.path[1].selects {
                    base = Expression::new(ExprKind::Index {
                        expr: Box::new(base), index: Box::new(index.clone()),
                    }, expr.span);
                }
                *expr = base;
            }
            ExprKind::Binary { op, left, right } => {
                // A disable guard uses live values.
                if !matches!(op, crate::ast::expr::BinaryOp::SvaDisableIff) {
                    self.sva_sample_virtual_members(left);
                }
                self.sva_sample_virtual_members(right);
            }
            ExprKind::RangeSelect(r) => self.sva_sample_virtual_members(&mut r.expr),
            ExprKind::Index { expr, .. } | ExprKind::Paren(expr)
            | ExprKind::Unary { operand: expr, .. } => self.sva_sample_virtual_members(expr),
            ExprKind::Conditional { condition, then_expr, else_expr } => {
                self.sva_sample_virtual_members(condition);
                self.sva_sample_virtual_members(then_expr);
                self.sva_sample_virtual_members(else_expr);
            }
            _ => {}
        }
    }

    /// §14.3, §16.5.1: on the same clock a #1step input and its net
    /// share a Preponed sample. Reading the clockvar mirror in Preponed
    /// would instead return the previous edge. Other clocks keep the
    /// block's own sample, even when their edges happen to coincide.
    fn sva_same_clock_inputs(&self, e: &mut Expression, event: &EventExpr) {
        match &mut e.kind {
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                let Some(path) =
                    Self::flatten_member_path(e).or_else(|| Self::clocking_term_segs(e))
                else {
                    return;
                };
                let segs: Vec<_> = path.iter().map(String::as_str).collect();
                let Some((leaf, owner)) = segs.split_last() else {
                    return;
                };
                if owner.is_empty() {
                    return;
                }
                let Some(cb) = self.resolve_clocking_key(owner) else {
                    return;
                };
                let Some((clk, signals)) = self.clocking_meta.get(&cb) else {
                    return;
                };
                let edge = match self.clocking_edge.get(&cb) {
                    Some(EdgeKind::Negedge) => Some(Edge::Negedge),
                    Some(EdgeKind::LsbEdge) => Some(Edge::Edge),
                    Some(EdgeKind::AnyEdge) => None,
                    _ => Some(Edge::Posedge),
                };
                if event.edge != edge
                    || Self::flatten_member_path(&event.expr)
                        .is_none_or(|parts| parts.join(".") != *clk)
                {
                    return;
                }
                let Some((_, net)) = self.try_clocking_signal_read_with_net(&segs) else {
                    return;
                };
                let Some(index) = signals.iter().position(|(n, input)| *input && n == &net) else {
                    return;
                };
                let vis = self
                    .clocking_vis
                    .get(&cb)
                    .and_then(|v| v.get(index))
                    .map_or(*leaf, String::as_str);
                let skew = self
                    .clocking_sig_in_skew
                    .get(&cb)
                    .and_then(|m| m.get(vis))
                    .or_else(|| self.clocking_in_skew.get(&cb));
                if skew.is_none_or(|s| *s == CB_SKEW_1STEP) {
                    *e = Self::flat_name_ident(net, e.span);
                }
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => {
                self.sva_same_clock_inputs(x, event)
            }
            ExprKind::Binary { left, right, .. } => {
                self.sva_same_clock_inputs(left, event);
                self.sva_same_clock_inputs(right, event);
            }
            _ => {}
        }
    }

    /// Replace each clocking input `e` reads whole by its hidden sample. A
    /// select or a member of one stays as written: it is read from the
    /// block's last samples.
    fn sva_sample_clockvars(&self, e: &mut Expression) {
        match &mut e.kind {
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) => {
                if let Some((sample, true)) = self.clocking_input_path(e) {
                    *e = Self::flat_name_ident(sample, e.span);
                }
            }
            ExprKind::Paren(x) | ExprKind::Unary { operand: x, .. } => self.sva_sample_clockvars(x),
            ExprKind::Binary { left, right, .. } => {
                self.sva_sample_clockvars(left);
                self.sva_sample_clockvars(right);
            }
            _ => {}
        }
    }

    /// The clock events of a site, each with the value it is compared with
    /// at the next edge.
    pub(super) fn sva_clock_events(
        &mut self,
        events: Vec<EventExpr>,
        procedural: bool,
        at_tick: bool,
    ) -> Vec<SvaClockEvent> {
        let mut clock_events = Vec::with_capacity(events.len());
        for mut event in events {
            self.sva_fold_scopes(&mut event.expr);
            self.sva_resolve_clock(&mut event);
            let signal = match &event.expr.kind {
                ExprKind::Ident(h)
                    if h.path.iter().all(|p| p.selects.is_empty())
                        && self.clocking_input_path(&event.expr).is_none() =>
                {
                    Some(self.resolve_hier_name(h).into_owned())
                }
                _ => None,
            };
            let (scalar_clock_id, scalar_clock_bit) =
                self.sva_clock_cell(&event.expr, signal.as_deref());
            let mut clock_event = SvaClockEvent {
                event,
                signal,
                previous: Value::all_x(1),
                scalar_clock_id,
                scalar_clock_bit,
            };
            clock_event.previous = self.sva_event_value(&clock_event);
            // A watched clock had its event in this time step only if it
            // moved since the step began, whatever woke the procedure (a
            // `go` that rises while `clk` is high is no tick of `clk`).
            let slot_start = if procedural {
                self.sva_clock_slot_start(&clock_event.event.expr)
            } else {
                None
            };
            if let Some(bit) = slot_start {
                clock_event.previous.set_bit(0, bit);
            } else if at_tick {
                let bit = clock_event.previous.get_bit(0);
                let opposite = match (clock_event.event.edge, bit) {
                    (Some(Edge::Posedge), LogicBit::One) => Some(LogicBit::Zero),
                    (Some(Edge::Negedge), LogicBit::Zero) => Some(LogicBit::One),
                    (None | Some(Edge::Edge), LogicBit::Zero) => Some(LogicBit::One),
                    (None | Some(Edge::Edge), LogicBit::One) => Some(LogicBit::Zero),
                    _ => None,
                };
                if let Some(bit) = opposite {
                    clock_event.previous.set_bit(0, bit);
                }
            }
            clock_events.push(clock_event);
        }
        clock_events
    }

    /// LRM §16.5: register the clocked site of a concurrent assertion
    /// statement on its first execution: expand named sequences and
    /// properties, bind its local variables (§16.10) and, for a procedural
    /// assertion, the automatic variables it captures (§16.14.6.1), and
    /// compile the property.
    pub(super) fn register_sva_site(
        &mut self,
        a: &crate::ast::stmt::AssertionStatement,
        events: Vec<EventExpr>,
        body: Expression,
        label: Option<&str>,
        // §16.10: for an end-point site, the actuals a match's values
        // flow out into; they take the site's first local slots, bound
        // by name ahead of the body's own local declarations.
        pre_locals: &[(String, (u32, bool))],
    ) {
        use crate::ast::stmt::AssertionKind;
        let span_key = a.span.start;
        let kind: u8 = match a.kind {
            AssertionKind::Assert => 0,
            AssertionKind::Assume => 1,
            AssertionKind::Cover => 2,
        };
        // Named sequence / property instances INSIDE the body (`a |=> s`)
        // expand here, once.
        let mut body_expanded = self.sva_expand_named(&body, 0);
        self.sva_sample_virtual_members(&mut body_expanded);
        if !self.clocking_meta.is_empty() && let [event] = events.as_slice() {
            self.sva_same_clock_inputs(&mut body_expanded, event);
        }
        self.sva_fold_scopes(&mut body_expanded);
        // §16.9.11 / §16.13.5: the end-point sites of the sequence
        // instances whose `triggered` or `matched` the body reads are
        // registered first, so a match ending at this site's tick is
        // seen at it; each application becomes a marker naming its site.
        let mut seq_reads = Vec::new();
        if !self.module.property_decls.is_empty() {
            let mut flow_types = HashMap::default();
            self.sva_local_decl_types(&body_expanded, &mut flow_types);
            self.sva_transform_seq_methods(
                &mut body_expanded,
                &events,
                &mut seq_reads,
                &flow_types,
            );
            // An action block's reads are no part of the property, but the
            // sequence is tracked from the first tick for them too.
            let mut action_refs = Vec::new();
            for action in [&a.action, &a.else_action].into_iter().flatten() {
                self.seq_method_refs_stmt(action, &mut action_refs);
            }
            for head in action_refs {
                if let Some(spec) =
                    self.seq_endpoint_spec(&head, Some(&events), &HashMap::default())
                {
                    self.ensure_seq_endpoint_spec(spec);
                }
            }
        }
        let mut lv_init: Vec<Value> = Vec::new();
        let mut pre_names: HashMap<String, usize> = HashMap::default();
        let mut pre_types: Vec<(u32, bool, bool)> = Vec::new();
        for (name, (w, signed)) in pre_locals {
            pre_names.insert(name.clone(), lv_init.len());
            let mut v = Value::new(*w);
            v.is_signed = *signed;
            lv_init.push(v);
            pre_types.push((*w, *signed, false));
        }
        let mut lv_types = pre_types;
        self.sva_bind_locals_in(
            &mut body_expanded,
            &pre_names,
            &mut lv_init,
            &mut lv_types,
        );
        let procedural = a.procedural;
        let mut captured: Vec<(usize, String)> = Vec::new();
        if procedural {
            self.sva_capture_proc_locals(
                &mut body_expanded,
                &mut captured,
                &mut lv_init,
                &mut lv_types,
                false,
            );
            self.sva_capture_action_locals(
                [a.action.as_deref(), a.else_action.as_deref()],
                &mut captured,
                &mut lv_init,
                &mut lv_types,
            );
        }
        // LRM §16.5.1: collect the ids of every signal referenced in the
        // property body so their Preponed (slot-entry) values can be sampled
        // when the assertion fires using the sampled-value overlay.
        let mut sampled_ids = Vec::new();
        self.collect_sva_signal_ids(&body_expanded, &mut sampled_ids);
        // §16.5.1: an element of an unpacked array is sampled too. A select
        // with constant indices names its cell now; one whose indices read
        // signals names it again in each Preponed region, from their sampled
        // values (`sva_sel_cells`), so only the cells read are copied, never
        // a whole memory. An index the Preponed region cannot evaluate (a
        // local variable, a sampled-value function, a call) samples every
        // cell of its array.
        let mut sels = Vec::new();
        self.collect_sva_sels(&body_expanded, &mut sels);
        // §16.9.3 / §16.5.1: `$sampled(e)` in an action block reads the
        // Preponed (slot-entry) value of `e`, whether or not the property
        // reads `e`. Collect the operands of the action blocks' `$sampled`
        // calls (their signal ids AND their unpacked-array selects) with the
        // body's sampled signals BEFORE `fixed` is recorded, so the scalar
        // operands fall in the retained `[0, fixed)` region and the array
        // selects flow through the sels pipeline below (issue #509):
        // `sva_sel_cells` truncates `sampled_ids` to `fixed` and only re-adds
        // the variable selects' own cells, so anything collected afterwards is
        // silently dropped on the first Preponed refresh. An unpacked-array
        // element bypasses collect_sva_signal_ids entirely (its base is not a
        // signal), so its cells must arrive through the sels pipeline too.
        for action in [&a.action, &a.else_action].into_iter().flatten() {
            self.sva_collect_action_sampled(action, &mut sampled_ids, &mut sels);
        }
        let mut sampled_names = Vec::new();
        let mut var_sels = Vec::new();
        for mut e in sels {
            if matches!(e.kind, ExprKind::Ident(_)) {
                self.sva_all_cells_with_names(&e, &mut sampled_ids, &mut sampled_names);
                continue;
            }
            match Self::sva_sel_kind(&e) {
                Some(true) => {
                    self.sva_cells_with_names(&e, &mut sampled_ids, &mut sampled_names);
                }
                Some(false) => {
                    self.sva_resolve_signals(&mut e);
                    let dims = Self::sva_elem(&e).and_then(|(h, _)| {
                        let n = self.resolve_hier_name(h);
                        self.array_first_id.get(n.as_ref()).copied()
                    });
                    var_sels.push((e, dims));
                }
                None => self.sva_all_cells_with_names(&e, &mut sampled_ids, &mut sampled_names),
            }
        }
        for action in [&a.action, &a.else_action].into_iter().flatten() {
            let mut args = Vec::new();
            Self::collect_procedural_sampled(action, "", &mut args);
            for (e, _) in &args {
                self.sampled_static_names(e, &mut sampled_names);
            }
        }
        self.sampled_static_names(&body_expanded, &mut sampled_names);
        if procedural {
            // §16.14.6.1: static process-block locals the body reads are
            // sampled in the Preponed region, by name.
            self.block_static_names(&body_expanded, &mut sampled_names);
        }
        sampled_ids.sort_unstable();
        sampled_ids.dedup();
        sampled_names.sort_unstable();
        sampled_names.dedup();
        let fixed = sampled_ids.len();
        let fixed_names = sampled_names.len();
        for (e, _) in &var_sels {
            self.sva_cells_with_names(e, &mut sampled_ids, &mut sampled_names);
        }
        // A site registered mid-slot (a procedural assertion, while its
        // procedure runs in the Active region) has no slot-entry samples yet:
        // take the values now, before this slot's nonblocking updates. In
        // time slot 0 (where the declarative sites register, after the time-0
        // settle has run the continuous assignments) a slot-entry value is
        // the default sampled value (§16.5.1).
        for &id in &sampled_ids {
            if !self.sva_preponed.contains_key(&id) {
                if let Some(v) = self.slot0_default(id).or_else(|| self.sva_cell_value(id)) {
                    self.sva_preponed.insert(id, v);
                }
            }
        }
        for name in &sampled_names {
            if !self.sva_preponed_names.contains_key(name.as_str()) {
                // §16.14.6.1: a static block local's first-cycle sample is
                // its declaration value; the cell may already hold a value
                // the running procedure assigned in this slot.
                let v = self
                    .sva_static_init_values
                    .get(name.as_str())
                    .cloned()
                    .or_else(|| self.sampled_name_value(name));
                if let Some(v) = v {
                    self.sva_preponed_names.insert(name.clone(), v);
                }
            }
        }
        // For the first site these are the slot's only samples: a later delta
        // of the slot must not retake them (`refresh_sva_preponed`).
        if self.sva_sites.is_empty() {
            self.sva_preponed_slot = Some(self.time);
        }
        let mut past_names = Vec::new();
        self.collect_past_arg_names(&body_expanded, &mut past_names);
        // A signal is sampled once per property clock, however many
        // sampled-value calls reference it.
        past_names.sort_unstable();
        past_names.dedup();
        let future = self.sva_future_clock(&body_expanded);
        // §16.13: a sequence or property that changes clock part way runs
        // each part on its own clock, a procedural concurrent assertion
        // included (§16.14.6: its attempt starts at the leading clock's
        // next tick). Other uses of an inner clock keep the leading one.
        let multiclock = Self::sva_has_inner_clock(&body_expanded)
            && Self::sva_multiclock_shape(&body_expanded);
        if !multiclock {
            Self::sva_strip_inner_clocks(&mut body_expanded);
        }
        self.sva_resolve_signals(&mut body_expanded);
        self.sva_lv_types = lv_types.clone();
        // Clock 0 is the leading clock, so an inner clocking event naming
        // it again stays clock 0.
        self.sva_mc_clocks = multiclock.then(|| vec![events.clone()]);
        let (mut disable, mut node) = self.sva_compile_site(&body_expanded);
        let mut sub_events: Vec<Vec<EventExpr>> = self
            .sva_mc_clocks
            .take()
            .map(|c| c.into_iter().skip(1).collect())
            .unwrap_or_default();
        if multiclock && sub_events.len() > 63 {
            Self::sva_strip_inner_clocks(&mut body_expanded);
            self.sva_lv_types = lv_types;
            (disable, node) = self.sva_compile_site(&body_expanded);
            sub_events.clear();
        }
        self.sva_lv_types = Vec::new();
        let scope = self.active_instance_scope();
        // §16.15: without a `disable iff` of its own, the scope's default
        // disable condition applies.
        let explicit_disable = disable.is_some();
        let disable_scope = self.m_path();
        let mut disable = disable.or_else(|| self.sva_default_disable_for(&disable_scope));
        if let Some(guard) = &mut disable {
            self.sva_resolve_rooted_reads(guard);
        }
        let mut m_chain = self.m_scope_stack.clone();
        if let Some(l) = &a.label {
            m_chain.push(l.name.clone());
        }
        let action_pid = self.next_pid;
        self.next_pid += 1;
        self.process_scope_hint.insert(action_pid, scope.clone());
        let ctl = CtlSite::new(CtlIdent {
            scope: self.instance_relative_scope(&self.m_path()),
            label: a.label.as_ref().map(|l| l.name.clone()),
            atype: assert_ctl::AT_CONCURRENT,
            dtype: [
                assert_ctl::DT_ASSERT,
                assert_ctl::DT_ASSUME,
                assert_ctl::DT_COVER,
            ][kind as usize],
        });
        let src = self.scope_src_file(Some(scope.as_str()));
        // A procedural assertion registers while its procedure runs, which
        // for an edge-triggered procedure is at the tick that starts its
        // first attempt: take that edge as seen (§16.14.6).
        // One reached after a delay is not at a tick: its first attempt
        // waits for the clock's next event. A clock sampled at the start of
        // the time step (`sva_clock_watch`) tells exactly instead.
        let at_tick =
            procedural && (self.settling || !self.delay_resumed.contains(&self.current_pid));
        let clock_events = self.sva_clock_events(events, procedural, at_tick);
        // §16.13: the clocks a multiclocked sequence switches to.
        let sub_clocks: Vec<Vec<SvaClockEvent>> = sub_events
            .into_iter()
            .map(|ev| self.sva_clock_events(ev, false, false))
            .collect();
        let clock_signal = clock_events
            .first()
            .and_then(|ev| ev.signal.clone())
            .unwrap_or_default();
        let edge = match clock_events.first().and_then(|ev| ev.event.edge) {
            Some(Edge::Posedge) => 0,
            Some(Edge::Negedge) => 1,
            _ => 2,
        };
        let span_key = span_key as usize;
        let stat_key = Self::assert_stat_key(span_key, src);
        self.note_assert_label(stat_key, label);
        let async_abort = Self::sva_has_async_abort(&node);
        let by_sample =
            self.sva_by_sample(clock_events.iter().chain(sub_clocks.iter().flatten()));
        self.sva_clocked_by_sample |= by_sample;
        self.has_guarded_assertion_clock |= clock_events.iter().any(|e| e.event.iff.is_some());
        self.sva_sites.push(SvaClockedSite {
            by_sample,
            span_key,
            stat_key,
            stat_loc: (src, span_key),
            dedup_scope: self.running_instance_scope().to_string(),
            kind,
            all_matches: a.is_sequence,
            clock_signal,
            edge,
            events: clock_events,
            sub_clocks,
            past_names,
            node: std::sync::Arc::new(node),
            async_abort,
            settled: Vec::new(),
            quiet_disable: disable.as_ref().is_some_and(Self::sva_quiet_disable),
            guard_memo: disable.as_ref().and_then(|g| self.sva_guard_memo(g)),
            disable,
            fired: false,
            clk_mask: 0,
            attempts: Vec::new(),
            attempt_meta: Vec::new(),
            settled_meta: Vec::new(),
            past_snapshots: HashMap::default(),
            pass_action: a.action.as_deref().cloned(),
            fail_action: a.else_action.as_deref().cloned(),
            scope,
            action_pid,
            m_chain,
            sampled_ids,
            sels: var_sels,
            fixed,
            sampled_names,
            fixed_names,
            lv_init,
            procedural,
            captured,
            matured: Vec::new(),
            tick_time: None,
            explicit_disable,
            disable_scope,
            ctl,
            seq_endpoint: None,
            seq_reads,
            future,
        });
        // §16.9.3: the assertion's leading clock also clocks sampled calls
        // used only in its action blocks; history starts before the first tick.
        {
            let cid = self
                .signal_name_to_id
                .get(self.sva_sites.last().unwrap().clock_signal.as_str())
                .copied()
                .unwrap_or(usize::MAX);
            let clock = BlockClock {
                edge: match edge {
                    1 => 2,
                    2 => 0,
                    _ => 1,
                },
                signal: cid,
                inferred: cid != usize::MAX,
            };
            let saved_scope = self.activation_scope.borrow().clone();
            *self.activation_scope.borrow_mut() =
                Some(self.sva_sites.last().unwrap().scope.clone());
            let old_registering = self.sampled_registering;
            let old_site = self.active_sva_site.replace(self.sva_sites.len() - 1);
            self.sampled_registering = true;
            let body_stmt = Statement::new(
                StatementKind::Expr(body_expanded.clone()),
                body_expanded.span,
            );
            self.record_sampled_sites(&body_stmt, clock);
            self.scan_sampled_expr(&body_expanded);
            for action in [&a.action, &a.else_action].into_iter().flatten() {
                let first = self.sampled_watches.len();
                self.record_sampled_sites(action, clock);
                self.scan_sampled_stmt(action);
                for watch in &mut self.sampled_watches[first..] {
                    watch.action_gate = true;
                }
            }
            self.sampled_registering = old_registering;
            self.active_sva_site = old_site;
            *self.activation_scope.borrow_mut() = saved_scope;
        }
    }

    /// §16.9.5 (#1717): evaluate every standalone (not-by-an-assertion)
    /// non-parameterized `sequence`/`property` declaration as a clocked
    /// monitor so its name is a real event: `@(seq)` fires once per match and
    /// `seq.triggered` / `seq.ended` are true for the match's time slot, per
    /// the reference simulator. The declaration's event name and backing
    /// signal were registered during construction (`initialization.rs`); this
    /// registers a `SvaClockedSite` whose clock the existing machinery ticks.
    /// `kind == 3` marks a monitor so assertion-only bookkeeping (reporting,
    /// `$assertoff`, VPI, `$finish` open-thread checks) skips it.
    pub(super) fn register_sequence_monitors(&mut self) {
        let keys: Vec<(String, usize)> = self
            .module
            .property_decls
            .keys()
            .filter(|k| {
                !self.module.property_params.contains_key(k.as_str())
                    && (!k.contains("::") && !k.contains('.')
                        || self.module.events.contains(k.as_str()))
            })
            .map(|k| (k.clone(), 0))
            .collect();
        self.await_sequences_of_subroutines();
        for (name, _) in keys {
            // A pre-registered endpoint already evaluates this declaration.
            // Reuse its result to notify the named event (§16.13.6).
            if let Some(site) = self.sva_sites.iter().find(|site| {
                site.seq_endpoint.as_ref().is_some_and(|endpoint| endpoint.key == name)
            }) {
                self.seq_monitor_names.insert(site.stat_key, name);
                continue;
            }
            // The names of a sequence of an instance resolve in that instance,
            // not in the scope the last process left.
            let path = name.split('(').next().and_then(|k| k.rsplit_once('.'));
            let Some(path) = path.map(|(path, _)| path.to_string()) else {
                self.register_sequence_monitor(name, "");
                continue;
            };
            let activation = self.activation_scope.replace(Some(path.clone()));
            let block = std::mem::replace(&mut self.m_block_scope, path.clone());
            let current = std::mem::replace(&mut self.current_scope, path.clone());
            self.register_sequence_monitor(name, &path);
            self.current_scope = current;
            self.m_block_scope = block;
            self.activation_scope.replace(activation);
        }
    }

    /// §16.13.6: a sequence whose `triggered` or `matched` a subroutine reads
    /// is evaluated for that read, by its monitor.
    fn await_sequences_of_subroutines(&mut self) {
        let mut has_items = false;
        for body in self.module.property_decls.values() {
            let body = match &body.kind {
                ExprKind::SvaClocked(clocked) => &*clocked.body,
                _ => &**body,
            };
            Self::walk_operands(body, &mut |x| {
                has_items |=
                    matches!(&x.kind, ExprKind::SystemCall(call) if call.name == "$sva_match");
            });
        }
        if !has_items {
            return;
        }
        let mut refs = Vec::new();
        let module = &self.module;
        let bodies = module.functions.values().map(|f| &f.items);
        let bodies = bodies.chain(module.tasks.values().map(|t| &t.items));
        let methods = module.classes.values().flat_map(|cd| cd.methods.values());
        let bodies = bodies.chain(methods.filter_map(|m| match &m.kind {
            crate::ast::decl::ClassMethodKind::Function(f) => Some(&f.items),
            crate::ast::decl::ClassMethodKind::Task(t) => Some(&t.items),
            _ => None,
        }));
        for statement in bodies.flatten() {
            self.seq_method_refs_stmt(statement, &mut refs);
        }
        for head in refs {
            if let Some(seq) = self.seq_ref(&head) {
                self.awaited_sequences.insert(seq.key);
            }
        }
    }

    /// The monitor of the sequence or property `name` of
    /// `register_sequence_monitors`, whose names resolve in `scope`.
    fn register_sequence_monitor(&mut self, name: String, scope: &str) {
        use crate::ast::expr::ExprKind;
        let Some(body) = self.module.property_decls.get(name.as_str()) else {
            return;
        };
        // A later subroutine can read the endpoint after start-up.
        // Record it on this monitor so that read does not start another.
        let seq_endpoint = matches!(body.kind, ExprKind::SvaClocked(_)).then(|| {
            Box::new(SeqEndpoint {
                key: name.clone(),
                last_end: None,
                ends: Vec::new(),
                consumed: Vec::new(),
            })
        });
        let mut body = self.sva_expand_named(body, 0);
        self.sva_fold_scopes(&mut body);
        let mut inner = &body;
        while let ExprKind::Paren(p) = &inner.kind {
            inner = p;
        }
        // A standalone sequence carries its own clock (`@(posedge clk)`)
        // in the body; only otherwise fall back to the module default
        // clocking, like an unclocked declarative assertion.
        let (events, mut seq_body) = if let ExprKind::SvaClocked(bx_sva_clocked11) =
            &inner.kind
        {let (events, b) = (&bx_sva_clocked11.events, &bx_sva_clocked11.body);
            ((*events).clone(), (**b).clone())
        } else if let Some(event) = self.sva_assertion_clock(None, Span::dummy(), scope) {
            (vec![event], body)
        } else {
            // No way to clock it: it can still be `triggered`-read as a
            // never-fired event, but no monitor can advance it.
            return;
        };
        // §16.8: the sequences that the body under its clock instantiates.
        seq_body = self.sva_expand_named(&seq_body, 0);
        // §16.9.11: a `triggered` / `matched` read inside the
        // declaration tracks its instance on this monitor's clock.
        let mut seq_reads = Vec::new();
        {
            let mut flow_types = HashMap::default();
            self.sva_local_decl_types(&seq_body, &mut flow_types);
            self.sva_transform_seq_methods(
                &mut seq_body,
                &events,
                &mut seq_reads,
                &flow_types,
            );
        }
        // §16.10: each attempt of the monitor has its own local variables.
        let mut lv_init: Vec<Value> = Vec::new();
        let lv_types = self.sva_bind_locals(&mut seq_body, &HashMap::default(), &mut lv_init);
        // §16.5.1 (#1717): a standalone sequence monitor samples its body
        // signals in the Preponed region, exactly like a concurrent
        // assertion — the match uses the slot-entry value, so a body
        // `assign` at the clock edge earlier in the slot is ignored.
        // Collect the ids/names from the UNRESOLVED body (plain idents, so
        // `collect_sva_signal_ids` finds them) and seed the shared preponed
        // home maps.
        let mut sampled_ids = Vec::new();
        self.collect_sva_signal_ids(&seq_body, &mut sampled_ids);
        let mut sampled_names = Vec::new();
        self.sva_all_cells_with_names(&seq_body, &mut sampled_ids, &mut sampled_names);
        self.sampled_static_names(&seq_body, &mut sampled_names);
        let fixed = sampled_ids.len();
        let mut sampled_names_all = sampled_names.clone();
        self.sva_cells_with_names(&seq_body, &mut sampled_ids, &mut sampled_names_all);
        let fixed_names = sampled_names.len();
        sampled_ids.sort_unstable();
        sampled_ids.dedup();
        for &id in &sampled_ids {
            if !self.sva_preponed.contains_key(&id) {
                if let Some(v) = self.slot0_default(id).or_else(|| self.sva_cell_value(id)) {
                    self.sva_preponed.insert(id, v);
                }
            }
        }
        for name in &sampled_names {
            if !self.sva_preponed_names.contains_key(name.as_str()) {
                if let Some(v) = self.sampled_name_value(name) {
                    self.sva_preponed_names.insert(name.clone(), v);
                }
            }
        }
        if self.sva_sites.is_empty() {
            self.sva_preponed_slot = Some(self.time);
        }
        self.sva_resolve_signals(&mut seq_body);
        self.sva_lv_types = lv_types;
        self.sva_calls_off = !self.awaited_sequences.contains(name.as_str());
        let (disable, node) = self.sva_compile_site(&seq_body);
        self.sva_calls_off = false;
        self.sva_lv_types = Vec::new();
        let scope = self.active_instance_scope();
        let mut clock_events = Vec::with_capacity(events.len());
        for mut event in events {
            self.sva_fold_scopes(&mut event.expr);
            self.sva_resolve_clock(&mut event);
            let signal = match &event.expr.kind {
                ExprKind::Ident(h)
                    if h.path.iter().all(|p| p.selects.is_empty())
                        && self.clocking_input_path(&event.expr).is_none() =>
                {
                    Some(self.resolve_hier_name(h).into_owned())
                }
                _ => None,
            };
            let (scalar_clock_id, scalar_clock_bit) =
                self.sva_clock_cell(&event.expr, signal.as_deref());
            let mut clock_event = SvaClockEvent {
                event,
                signal,
                previous: Value::all_x(1),
                scalar_clock_id,
                scalar_clock_bit,
            };
            clock_event.previous = self.sva_event_value(&clock_event);
            clock_events.push(clock_event);
        }
        let clock_signal = clock_events
            .first()
            .and_then(|ev| ev.signal.clone())
            .unwrap_or_default();
        let edge = match clock_events.first().and_then(|ev| ev.event.edge) {
            Some(Edge::Posedge) => 0,
            Some(Edge::Negedge) => 1,
            _ => 2,
        };
        // A deterministic, collision-free site key derived from the name;
        // monitors never touch `assertion_stats`.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hasher::write(&mut h, name.as_bytes());
        let stat_key = std::hash::Hasher::finish(&h) as usize;
        let async_abort = Self::sva_has_async_abort(&node);
        let by_sample = self.sva_by_sample(clock_events.iter());
        self.sva_clocked_by_sample |= by_sample;
        self.has_guarded_assertion_clock |= clock_events.iter().any(|e| e.event.iff.is_some());
        self.sva_sites.push(SvaClockedSite {
            by_sample,
            span_key: stat_key,
            stat_key,
            stat_loc: (None, 0),
            dedup_scope: scope.clone(),
            kind: 3,
            all_matches: true,
            clock_signal,
            edge,
            events: clock_events,
            sub_clocks: Vec::new(),
            past_names: Vec::new(),
            node: std::sync::Arc::new(node),
            async_abort,
            settled: Vec::new(),
            quiet_disable: true,
            guard_memo: disable.as_ref().and_then(|g| self.sva_guard_memo(g)),
            disable,
            fired: false,
            clk_mask: 0,
            attempts: Vec::new(),
            attempt_meta: Vec::new(),
            settled_meta: Vec::new(),
            past_snapshots: std::collections::HashMap::default(),
            pass_action: None,
            fail_action: None,
            scope,
            action_pid: 0,
            m_chain: Vec::new(),
            sampled_ids,
            sels: Vec::new(),
            fixed,
            sampled_names,
            fixed_names,
            lv_init,
            procedural: false,
            captured: Vec::new(),
            matured: Vec::new(),
            tick_time: None,
            explicit_disable: false,
            disable_scope: String::new(),
            seq_endpoint,
            seq_reads,
            future: None,
            ctl: assert_ctl::CtlSite::new(assert_ctl::CtlIdent::default()),
        });
        let stat_key_for_event = self.sva_sites.last().unwrap().stat_key;
        self.seq_monitor_names.insert(stat_key_for_event, name);
    }

    /// Tally one finished attempt on a site: cover sites count matches only.
    pub(super) fn sva_tally(&mut self, site_idx: usize, span_key: usize, outcome: bool) {
        let kind = self.sva_sites[site_idx].kind;
        let loc = self.sva_sites[site_idx].stat_loc;
        let stat = self
            .assertion_stats
            .entry(span_key)
            .or_insert_with(|| AssertionStat {
                kind,
                loc: Some(loc),
                pass_count: 0,
                fail_count: 0,
            });
        stat.kind = kind;
        if outcome {
            if self.coverage_control.record(&self.sva_sites[site_idx].scope, span_key, true) { stat.pass_count = stat.pass_count.saturating_add(1); }
            self.fire_sva_action(site_idx, true, false);
        } else if kind != 2 {
            if self.coverage_control.record(&self.sva_sites[site_idx].scope, span_key, false) { stat.fail_count = stat.fail_count.saturating_add(1); }
            self.fire_sva_action(site_idx, false, false);
        }
    }

    pub(super) fn fire_sva_action(&mut self, site_idx: usize, passed: bool, vacuous: bool) {
        // §20.12 PassOff/FailOff, decided when the attempt finishes.
        if self.assert_ctl_on {
            let st = self.sva_site_ctl(site_idx);
            if !(if passed {
                st.pass_action(vacuous)
            } else {
                st.fail_action()
            }) {
                return;
            }
        }
        let Some((stmt, scope, pid, m_chain)) = self.sva_sites.get(site_idx).and_then(|s| {
            let act = if passed {
                s.pass_action.clone()
            } else {
                // §16.3: a failure with no `else` clause calls `$error`
                // (a cover has no failure action).
                s.fail_action.clone().or_else(|| {
                    (s.kind != 2).then(|| {
                        let span = crate::ast::Span::dummy();
                        Statement::new(
                            StatementKind::Expr(Expression::new(
                                ExprKind::SystemCall(Box::new(SystemCallData {
                                    name: "$error".to_string(),
                                    args: vec![Expression::new(
                                        ExprKind::StringLiteral(ASSERT_DEFAULT_ERROR.to_string()),
                                        span,
                                    )],
                                })),
                                span,
                            )),
                            span,
                        )
                    })
                })
            };
            act.map(|a| (a, s.scope.clone(), s.action_pid, s.m_chain.clone()))
        }) else {
            return;
        };
        let saved_pid = std::mem::replace(&mut self.current_pid, pid);
        let saved_scope = std::mem::replace(&mut self.current_scope, scope);
        let saved_block_scope = std::mem::take(&mut self.m_block_scope);
        let saved_block_active = std::mem::replace(&mut self.m_block_active, false);
        let saved_m_scope = std::mem::replace(&mut self.m_scope_stack, m_chain);
        // §16.14.1/§6.21: action-block declarations are local to the
        // action, including names that shadow the declaring module's signals.
        // §16.14.6.1: a procedural instance's actions see the automatic
        // variables of its procedure with the values it captured.
        let mut frame = HashMap::default();
        if let Some(locals) = self.sva_action_locals.take() {
            frame.extend(locals.iter().cloned());
        }
        self.push_local_frame(frame);
        self.push_queue_frame();
        self.open_decl_shadow_frame();
        self.exec_statement(&stmt);
        // §4.4.2, §16.14.1: what the action writes reaches its readers in
        // this slot. This is past the slot's settle and edge pass.
        self.clocking_edge_drive_dirty = true;
        self.close_decl_shadow_frame();
        self.pop_and_restore_queue_frame();
        self.pop_local_frame();
        self.current_pid = saved_pid;
        self.current_scope = saved_scope;
        self.m_block_scope = saved_block_scope;
        self.m_block_active = saved_block_active;
        self.m_scope_stack = saved_m_scope;
    }

    /// The root identifier of select chain `e` (`m` of `m[1][j][3:0]`, `sa`
    /// of `sa[2].x`), when it is a plain name.
    pub(super) fn sva_sel_root(e: &Expression) -> Option<&HierarchicalIdentifier> {
        match &e.kind {
            ExprKind::Index { expr, .. } => { Self::sva_sel_root(expr) },
            ExprKind::RangeSelect(bx_range_select1) => { let expr = &bx_range_select1.expr; Self::sva_sel_root(expr) },
            ExprKind::MemberAccess(bx_member_access5) => { let expr = &bx_member_access5.expr; Self::sva_sel_root(expr) },
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => Some(h),
            _ => None,
        }
    }

    /// §16.5.1: collect the selects of fixed-size unpacked arrays in a
    /// concurrent assertion's body, outermost only (`p[1][2][3:0]`, not
    /// `p[1]` as well), and those in their indices (`b[0]` of `a[b[0]]`).
    pub(super) fn collect_sva_sels(&self, e: &Expression, out: &mut Vec<Expression>) {
        let chain = matches!(
            e.kind,
            ExprKind::Index { .. } | ExprKind::RangeSelect(_) | ExprKind::MemberAccess(_)
        );
        let array = Self::sva_sel_root(e).is_some_and(|h| {
            let n = self.resolve_hier_name(h);
            self.array_first_id.contains_key(n.as_ref())
                || self.has_array_entry(n.as_ref())
                || self.has_array_2d_or_nd(n.as_ref())
                // §16.6: an associative element is sampled by name.
                || self.is_associative_array(n.as_ref())
        });
        // §16.5.1: the whole array (`v inside {m}`, `m == '{default: 0}`)
        // reads every cell, each at its sampled value.
        if array && matches!(e.kind, ExprKind::Ident(_)) {
            out.push(e.clone());
            return;
        }
        if chain && array {
            out.push(e.clone());
            let mut cur = e;
            loop {
                match &cur.kind {
                    ExprKind::Index { expr, index } => {
                        self.collect_sva_sels(index, out);
                        cur = expr;
                    }
                    ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right);
                        self.collect_sva_sels(left, out);
                        self.collect_sva_sels(right, out);
                        cur = expr;
                    }
                    ExprKind::MemberAccess(bx_member_access6) => { let expr = &bx_member_access6.expr; cur = expr },
                    _ => return,
                }
            }
        }
        let mut sub = |x: &Expression| self.collect_sva_sels(x, out);
        match &e.kind {
            ExprKind::Unary { operand: x, .. } => { sub(x) },
            ExprKind::Paren(x) => { sub(x) },
            ExprKind::MemberAccess(bx_member_access7) => { let x = &bx_member_access7.expr; sub(x) },
            ExprKind::Binary { left, right, .. } => {
                sub(left);
                sub(right);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                sub(condition);
                sub(then_expr);
                sub(else_expr);
            }
            ExprKind::Index { expr, index } => {
                sub(expr);
                sub(index);
            }
            ExprKind::RangeSelect(bx_range_select3) => {let (expr, left, right) = (&bx_range_select3.expr, &bx_range_select3.left, &bx_range_select3.right);
                sub(expr);
                sub(left);
                sub(right);
            }
            ExprKind::Concatenation(v) => {
                v.iter().for_each(&mut sub)
             },
            ExprKind::SystemCall(bx_system_call20) => {let v = &bx_system_call20.args;
                v.iter().for_each(&mut sub)
             }
            // §7.12: an array method (`m.sum()`, `m.and()`, `m[1].min()`)
            // reads the cells of its receiver.
            ExprKind::Call(bx_call4) => {let (func, args) = (&bx_call4.func, &bx_call4.args);
                if let Some(recv) = Self::method_call_receiver(func) {
                    sub(&recv);
                }
                args.iter().for_each(&mut sub);
            }
            ExprKind::WithClause { expr, filter } => {
                sub(expr);
                sub(filter);
            }
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                sub(count);
                exprs.iter().for_each(&mut sub);
            }
            ExprKind::Inside(bx_inside1) => {let (expr, ranges) = (&bx_inside1.expr, &bx_inside1.ranges);
                sub(expr);
                ranges.iter().for_each(&mut sub);
            }
            // The bounds of an `inside` range (`[a[0]:a[1]]`).
            ExprKind::Range(lo, hi) => {
                sub(lo);
                sub(hi);
            }
            ExprKind::SvaClocked(bx_sva_clocked12) => { let body = &bx_sva_clocked12.body; sub(body) },
            ExprKind::AssignmentPattern(items) => items.iter().for_each(|it| sub(it.expr())),
            ExprKind::TypedPattern { pattern, .. } => sub(pattern),
            _ => {}
        }
    }

    /// The receiver of method call `func` (`m` of `m.sum()`, `m[1]` of
    /// `m[1].min()`) as an expression `collect_sva_sels` can take: a select
    /// chain over the array's name. `None` when `func` names no receiver.
    pub(super) fn method_call_receiver(func: &Expression) -> Option<Expression> {
        match &func.kind {
            ExprKind::MemberAccess(bx_member_access8) => { let expr = &bx_member_access8.expr; Some((**expr).clone()) },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let segs = &h.path[..h.path.len() - 1];
                // Selects are allowed on the receiver's own segment only.
                if segs[..segs.len() - 1].iter().any(|s| !s.selects.is_empty()) {
                    return None;
                }
                let mut path = segs.to_vec();
                let selects = std::mem::take(&mut path.last_mut()?.selects);
                let base = HierarchicalIdentifier {
                    root: h.root.clone(),
                    module_scoped: h.module_scoped,
                    path,
                    span: h.span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                };
                let mut cur = Expression::new(ExprKind::Ident(Box::new(base)), func.span);
                for sel in selects {
                    if matches!(sel.kind, ExprKind::Range(..)) {
                        return None;
                    }
                    cur = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(cur),
                            index: Box::new(sel),
                        },
                        func.span,
                    );
                }
                Some(cur)
            }
            _ => None,
        }
    }

    /// The indices of select chain `e`: constant (`Some(true)`), reading
    /// signals the Preponed region can evaluate (`Some(false)`), or reading
    /// something it cannot, such as a local variable, a sampled-value
    /// function or a call (`None`).
    pub(super) fn sva_sel_kind(e: &Expression) -> Option<bool> {
        let mut konst = true;
        let mut ok = true;
        let mut check = |x: &Expression| {
            Self::walk_operands(x, &mut |y| match &y.kind {
                ExprKind::Number(_)
                | ExprKind::Paren(_)
                | ExprKind::Unary { .. }
                | ExprKind::Binary { .. }
                | ExprKind::Conditional { .. } => {}
                ExprKind::Ident(_) => konst = false,
            ExprKind::Index { .. } => konst = false,
            ExprKind::RangeSelect(_bx_range_select4) => konst = false,
            ExprKind::MemberAccess(_bx_member_access9) => konst = false,
                _ => ok = false,
            })
        };
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    check(index);
                    cur = expr;
                }
                ExprKind::RangeSelect(bx_range_select5) => {let (expr, left, right) = (&bx_range_select5.expr, &bx_range_select5.left, &bx_range_select5.right);
                    check(left);
                    check(right);
                    cur = expr;
                }
                ExprKind::MemberAccess(bx_member_access10) => { let expr = &bx_member_access10.expr; cur = expr },
                _ => break,
            }
        }
        ok.then_some(konst)
    }

    /// The storage name select chain `e` reads (`m[1][2]`, `sa[2].x`), its
    /// indices evaluated now; pushes the id of every cell on the way (`p[1]`
    /// for `p[1][2]` of an array of packed vectors; `sa[2]` and `sa[2].x`;
    /// each cell of a slice), and its storage name to `out_names`.
    pub(super) fn sva_cells_with_names(
        &mut self,
        e: &Expression,
        out: &mut Vec<usize>,
        out_names: &mut Vec<String>,
    ) -> Option<String> {
        self.sva_cells_inner(e, out, Some(out_names))
    }

    fn sva_cells_inner(
        &mut self,
        e: &Expression,
        out: &mut Vec<usize>,
        mut out_names: Option<&mut Vec<String>>,
    ) -> Option<String> {
        let name = match &e.kind {
            ExprKind::Ident(h) => return Some(self.resolve_hier_name(h).into_owned()),
            ExprKind::Index { expr, index } => {
                let base = self.sva_cells_inner(expr, out, out_names.as_deref_mut())?;
                let i = self.eval_expr(index);
                if i.has_xz() {
                    return None;
                }
                Self::name_with_index(&base, i.to_i64()?)
            }
            ExprKind::MemberAccess(bx_member_access11) => {let (expr, member) = (&bx_member_access11.expr, &bx_member_access11.member);
                let mut base = self.sva_cells_inner(expr, out, out_names.as_deref_mut())?;
                base.push('.');
                base.push_str(&member.name);
                base
            }
            ExprKind::RangeSelect(bx_range_select6) => {let (expr, left, right, kind) = (&bx_range_select6.expr, &bx_range_select6.left, &bx_range_select6.right, &bx_range_select6.kind);
                let base = self.sva_cells_inner(expr, out, out_names.as_deref_mut())?;
                // A part-select of a cell reads that cell.
                if self.resolve_signal_id(&base).is_some() {
                    return Some(base);
                }
                // A slice of an unpacked array (an array port's connection,
                // `a[1:2]`) reads the cells in it; no single name follows.
                let (l, r) = (self.eval_expr(left), self.eval_expr(right));
                if l.has_xz() || r.has_xz() {
                    return None;
                }
                let (Some(l), Some(r)) = (l.to_i64(), r.to_i64()) else {
                    return None;
                };
                // §11.5.1 permits out-of-range selects. Form the bounds in
                // wider arithmetic before clipping so even an unused
                // assertion with an extreme index cannot overflow here.
                let (l, r) = (i128::from(l), i128::from(r));
                let (lo, hi) = match kind {
                    RangeKind::Constant => (l.min(r), l.max(r)),
                    RangeKind::IndexedUp if r > 0 => (l, l + r - 1),
                    RangeKind::IndexedDown if r > 0 => (l - r + 1, l),
                    _ => return None,
                };
                // Only the indices the array has.
                let (alo, ahi) = self.sva_slice_bounds(&base)?;
                for i in lo.max(i128::from(alo))..=hi.min(i128::from(ahi)) {
                    let elem = Self::name_with_index(&base, i as i64);
                    if let Some(id) = self.resolve_signal_id(&elem) {
                        out.push(id);
                    } else if let Some(names) = out_names.as_deref_mut()
                        && (self.has_dynamic_array(&base)
                            || self.has_queue_var(&base))
                    {
                        names.push(elem);
                    }
                }
                return None;
            }
            _ => return None,
        };
        // §16.6: an associative element has no cell of its own (the id
        // `name` resolves to is the array's), so sample it by name; the
        // named install re-inserts it if it was deleted after sampling.
        let assoc_elem = name
            .rsplit_once('[')
            .is_some_and(|(b, _)| self.is_associative_array(b));
        if assoc_elem {
            if let Some(names) = out_names.as_deref_mut() {
                names.push(name.clone());
            }
        } else if let Some(id) = self.resolve_signal_id(&name) {
            out.push(id);
        } else if let Some(names) = out_names.as_deref_mut()
            && name.split_once('[').is_some_and(|(b, _)| {
                self.has_dynamic_array(b)
                    || self.has_queue_var(b)
                    || self.is_associative_array(b)
            })
        {
            names.push(name.clone());
        }
        // A row of a multi-dimensional array (`m2[1] == m`, the receiver of
        // `m2[1].sum()`) reads each of its cells.
        if self.has_any_arrays_2d_or_nd() {
            out.extend(self.sva_row_cells(&name));
        }
        Some(name)
    }

    /// The signal ids of the cells of row `row` (`m2[1]`, `m3[0][1]`) of a
    /// fixed-size multi-dimensional unpacked array, in no particular order.
    /// Empty for any other name.
    fn sva_row_cells(&self, row: &str) -> Vec<usize> {
        let Some((root, rest)) = row.split_once('[') else {
            return Vec::new();
        };
        if !rest.ends_with(']') || rest.contains('.') {
            return Vec::new();
        }
        if !self.has_array_2d_or_nd(root) {
            return Vec::new();
        }
        let Some(dims) = self.unpacked_decl_dims_opt(root) else {
            return Vec::new();
        };
        let fixed = rest.matches('[').count() + 1;
        if fixed >= dims.len() {
            return Vec::new();
        }
        let mut names = vec![row.to_string()];
        for &(l, r) in &dims[fixed..] {
            names = names
                .iter()
                .flat_map(|n| (l.min(r)..=l.max(r)).map(move |i| Self::name_with_index(n, i)))
                .collect();
        }
        names
            .iter()
            .filter_map(|n| self.resolve_signal_id(n))
            .collect()
    }

    /// The index range of the unpacked array or sub-array `base` (`a`, or
    /// `m[1]` of a two-dimensional `m`).
    pub(super) fn sva_slice_bounds(&self, base: &str) -> Option<(i64, i64)> {
        if self.has_dynamic_array(base) || self.has_queue_var(base) {
            let sz = self.get_queue_size(base);
            return (sz > 0).then(|| (0, sz as i64 - 1));
        }
        if let Some(&(_, lo, hi)) = self.array_first_id.get(base) {
            return Some((lo, hi));
        }
        if let Some((l, r, _)) = self.array_bounds_opt(base) {
            return Some((l.min(r), l.max(r)));
        }
        let (root, _) = base.split_once('[')?;
        let (_, (l, r), _) = self.array_2d_opt(root)?;
        Some((l.min(r), l.max(r)))
    }

    /// Every cell of the array select chain `e` reads, for an index the
    /// Preponed region cannot evaluate.
    pub(super) fn sva_all_cells(&self, e: &Expression, out: &mut Vec<usize>) {
        let Some(h) = Self::sva_sel_root(e) else {
            return;
        };
        let root = self.resolve_hier_name(h);
        if let Some(&(first, lo, hi)) = self.array_first_id.get(root.as_ref()) {
            if hi >= lo {
                out.extend(first..=first + (hi - lo) as usize);
            }
        }
        let pre = Self::name_with_suffix(&root, "[");
        out.extend(
            self.signal_name_to_id
                .iter()
                .filter(|(n, _)| n.starts_with(&pre))
                .map(|(_, &id)| id),
        );
    }

    /// Every cell (id and/or name) of the array select chain `e` reads, for an
    /// index the Preponed region cannot evaluate.
    pub(super) fn sva_all_cells_with_names(
        &self,
        e: &Expression,
        out: &mut Vec<usize>,
        out_names: &mut Vec<String>,
    ) {
        self.sva_all_cells(e, out);
        let Some(h) = Self::sva_sel_root(e) else {
            return;
        };
        let root = self.resolve_hier_name(h);
        if self.has_dynamic_array(root.as_ref())
            || self.has_queue_var(root.as_ref())
        {
            let sz = self.get_queue_size(&root);
            for idx in 0..sz {
                out_names.push(format!("{root}[{idx}]"));
            }
        } else if self.is_associative_array(&root) {
            for k in self.assoc_top_level_keys(&root) {
                out_names.push(format!("{root}[{k}]"));
            }
        }
    }

    /// §6.21, §16.9.3: the static variables of a block that `e`, the operand
    /// of a procedural `$sampled`, reads. They are stored by name and have no
    /// signal of their own.
    pub(super) fn block_static_names(&self, e: &Expression, out: &mut Vec<String>) {
        super::elaborate::for_each_sub_expr(e, &mut |x| {
            if let ExprKind::Ident(h) = &x.kind {
                let name = self.resolve_hier_name(h);
                if self.signal_name_to_id.contains_key(name.as_ref()) {
                    return;
                }
                if self.sig_get(&name).is_some() {
                    out.push(name.into_owned());
                } else if let Some((lo, hi, _)) = self.array_bounds_opt(&name) {
                    out.extend(
                        (lo..=hi)
                            .map(|i| format!("{name}[{i}]"))
                            .filter(|n| self.sig_get(n).is_some()),
                    );
                }
            }
        });
    }

    /// LRM §16.5.1 — walk an SVA property body and collect the ids of every
    /// referenced signal (base ids of index/part-selects included). These are
    /// the signals whose Preponed slot-entry values must be sampled when the
    /// clocked assertion fires. Over-collection is harmless — an id that never
    /// changes on the clock edge has an identical preponed and live value.
    pub(super) fn collect_sva_signal_ids(&self, expr: &Expression, out: &mut Vec<usize>) {
        match &expr.kind {
            ExprKind::Ident(h) => {
                // A field may be parsed as a hierarchical identifier instead
                // of MemberAccess. Sample its nearest owning aggregate too.
                let name = self.resolve_hier_name(h);
                let mut prefix = name.as_ref();
                loop {
                    if let Some(&id) = self.signal_name_to_id.get(prefix) {
                        out.push(id);
                    }
                    match prefix.rsplit_once('.') {
                        Some((p, _)) => prefix = p,
                        None => break,
                    }
                }
            }
            ExprKind::MemberAccess(bx_member_access12) => {let base = &bx_member_access12.expr;
                // Packed fields may have mirrored leaf signals. Sample them
                // together with the aggregate that owns the selected bits.
                if let Some(parts) = Self::flatten_member_path(expr) {
                    if let Some(&id) = self.signal_name_to_id.get(parts.join(".").as_str()) {
                        out.push(id);
                    }
                }
                self.collect_sva_signal_ids(base, out);
            }
            ExprKind::Unary { operand, .. } => self.collect_sva_signal_ids(operand, out),
            ExprKind::Binary { left, right, .. } => {
                self.collect_sva_signal_ids(left, out);
                self.collect_sva_signal_ids(right, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.collect_sva_signal_ids(condition, out);
                self.collect_sva_signal_ids(then_expr, out);
                self.collect_sva_signal_ids(else_expr, out);
            }
            ExprKind::Paren(inner) => self.collect_sva_signal_ids(inner, out),
            ExprKind::Index { expr: base, index } => {
                // The base identifier is the sampled signal; also walk the
                // index (it may itself reference a sampled signal).
                if let Some(id) = self.get_lhs_signal_id(base) {
                    out.push(id);
                }
                self.collect_sva_signal_ids(base, out);
                self.collect_sva_signal_ids(index, out);
            }
            ExprKind::RangeSelect(bx_range_select7) => {let (base, left, right) = (&bx_range_select7.expr, &bx_range_select7.left, &bx_range_select7.right);
                if let Some(id) = self.get_lhs_signal_id(base) {
                    out.push(id);
                }
                self.collect_sva_signal_ids(base, out);
                self.collect_sva_signal_ids(left, out);
                self.collect_sva_signal_ids(right, out);
            }
            ExprKind::Concatenation(exprs) => {
                for e in exprs {
                    self.collect_sva_signal_ids(e, out);
                }
            }
            ExprKind::Replication(bx_replication2) => {let (count, exprs) = (&bx_replication2.count, &bx_replication2.exprs);
                self.collect_sva_signal_ids(count, out);
                for e in exprs {
                    self.collect_sva_signal_ids(e, out);
                }
            }
            ExprKind::SystemCall(bx_system_call21) => {let (name, args) = (&bx_system_call21.name, &bx_system_call21.args);
                // `$past/$rose/$fell/$stable/$changed` already read from the
                // per-site ring buffers; their bare argument must NOT be
                // preponed here (that would double-sample). Skip a leading
                // bare-Ident argument to those calls; still walk the rest.
                let skip_first = matches!(
                    name.as_str(),
                    "$past" | "$rose" | "$fell" | "$stable" | "$changed"
                );
                for (i, a) in args.iter().enumerate() {
                    if skip_first && i == 0 && matches!(a.kind, ExprKind::Ident(_)) {
                        continue;
                    }
                    self.collect_sva_signal_ids(a, out);
                }
            }
            ExprKind::Call(bx_call5) => {let args = &bx_call5.args;
                for a in args {
                    self.collect_sva_signal_ids(a, out);
                }
            }
            ExprKind::Inside(bx_inside2) => {let (expr, ranges) = (&bx_inside2.expr, &bx_inside2.ranges);
                self.collect_sva_signal_ids(expr, out);
                for r in ranges {
                    self.collect_sva_signal_ids(r, out);
                }
            }
            // The bounds of an `inside` range are sampled too (§16.5.1).
            ExprKind::Range(lo, hi) => {
                self.collect_sva_signal_ids(lo, out);
                self.collect_sva_signal_ids(hi, out);
            }
            ExprKind::SvaClocked(bx_sva_clocked13) => { let body = &bx_sva_clocked13.body; self.collect_sva_signal_ids(body, out) },
            // The operands of an assignment pattern (`m == '{a, b}`) are
            // sampled like any other.
            ExprKind::AssignmentPattern(items) => {
                for it in items {
                    self.collect_sva_signal_ids(it.expr(), out);
                }
            }
            ExprKind::TypedPattern { pattern, .. } => self.collect_sva_signal_ids(pattern, out),
            // §16.10, §16.5.1: the right-hand side of a match item's local
            // variable assignment (`(in_en, v = d)`) reads sampled values
            // like every other expression of the assertion.
            ExprKind::AssignExpr { lvalue, rvalue } => {
                self.collect_sva_signal_ids(lvalue, out);
                self.collect_sva_signal_ids(rvalue, out);
            }
            _ => {}
        }
    }

    /// Collect the signal ids referenced by the `$sampled(...)` calls inside
    /// an assertion action block, so their Preponed snapshots are captured
    /// with the site's other sampled signals (§16.9.3, §16.5.1).
    pub(super) fn sva_collect_action_sampled(
        &self,
        st: &Statement,
        out: &mut Vec<usize>,
        sels: &mut Vec<Expression>,
    ) {
        use crate::ast::stmt::StatementKind as SK;
        match &st.kind {
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                for s in stmts {
                    self.sva_collect_action_sampled(s, out, sels);
                }
            }
            SK::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.sva_collect_action_sampled_expr(condition, out, sels);
                self.sva_collect_action_sampled(then_stmt, out, sels);
                if let Some(e) = else_stmt {
                    self.sva_collect_action_sampled(e, out, sels);
                }
            }
            SK::TimingControl { stmt, .. } => self.sva_collect_action_sampled(stmt, out, sels),
            SK::For {
                init,
                condition,
                step,
                body,
            } => {
                for init in init {
                    match init {
                        crate::ast::stmt::ForInit::VarDecl { init, .. } => {
                            self.sva_collect_action_sampled_expr(init, out, sels)
                        }
                        crate::ast::stmt::ForInit::Assign { lvalue, rvalue } => {
                            self.sva_collect_action_sampled_expr(lvalue, out, sels);
                            self.sva_collect_action_sampled_expr(rvalue, out, sels);
                        }
                    }
                }
                if let Some(condition) = condition {
                    self.sva_collect_action_sampled_expr(condition, out, sels);
                }
                for expr in step {
                    self.sva_collect_action_sampled_expr(expr, out, sels);
                }
                self.sva_collect_action_sampled(body, out, sels);
            }
            SK::While { condition, body } | SK::DoWhile { body, condition } => {
                self.sva_collect_action_sampled_expr(condition, out, sels);
                self.sva_collect_action_sampled(body, out, sels);
            }
            SK::Repeat { count, body } => {
                self.sva_collect_action_sampled_expr(count, out, sels);
                self.sva_collect_action_sampled(body, out, sels);
            }
            SK::Forever { body } | SK::Foreach { body, .. } => {
                self.sva_collect_action_sampled(body, out, sels)
            }
            SK::Case { expr, items, .. } => {
                self.sva_collect_action_sampled_expr(expr, out, sels);
                for it in items {
                    for pattern in &it.patterns {
                        self.sva_collect_action_sampled_expr(pattern, out, sels);
                    }
                    if let Some(guard) = &it.guard {
                        self.sva_collect_action_sampled_expr(guard, out, sels);
                    }
                    self.sva_collect_action_sampled(&it.stmt, out, sels);
                }
            }
            SK::BlockingAssign { lvalue, rvalue }
            | SK::NonblockingAssign { lvalue, rvalue, .. } => {
                self.sva_collect_action_sampled_expr(lvalue, out, sels);
                self.sva_collect_action_sampled_expr(rvalue, out, sels);
            }
            SK::VarDecl { declarators, .. } | SK::ParamDecl { declarators, .. } => {
                for d in declarators {
                    if let Some(init) = &d.init {
                        self.sva_collect_action_sampled_expr(init, out, sels);
                    }
                }
            }
            SK::Return(Some(expr)) => self.sva_collect_action_sampled_expr(expr, out, sels),
            SK::Wait { condition, stmt } => {
                self.sva_collect_action_sampled_expr(condition, out, sels);
                self.sva_collect_action_sampled(stmt, out, sels);
            }
            SK::Expr(e) => self.sva_collect_action_sampled_expr(e, out, sels),
            _ => {}
        }
    }

    fn sva_collect_action_sampled_expr(
        &self,
        e: &Expression,
        out: &mut Vec<usize>,
        sels: &mut Vec<Expression>,
    ) {
        match &e.kind {
            // §16.9.3: `$sampled(e)` — the operand's signals are sampled.
            // §16.5.1: an element of an unpacked array is sampled too. A
            // $sampled array element has no resolvable "signal id" (an
            // unpacked array base is not in signal_name_to_id), so its cells
            // are collected as selects — exactly like the property body's
            // array reads — and fed into the sels pipeline (sva_cells for
            // constant indices, var_sels for variable ones). Without this the
            // operand's cells are never sampled and $sampled reads the live,
            // not the Preponed, value.
            ExprKind::SystemCall(bx_system_call22) if bx_system_call22.name == "$sampled" => {let (_name, args) = (&bx_system_call22.name, &bx_system_call22.args);
                for a in args {
                    self.collect_sva_signal_ids(a, out);
                    self.collect_sva_sels(a, sels);
                }
            }
            ExprKind::SystemCall(bx_system_call23) => {let args = &bx_system_call23.args;
                for a in args {
                    self.sva_collect_action_sampled_expr(a, out, sels);
                }
             },
            ExprKind::Call(bx_call6) => {let args = &bx_call6.args;
                for a in args {
                    self.sva_collect_action_sampled_expr(a, out, sels);
                }
             }
            ExprKind::Binary { left, right, .. }
            | ExprKind::AssignExpr {
                lvalue: left,
                rvalue: right,
            } => {
                self.sva_collect_action_sampled_expr(left, out, sels);
                self.sva_collect_action_sampled_expr(right, out, sels);
            }
            ExprKind::Unary { operand, .. } => {
                self.sva_collect_action_sampled_expr(operand, out, sels)
             },
            ExprKind::Paren(operand) => {
                self.sva_collect_action_sampled_expr(operand, out, sels)
             },
            ExprKind::MemberAccess(bx_member_access13) => {let operand = &bx_member_access13.expr;
                self.sva_collect_action_sampled_expr(operand, out, sels)
             }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_collect_action_sampled_expr(condition, out, sels);
                self.sva_collect_action_sampled_expr(then_expr, out, sels);
                self.sva_collect_action_sampled_expr(else_expr, out, sels);
            }
            ExprKind::Index { expr: base, index } => {
                self.sva_collect_action_sampled_expr(base, out, sels);
                self.sva_collect_action_sampled_expr(index, out, sels);
            }
            ExprKind::RangeSelect(bx_range_select8) => {let (base, left, right) = (&bx_range_select8.expr, &bx_range_select8.left, &bx_range_select8.right);
                self.sva_collect_action_sampled_expr(base, out, sels);
                self.sva_collect_action_sampled_expr(left, out, sels);
                self.sva_collect_action_sampled_expr(right, out, sels);
            }
            ExprKind::Replication(bx_replication3) => {let (count, exprs) = (&bx_replication3.count, &bx_replication3.exprs);
                self.sva_collect_action_sampled_expr(count, out, sels);
                for a in exprs {
                    self.sva_collect_action_sampled_expr(a, out, sels);
                }
            }
            ExprKind::Concatenation(exprs) => {
                for a in exprs {
                    self.sva_collect_action_sampled_expr(a, out, sels);
                }
             },
            ExprKind::StreamOp(bx_stream_op) => {let exprs = &bx_stream_op.exprs;
                for a in exprs {
                    self.sva_collect_action_sampled_expr(a, out, sels);
                }
             }
            ExprKind::AssignmentPattern(items) => {
                for item in items {
                    self.sva_collect_action_sampled_expr(item.expr(), out, sels);
                }
            }
            ExprKind::TypedPattern { pattern, .. } => {
                self.sva_collect_action_sampled_expr(pattern, out, sels)
            }
            ExprKind::NamedArg(bx_named_arg3) if bx_named_arg3.expr.is_some() => { let Some(expr) = bx_named_arg3.expr.as_ref() else { unreachable!() }; self.sva_collect_action_sampled_expr(expr, out, sels) },
            ExprKind::Inside(bx_inside3) => {let (expr, ranges) = (&bx_inside3.expr, &bx_inside3.ranges);
                self.sva_collect_action_sampled_expr(expr, out, sels);
                for range in ranges {
                    self.sva_collect_action_sampled_expr(range, out, sels);
                }
            }
            _ => {}
        }
    }

    /// LRM §16.5.1 — capture the Preponed (slot-entry) value of every
    /// SVA-referenced signal. Called once at the top of each time slot,
    /// before the active/NBA regions run, so `sva_preponed[id]` holds the
    /// value as of the start of the slot. No-op when no clocked sites exist.
    /// LRM §14.4 — capture the Preponed (slot-entry) value of every
    /// clocking-block INPUT signal, keyed by name, before the active/NBA
    /// regions run. `tick_clocking_blocks` reads these on a posedge so the
    /// `#1step` input skew samples pre-edge values. No-op with no clocking
    /// blocks.
    #[inline]
    pub(super) fn refresh_clocking_preponed(&mut self) {
        // Idle: the body below would return at once.
        if self.clocking_meta.is_empty() || self.clocking_preponed_slot == Some(self.time) {
            return;
        }
        self.refresh_clocking_preponed_slow()
    }

    #[inline(never)]
    fn refresh_clocking_preponed_slow(&mut self) {
        if self.clocking_meta.is_empty() || self.clocking_preponed_slot == Some(self.time) {
            return;
        }
        self.clocking_preponed_slot = Some(self.time);
        if self.clocking_preponed.is_empty() {
            let names: Vec<String> = self
                .clocking_meta
                .values()
                .flat_map(|(_, sigs)| {
                    sigs.iter()
                        .filter(|(_, is_input)| *is_input)
                        .map(|(n, _)| n.clone())
                })
                .collect();
            for n in names {
                // §14.3: an unpacked-array clockvar has no signal of its own;
                // its elements are sampled one by one.
                if let Some(elems) = self.clocking_array_elems(&n) {
                    for (_, e) in elems {
                        if let Some(v) = self.get_signal_value_by_name(&e) {
                            self.clocking_preponed.insert(e, v);
                        }
                    }
                    continue;
                }
                if let Some(v) = self.get_signal_value_by_name(&n) {
                    self.clocking_preponed.insert(n, v);
                }
            }
        } else {
            let mut preponed = std::mem::take(&mut self.clocking_preponed);
            for (n, slot) in preponed.iter_mut() {
                if let Some(&id) = self.signal_name_to_id.get(n.as_str()) {
                    *slot = self.signal_table[id].clone();
                } else if let Some(v) = self.get_signal_value_by_name(n) {
                    *slot = v;
                }
            }
            self.clocking_preponed = preponed;
        }
        if !self.clocking_hist.is_empty() {
            self.record_clocking_hist();
        }
    }

    /// §14.4 `input #N`: at slot entry, the value of each tracked net is its
    /// value at the end of the previous slot; record it against that slot
    /// when it changed, and drop entries no skew can reach any more.
    pub(super) fn record_clocking_hist(&mut self) {
        let now = self.time;
        let prev = self.clocking_hist_slot;
        if prev == Some(now) {
            return;
        }
        self.clocking_hist_slot = Some(now);
        let nets: Vec<String> = self.clocking_hist.keys().cloned().collect();
        for n in nets {
            let Some(v) = self.get_signal_value_by_name(&n) else {
                continue;
            };
            let Some(h) = self.clocking_hist.get_mut(&n) else {
                continue;
            };
            let Some(prev) = prev else {
                h.init = Some(v);
                continue;
            };
            let last = h.changes.back().map(|(_, v)| v).or(h.init.as_ref());
            if last != Some(&v) {
                h.changes.push_back((prev, v));
            }
            let floor = now.saturating_sub(h.span);
            while h.changes.len() >= 2 && h.changes[1].0 < floor {
                h.changes.pop_front();
            }
        }
    }

    /// §14.4: the value net `n` had at the START of time `at` — its value at
    /// the end of the last slot before `at` (a change made at `at` itself is
    /// not yet visible to an `input #N` sample taken then).
    pub(super) fn clocking_hist_value(&self, n: &str, at: u64) -> Option<Value> {
        let h = self.clocking_hist.get(n)?;
        for (t, v) in h.changes.iter().rev() {
            if *t < at {
                return Some(v.clone());
            }
        }
        h.init.clone()
    }

    #[inline]
    pub(super) fn refresh_sva_preponed(&mut self) {
        // Idle: the body below would return at once.
        if (self.sva_sites.is_empty() && !self.proc_sampled)
            || self.sva_preponed_slot == Some(self.time)
        {
            return;
        }
        self.refresh_sva_preponed_slow()
    }

    #[inline(never)]
    fn refresh_sva_preponed_slow(&mut self) {
        // Once per slot (§4.4.2.1): a later delta of the slot keeps them.
        if (self.sva_sites.is_empty() && !self.proc_sampled)
            || self.sva_preponed_slot == Some(self.time)
        {
            return;
        }
        self.sva_preponed_slot = Some(self.time);
        // Sites registered since the last slot add their cells; the cells of
        // a variable select move with its index and are taken again.
        let resync = self.sva_preponed_sites != self.sva_sites.len();
        if self.sva_preponed_watched && !resync {
            self.sva_take_written_cells();
        } else {
            // §16.5.1: every cell a site samples keeps its entry from slot to
            // slot and is refreshed in place, so a slot costs a comparison per
            // distinct cell, not a hash insert and a copy per cell of each
            // site (#1654). A cell no site samples any more keeps an entry
            // that nothing reads.
            self.sva_preponed_watched = false;
            self.sva_preponed_counts[0] += 1;
            let table = &self.signal_table;
            for (&id, v) in self.sva_preponed.iter_mut() {
                if let Some(cur) = table.get(id) {
                    if cur != v {
                        v.clone_from(cur);
                    }
                } else if is_packed_id(id) {
                    *v = self.packed.read(id);
                }
            }
        }
        self.sva_preponed_sites = self.sva_sites.len();
        self.sva_preponed_names.clear();
        self.sva_static_before.clear();
        for i in 0..self.sva_sites.len() {
            let site = &self.sva_sites[i];
            let sels = !site.sels.is_empty();
            if !resync && !sels && site.sampled_names.is_empty() {
                continue;
            }
            if sels {
                self.sva_sel_cells(i);
            }
            if resync || sels {
                for j in 0..self.sva_sites[i].sampled_ids.len() {
                    let id = self.sva_sites[i].sampled_ids[j];
                    let old = if let Some(cur) = self.signal_table.get(id) {
                        self.sva_preponed.insert(id, cur.clone())
                    } else if is_packed_id(id) {
                        self.sva_preponed.insert(id, self.packed.read(id))
                    } else {
                        continue;
                    };
                    if old.is_none() && self.sva_preponed_watched {
                        self.sva_watch_new_cell(id);
                    }
                }
            }
            for j in 0..self.sva_sites[i].sampled_names.len() {
                let name = self.sva_sites[i].sampled_names[j].clone();
                if let Some(v) = self.sampled_name_value(&name) {
                    self.sva_preponed_names.insert(name, v);
                }
            }
        }
        // §16.9.3: the elements a procedural `$sampled` of a dynamic array,
        // queue or associative array reads are the ones it has now.
        if !self.proc_sampled_dyn.is_empty() {
            let saved_scope = self.activation_scope.borrow().clone();
            for i in 0..self.proc_sampled_dyn.len() {
                let (e, scope) = self.proc_sampled_dyn[i].clone();
                *self.activation_scope.borrow_mut() = Some(scope);
                let (mut ids, mut names) = (Vec::new(), Vec::new());
                self.sva_all_cells_with_names(&e, &mut ids, &mut names);
                self.block_static_names(&e, &mut names);
                self.sampled_static_names(&e, &mut names);
                for name in names {
                    if let Some(v) = self.sampled_name_value(&name) {
                        self.sva_preponed_names.insert(name, v);
                    }
                }
            }
            *self.activation_scope.borrow_mut() = saved_scope;
        }
        // Past time 0, whose samples are the default sampled values rather
        // than the cells' values (§16.5.1), every cell now holds its sample.
        if !self.sva_preponed_watched && self.time > 0 && self.waiter_index_on && !self.settling {
            self.sva_watch_cells();
        }
    }

    /// §16.5.1: take again the Preponed samples of the cells written since
    /// the last slot, which the write notes queued (`EventWaiters::note_write`,
    /// reached from every write path through `write_sig!`,
    /// `after_signal_write` and the gate-lane and fused commits of a signal
    /// made observable), and of the cells no write note reaches
    /// (`sva_preponed_retake`). Every other cell still holds the value it
    /// was sampled with.
    fn sva_take_written_cells(&mut self) {
        let mut written = std::mem::take(&mut self.event_waiters.sva_dirty);
        self.sva_preponed_counts[1] += written.len() as u64;
        for &id in &written {
            let id = id as usize;
            if let Some(f) = self.event_waiters.watch.get_mut(id) {
                *f = (*f & !event_waiters::QUEUED_SVA) | event_waiters::WATCH_SVA;
            }
            if let (Some(v), Some(cur)) =
                (self.sva_preponed.get_mut(&id), self.signal_table.get(id))
                && cur != v
            {
                v.clone_from(cur);
            }
        }
        written.clear();
        self.event_waiters.sva_dirty = written;
        self.sva_preponed_counts[1] += self.sva_preponed_retake.len() as u64;
        for &id in &self.sva_preponed_retake {
            if let Some(v) = self.sva_preponed.get_mut(&id) {
                if let Some(cur) = self.signal_table.get(id) {
                    if cur != v {
                        v.clone_from(cur);
                    }
                } else {
                    *v = self.packed.read(id);
                }
            }
        }
    }

    /// Watch every signal-table cell of `sva_preponed`, each of which now
    /// holds its value: a write to one queues it for the next slot. A cell
    /// is made observable for the parked-waiter index (`hook_waiter_signal`)
    /// so that the in-place, gate-lane and fused commit paths note its
    /// writes too; the write-observer tables are rebuilt by the next settle.
    #[inline(never)]
    fn sva_watch_cells(&mut self) {
        let nsig = self.signal_table.len();
        if self.event_waiters.watch.len() < nsig {
            self.event_waiters.watch.resize(nsig, 0);
        }
        self.event_waiters.sva_dirty.clear();
        self.sva_preponed_retake.clear();
        let ids: Vec<usize> = self.sva_preponed.keys().copied().collect();
        for id in ids {
            if id < nsig {
                let f = &mut self.event_waiters.watch[id];
                *f = (*f & !event_waiters::QUEUED_SVA) | event_waiters::WATCH_SVA;
                if !self.waiter_signal_hooked(id) {
                    self.hook_waiter_signal(id);
                }
            } else if is_packed_id(id) {
                self.sva_preponed_retake.push(id);
            }
        }
        self.event_waiters.sva_on = true;
        self.sva_preponed_watched = true;
    }

    /// §16.5.1: a cell that a variable select names for the first time
    /// once the samples are watched, whose entry holds its value now. Its
    /// entry stays after the index moves on, and `$sampled` and a site
    /// registered later read it, so it must not go stale: the cell is
    /// watched like the others when its writes are observable or may be
    /// made so now (`may_hook_waiter_signal` bounds the rebuilds that a
    /// select moving to a new cell at every slot would cost), and otherwise
    /// taken again at every slot.
    #[inline(never)]
    fn sva_watch_new_cell(&mut self, id: usize) {
        let nsig = self.signal_table.len();
        if id < nsig && (self.waiter_signal_hooked(id) || self.may_hook_waiter_signal()) {
            if !self.waiter_signal_hooked(id) {
                self.hook_waiter_signal(id);
            }
            if self.event_waiters.watch.len() < nsig {
                self.event_waiters.watch.resize(nsig, 0);
            }
            let f = &mut self.event_waiters.watch[id];
            *f = (*f & !event_waiters::QUEUED_SVA) | event_waiters::WATCH_SVA;
        } else {
            self.sva_preponed_retake.push(id);
        }
    }

    /// The value of cell `id`, in the signal table or the packed arena.
    pub(super) fn sva_cell_value(&self, id: usize) -> Option<Value> {
        if is_packed_id(id) {
            return Some(self.packed.read(id));
        }
        self.signal_table.get(id).cloned()
    }

    /// §16.5.1: rename the cells site `i`'s variable selects read, from
    /// their indices' values now, which are the sampled ones.
    #[inline(never)]
    pub(super) fn sva_sel_cells(&mut self, i: usize) {
        let sels = std::mem::take(&mut self.sva_sites[i].sels);
        let mut ids = std::mem::take(&mut self.sva_sites[i].sampled_ids);
        let mut names = std::mem::take(&mut self.sva_sites[i].sampled_names);
        ids.truncate(self.sva_sites[i].fixed);
        names.truncate(self.sva_sites[i].fixed_names);
        // No class context, as at a tick (`tick_sva_sites`).
        let this = std::mem::take(&mut self.this_stack);
        let cls = std::mem::take(&mut self.class_context_stack);
        for (e, dims) in &sels {
            // An element of a 1-D array, the shape of nearly every select:
            // its cell by arithmetic.
            if let (Some((first, lo, hi)), Some((_, idx))) = (*dims, Self::sva_elem(e)) {
                let i = self.eval_expr(idx);
                if let Some(i) = i.to_i64().filter(|_| !i.has_xz())
                    && (lo..=hi).contains(&i)
                {
                    ids.push(first + (i - lo) as usize);
                }
                continue;
            }
            self.sva_cells_with_names(e, &mut ids, &mut names);
        }
        self.this_stack = this;
        self.class_context_stack = cls;
        self.sva_sites[i].sels = sels;
        self.sva_sites[i].sampled_ids = ids;
        self.sva_sites[i].sampled_names = names;
    }

    /// The array and the index of `mem[k]`, or of a part-select of it.
    pub(super) fn sva_elem(e: &Expression) -> Option<(&HierarchicalIdentifier, &Expression)> {
        match &e.kind {
            ExprKind::RangeSelect(bx_range_select9) => { let expr = &bx_range_select9.expr; Self::sva_elem(expr) },
            ExprKind::Index { expr, index } => match &expr.kind {
                ExprKind::Ident(h) => Some((h, index)),
                _ => None,
            },
            _ => None,
        }
    }

    /// §16.6: a sampled queue/dynamic-array element shall continue to
    /// exist until evaluation completes, even if the array was deleted or
    /// resized after sampling. The element cell alone is not enough: the
    /// read is bounds-checked against the live size, so raise the size to
    /// cover `name`'s index for the evaluation and record the live size
    /// in `sizes` for restore. An associative element deleted after
    /// sampling is likewise re-inserted with its sampled value, recorded
    /// in `assoc` for restore.
    fn sva_keep_sampled_element(
        &mut self,
        name: &str,
        pre: &Value,
        sizes: &mut Vec<(String, u64)>,
        assoc: &mut Vec<(String, String, Option<Value>)>,
    ) {
        let Some((base, rest)) = name.rsplit_once('[') else {
            return;
        };
        let Some(canon) = rest.strip_suffix(']') else {
            return;
        };
        if self.has_queue_var(base) || self.has_dynamic_array(base) {
            if let Ok(idx) = canon.parse::<i64>()
                && idx >= 0
            {
                let need = idx as u64 + 1;
                let live = self.get_queue_size(base);
                if live < need {
                    if !sizes.iter().any(|(b, _)| b == base) {
                        sizes.push((base.to_string(), live));
                    }
                    self.set_queue_size(base, need);
                }
            }
        } else if self.is_associative_array(base) {
            if !assoc.iter().any(|(b, c, _)| b == base && c == canon) {
                let live = self.assoc_get_by_canon(base, canon);
                assoc.push((base.to_string(), canon.to_string(), live));
            }
            self.assoc_set_by_canon(base, canon, pre.clone());
        }
    }

    /// Undo `sva_keep_sampled_element`: remove re-inserted associative
    /// elements that were absent live, then shrink raised sizes back.
    fn sva_restore_sampled_elements(
        &mut self,
        sizes: Vec<(String, u64)>,
        assoc: Vec<(String, String, Option<Value>)>,
    ) {
        for (base, canon, live) in assoc.into_iter().rev() {
            if let Some(v) = live {
                self.assoc_set_by_canon(&base, &canon, v);
            } else if let Some(ak) = self.assoc_key_from_canon(&base, &canon) {
                self.assoc_delete_key(&base, &ak);
            }
        }
        for (base, live) in sizes.into_iter().rev() {
            self.set_queue_size(&base, live);
        }
    }

    /// Swap in the Preponed sample for each `id` that has one cached; returns
    /// the saved live values for `restore_preponed`.
    pub(super) fn install_preponed(
        &mut self,
        ids: &[usize],
    ) -> (
        Vec<(usize, Value)>,
        Vec<(String, u64)>,
        Vec<(String, String, Option<Value>)>,
    ) {
        let mut saved: Vec<(usize, Value)> = Vec::new();
        let mut sizes: Vec<(String, u64)> = Vec::new();
        let mut assoc: Vec<(String, String, Option<Value>)> = Vec::new();
        for &id in ids {
            // §16.6: keep a sampled collection element in existence for
            // the evaluation even when its cell needs no swap below.
            if let Some(pre) = self.sva_preponed.get(&id).cloned() {
                let name = self.name_for_id(id).to_string();
                if name.ends_with(']') {
                    self.sva_keep_sampled_element(&name, &pre, &mut sizes, &mut assoc);
                }
            }
            // A watched cell not written since the slot began holds its
            // sample already.
            if self.sva_preponed_watched
                && self
                    .event_waiters
                    .watch
                    .get(id)
                    .is_some_and(|f| f & event_waiters::WATCH_SVA != 0)
            {
                continue;
            }
            // Only cells of the signal table or the packed arena are sampled.
            if let Some(pre) = self.sva_preponed.get(&id) {
                let pre = pre.clone();
                if id < self.signal_table.len() {
                    saved.push((id, std::mem::replace(&mut self.signal_table[id], pre)));
                } else {
                    // Past a `force` too: a forced cell's value can change
                    // within the slot like any other.
                    saved.push((id, self.packed.read(id)));
                    self.packed.put_value(id, &pre);
                }
            }
        }
        (saved, sizes, assoc)
    }

    /// Restore the live values swapped out by `install_preponed`.
    pub(super) fn restore_preponed(
        &mut self,
        saved: (
            Vec<(usize, Value)>,
            Vec<(String, u64)>,
            Vec<(String, String, Option<Value>)>,
        ),
    ) {
        let (saved, sizes, assoc) = saved;
        for (id, v) in saved.into_iter().rev() {
            if id < self.signal_table.len() {
                self.signal_table[id] = v;
                self.sync_mirror(id);
            } else {
                self.packed.put_value(id, &v);
            }
        }
        self.sva_restore_sampled_elements(sizes, assoc);
    }

    /// §8.9, §16.5.1: add to `out` the storage name of every static class
    /// property that `e` reads (`C::p`, `C#(args)::p`, `obj.p`, a bare `p` in
    /// a method of its class), or of each element of one that is an array or a
    /// queue. A static property is no signal, so its Preponed sample is kept
    /// under that name in `sva_preponed_names`.
    pub(super) fn sampled_static_names(&self, e: &Expression, out: &mut Vec<String>) {
        super::elaborate::for_each_sub_expr(e, &mut |x| {
            if let ExprKind::Ident(h) = &x.kind
                && let Some(seg) = h.path.first()
                && seg.name.name.starts_with("@sample_vif:")
            {
                out.push(seg.name.name.clone());
            }
        });
        if self.class_member_names().static_or_param.is_empty() {
            return;
        }
        super::elaborate::for_each_sub_expr(e, &mut |x| {
            let key = self.static_vif_key(x).or_else(|| {
                // A member of a static struct property may be parsed as part
                // of the name (`C::st.a`), and so may a select of it.
                let ExprKind::Ident(h) = &x.kind else {
                    return None;
                };
                let mut head = (**h).clone();
                while !head.path.is_empty() {
                    if let Some(last) = head.path.last_mut() {
                        last.selects.clear();
                    }
                    head.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    head.cached_resolved_name = crate::ast::cache::NameCache::new();
                    let owner = Expression::new(ExprKind::Ident(Box::new(head.clone())), x.span);
                    if let Some(k) = self.static_vif_key(&owner) {
                        return Some(k);
                    }
                    head.path.pop();
                }
                None
            });
            let Some(key) = key else {
                return;
            };
            if let Some(dims) = self.static_class_array_dims(&key) {
                let mut names = vec![key];
                for (l, r) in dims {
                    names = names
                        .iter()
                        .flat_map(|n| {
                            (l.min(r)..=l.max(r)).map(move |i| Self::name_with_index(n, i))
                        })
                        .collect();
                }
                out.extend(names);
            } else if self.has_queue_var(&key) || self.has_dynamic_array(&key) {
                let size = self.get_queue_size(&key) as i64;
                out.extend((0..size).map(|i| Self::name_with_index(&key, i)));
            } else if self.is_associative_array(&key) {
                let keys = self.assoc_top_level_keys(&key);
                out.extend(keys.into_iter().map(|k| format!("{key}[{k}]")));
            } else {
                out.push(key);
            }
        });
    }

    /// The static class property whose storage name is `key`, as an
    /// expression that reads it from any scope.
    pub(super) fn static_key_expression(
        key: &str,
        span: crate::ast::Span,
    ) -> Option<Expression> {
        let (cls, prop) = key.rsplit_once("::")?;
        let ident = |name: &str| crate::ast::Identifier { name: name.to_string(), span };
        let (base, args) = match cls.split_once('#') {
            Some((base, sig)) => (base, Some(sig.to_string())),
            None => (cls, None),
        };
        let class = crate::ast::expr::HierPathSegment {
            name: ident(base),
            selects: Vec::new(),
            scoped: false,
        };
        let mut head = Self::hier_ident_expr(vec![class], span);
        if let Some(type_args_text) = args {
            head = Expression::new(
                ExprKind::Specialization(Box::new(crate::ast::expr::SpecializationData {
                    base: Box::new(head),
                    type_args_text,
                })),
                span,
            );
        }
        Some(Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(head),
                member: ident(prop.split('[').next()?),
                scoped: true,
            })),
            span,
        ))
    }

    /// §16.9.3: sample the static properties `names` from the next time slot
    /// on, those that no slot samples yet: a `$sampled` in a method of a
    /// parameterized class reads the ones of a specialization that is only
    /// known when it runs.
    pub(super) fn sample_statics_from_now(&mut self, names: &[String], span: crate::ast::Span) {
        for name in names {
            if !name.contains("::") || self.sva_preponed_names.contains_key(name.as_str()) {
                continue;
            }
            if let Some(e) = Self::static_key_expression(name, span) {
                self.proc_sampled_dyn.push((e, String::new()));
                self.proc_sampled = true;
            }
        }
    }

    /// The value now of `name`, a name `sva_preponed_names` holds: a static
    /// class property's storage key or a collection element.
    pub(super) fn sampled_name_value(&mut self, name: &str) -> Option<Value> {
        if let Some(path) = name.strip_prefix("@sample_vif:") {
            let (var, member) = path.split_once(':')?;
            let instance = self.iface_alias_for(var)?;
            return self.get_signal_value_by_name(&format!("{instance}.{member}"));
        }
        if !name.ends_with(']')
            && let Some((cls, prop)) = name.rsplit_once("::")
        {
            if !self.class_statics.contains_key(name) {
                // Not read yet, so its initializer has not been stored.
                // `C#args::p` (`spec_member_key`).
                let (base, spec) = match cls.split_once('#') {
                    Some((base, sig)) => (base, Some((base.to_string(), sig.to_string()))),
                    None => (cls, None),
                };
                let saved = std::mem::replace(&mut self.current_spec, spec);
                self.class_static_get(base, prop);
                self.current_spec = saved;
            }
            if let Some(v) = self.class_statics.get(name) {
                return Some(v.clone());
            }
        }
        self.get_signal_value_by_name(name)
    }

    /// Swap in the Preponed sample for each named collection element; returns
    /// the saved live values for `restore_preponed_names`.
    pub(super) fn install_preponed_names(
        &mut self,
        names: &[String],
    ) -> (Vec<(String, Option<Value>)>, Vec<(String, u64)>) {
        self.sva_sample_depth += 1;
        if self.sva_preponed_names.is_empty() || names.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let mut saved: Vec<(String, Option<Value>)> = Vec::new();
        let mut sizes: Vec<(String, u64)> = Vec::new();
        let mut assoc: Vec<(String, String, Option<Value>)> = Vec::new();
        for name in names {
            if let Some(pre) = self.sva_preponed_names.get(name).cloned() {
                // §16.6: as in `install_preponed`, keep the sampled
                // queue/dynamic element in existence; the associative
                // case is handled by the swap below.
                if name
                    .rsplit_once('[')
                    .is_some_and(|(base, _)| self.has_queue_var(base) || self.has_dynamic_array(base))
                {
                    self.sva_keep_sampled_element(name, &pre, &mut sizes, &mut assoc);
                }
                if let Some(live) = self.class_statics.get(name).cloned() {
                    self.class_statics.insert(name.clone(), pre);
                    saved.push((name.clone(), Some(live)));
                } else if name.ends_with(']')
                    && let Some((base, rest)) = name.rsplit_once('[')
                    && self.is_associative_array(base)
                {
                    let canon = &rest[..rest.len() - 1];
                    let live = self.assoc_get_by_canon(base, canon);
                    saved.push((name.clone(), live));
                    self.assoc_set_by_canon(base, canon, pre);
                } else {
                    let live = self.sig_get(name).cloned();
                    saved.push((name.clone(), live));
                    self.sig_insert(name.clone(), pre);
                }
            }
        }
        (saved, sizes)
    }

    /// Restore the live named collection elements swapped out by `install_preponed_names`.
    pub(super) fn restore_preponed_names(
        &mut self,
        saved: (Vec<(String, Option<Value>)>, Vec<(String, u64)>),
    ) {
        self.sva_sample_depth -= 1;
        let (saved, sizes) = saved;
        for (name, v) in saved.into_iter().rev() {
            if let Some(live) = v.as_ref().filter(|_| self.class_statics.contains_key(&name)) {
                self.class_statics.insert(name, live.clone());
            } else if name.ends_with(']')
                && let Some((base, rest)) = name.rsplit_once('[')
                && self.is_associative_array(base)
            {
                let canon = &rest[..rest.len() - 1];
                if let Some(v) = v {
                    self.assoc_set_by_canon(base, canon, v);
                } else if let Some(ak) = self.assoc_key_from_canon(base, canon) {
                    self.assoc_delete_key(base, &ak);
                }
            } else if let Some(v) = v {
                self.sig_insert(name, v);
            } else {
                self.sig_remove(&name);
            }
        }
        self.sva_restore_sampled_elements(sizes, Vec::new());
    }

    // Inlined, so a time slot of a design without assertions pays only the
    // two tests below.
    #[inline(always)]
    pub(super) fn tick_sva_sites(&mut self) {
        if self.finished {
            return;
        }
        if self.sva_sites.is_empty() {
            return;
        }
        // Concurrent assertions live in modules and interfaces (§16.14),
        // never in a class: evaluate them without the class context the last
        // process left behind, whose `this` made every signal read in a
        // property probe the object's members first.
        let saved_this = std::mem::take(&mut self.this_stack);
        let saved_cls = std::mem::take(&mut self.class_context_stack);
        self.finish_action_sampled_watches();
        self.tick_sva_sites_inner();
        // §16.13.6: `triggered` is set in the Observed region, after the
        // Preponed sampler: correct this slot's samples that read it.
        if !self.sampled_watches.is_empty() {
            self.refresh_triggered_samples();
        }
        self.this_stack = saved_this;
        self.class_context_stack = saved_cls;
    }

    /// §4.4.2: the Observed region of a delta. It follows the whole active
    /// region set, the Post-NBA cbReadWriteSynch routines included, so with
    /// a cbNBASynch or cbReadWriteSynch due in this slot `sva_post_nba`
    /// finishes that set first; inside it, a delta's Observed region only
    /// records clock events. Inline in both callers, so a design without
    /// assertions pays one emptiness check per delta.
    #[inline(always)]
    pub(super) fn sva_observed(&mut self) {
        self.sva_observed_part(false);
    }

    /// The same for the sites clocked by a clocking input (§16.13), once the
    /// clocking blocks have sampled and the processes their samples woke have
    /// run (§14.13).
    pub(super) fn sva_observed_samples(&mut self) {
        if self.sva_clocked_by_sample {
            self.sva_observed_part(true);
        }
    }

    fn sva_observed_part(&mut self, samples: bool) {
        if self.sva_sites.is_empty() {
            return;
        }
        let saved = std::mem::replace(&mut self.sva_tick_samples, samples);
        if self.sva_post_nba_busy || self.vpi_synch_due() {
            self.sva_post_nba();
        } else {
            self.tick_sva_sites();
        }
        self.sva_tick_samples = saved;
    }

    /// Record the assertion clocks' events now, for a tick deferred until
    /// the slot's due cbReadWriteSynch routines have run (`sva_post_nba`): an
    /// edge such a routine moves back still starts its attempts.
    pub(super) fn note_sva_edges(&mut self) {
        if self.finished || self.sva_sites.is_empty() {
            return;
        }
        let saved_this = std::mem::take(&mut self.this_stack);
        let saved_cls = std::mem::take(&mut self.class_context_stack);
        self.sva_note_edges();
        self.this_stack = saved_this;
        self.class_context_stack = saved_cls;
    }

    /// Mark each site whose clock event happened since the last call, with
    /// its `iff` guard checked then.
    ///
    /// §16.5, #1654: no clock event without a clock that moved. The pass
    /// visits the sites on the clock cells that moved since the last pass
    /// (`SvaScan`), the sites with a clock that has no cell, and those whose
    /// `disable iff` is looked at between ticks; any other site would find
    /// its clocks unmoved and do nothing. A site evaluated in the pass that
    /// can run a call has the cells read again, so a clock it moves reaches
    /// the later sites in the same pass, as when every site was visited.
    /// While VPI assertion callbacks are on, which can move a clock from any
    /// site's cancel, every site is visited.
    pub(super) fn sva_note_edges(&mut self) {
        if self.vpi_assert_on {
            self.sva_scan.built = None;
            self.sva_edge_counts[0] += self.sva_sites.len() as u64;
            for i in 0..self.sva_sites.len() {
                if self.sva_sites[i].by_sample != self.sva_tick_samples {
                    continue;
                }
                self.sva_note_site(i);
            }
            return;
        }
        let mut visit = std::mem::take(&mut self.sva_scan.visit);
        visit.clear();
        self.sva_scan_prepare(&mut visit);
        let mut k = 0;
        while k < visit.len() {
            let i = visit[k];
            k += 1;
            if self.sva_sites[i].by_sample != self.sva_tick_samples {
                continue;
            }
            self.sva_note_site(i);
            if self.sva_scan.writes[i] {
                self.sva_scan_moved_since(&mut visit, k, i);
            }
        }
        self.sva_edge_counts[0] += visit.len() as u64;
        self.sva_scan.visit = visit;
    }

    /// One site of `sva_note_edges`.
    fn sva_note_site(&mut self, i: usize) {
        if self.sva_sites[i].future.is_some() {
            self.sva_note_future_edge(i);
        }
        // §16.5: no clock event without a clock that moved. A scalar
        // clock cell whose bit is the one the site saw last cannot have
        // an edge or a change, and its `iff` is not looked at (#1654).
        let site = &self.sva_sites[i];
        if site
            .events
            .iter()
            .chain(site.sub_clocks.iter().flatten())
            .all(|e| self.sva_clock_cell_unmoved(e))
        {
            if !site.quiet_disable || !site.idle() {
                self.sva_cancel_disabled(i);
            }
            return;
        }
        self.sva_edge_counts[1] += 1;
        let mut events = std::mem::take(&mut self.sva_sites[i].events);
        let mut mask = u64::from(self.sva_events_fired(&mut events));
        self.sva_sites[i].events = events;
        // §16.13: each clock of a multiclocked sequence keeps its own
        // previous value, whichever of them ticked.
        if !self.sva_sites[i].sub_clocks.is_empty() {
            let mut subs = std::mem::take(&mut self.sva_sites[i].sub_clocks);
            for (k, ev) in subs.iter_mut().enumerate() {
                if self.sva_events_fired(ev) {
                    mask |= 1u64 << (k + 1);
                }
            }
            self.sva_sites[i].sub_clocks = subs;
        }
        let fired = mask != 0;
        if !fired {
            let site = &self.sva_sites[i];
            if !site.quiet_disable || !site.idle() {
                self.sva_cancel_disabled(i);
            }
            return;
        }
        self.sva_sites[i].fired = true;
        self.sva_sites[i].clk_mask |= mask;
        self.sva_owed = true;
        self.sva_scan.fired.push(i);
    }

    /// The sites `sva_note_edges` visits, in index order, into `visit`; the
    /// index is extended for the sites registered since the last pass (which
    /// are visited) or built again with every site visited.
    fn sva_scan_prepare(&mut self, visit: &mut Vec<usize>) {
        let n = self.sva_sites.len();
        let from = match self.sva_scan.built {
            Some((m, g)) if g == self.sva_sites_gen && m <= n => m,
            _ => {
                let mut fresh = SvaScan {
                    visit: std::mem::take(&mut self.sva_scan.visit),
                    ..SvaScan::default()
                };
                // The tick of a site recorded before the rebuild still waits.
                fresh.fired = std::mem::take(&mut self.sva_scan.fired);
                self.sva_scan = fresh;
                0
            }
        };
        for j in from..n {
            self.sva_scan_add_site(j);
            visit.push(j);
        }
        self.sva_scan.built = Some((n, self.sva_sites_gen));
        let scan = &mut self.sva_scan;
        for (k, cell) in scan.cells.iter_mut().enumerate() {
            let now = self.signal_table[cell.0].get_bit_code(cell.1);
            if now != cell.2 {
                cell.2 = now;
                visit.extend_from_slice(&scan.cell_sites[k]);
            }
        }
        visit.extend_from_slice(&scan.every);
        visit.extend_from_slice(&scan.loud);
        let flags = &scan.busy_flag;
        scan.busy.retain(|&i| flags[i]);
        visit.extend_from_slice(&scan.busy);
        visit.sort_unstable();
        visit.dedup();
    }

    /// Index site `j` (`SvaScan`).
    fn sva_scan_add_site(&mut self, j: usize) {
        let site = &self.sva_sites[j];
        let scan = &mut self.sva_scan;
        // §16.13: the ordinary pass may already have recorded a clock
        // transition before the sampled-input pass visits a mixed site.
        // Recheck that site's own previous values in the latter pass.
        let mut every = site.future.is_some() || site.by_sample;
        let mut writes = site.future.is_some()
            || site
                .disable
                .as_ref()
                .is_some_and(|g| !Self::sva_expr_pure(g));
        for e in site.events.iter().chain(site.sub_clocks.iter().flatten()) {
            match e.scalar_clock_id {
                Some(id) => {
                    let key = (id, e.scalar_clock_bit.unwrap_or(0) as usize);
                    let k = *scan.cell_of.entry(key).or_insert_with(|| {
                        scan.cells.push((key.0, key.1, SVA_CELL_UNSEEN));
                        scan.cell_sites.push(Vec::new());
                        scan.cells.len() - 1
                    });
                    if scan.cell_sites[k].last() != Some(&j) {
                        scan.cell_sites[k].push(j);
                    }
                }
                None => {
                    every = true;
                    writes |= !Self::sva_expr_pure(&e.event.expr);
                }
            }
            writes |= e
                .event
                .iff
                .as_ref()
                .is_some_and(|g| !Self::sva_expr_pure(g));
        }
        if every {
            scan.every.push(j);
        }
        // `sva_cancel_disabled` does nothing for a site with no guard and no
        // remembered result.
        if !site.quiet_disable && (site.disable.is_some() || site.guard_memo.is_some()) {
            scan.loud.push(j);
        }
        scan.writes.push(writes);
        let busy = !site.idle();
        scan.busy_flag.push(busy);
        if busy {
            scan.busy.push(j);
        }
    }

    /// A call run at site `i` may have moved a clock cell: the sites after
    /// `i` on a cell that moved since the pass began join `visit` from `k`.
    /// The cell is marked unseen, so the next pass visits all its sites,
    /// those before `i` among them, which have not seen the move.
    fn sva_scan_moved_since(&mut self, visit: &mut Vec<usize>, k: usize, i: usize) {
        let scan = &mut self.sva_scan;
        let mut more = Vec::new();
        for (c, cell) in scan.cells.iter_mut().enumerate() {
            let now = self.signal_table[cell.0].get_bit_code(cell.1);
            if now != cell.2 {
                cell.2 = SVA_CELL_UNSEEN;
                more.extend(scan.cell_sites[c].iter().copied().filter(|&j| j > i));
            }
        }
        if !more.is_empty() {
            let mut tail = visit.split_off(k);
            tail.extend(more);
            tail.sort_unstable();
            tail.dedup();
            visit.extend(tail);
        }
    }

    /// Whether evaluating `e` runs no call and assigns nothing: reads,
    /// operators and selects (§11.3).
    fn sva_expr_pure(e: &Expression) -> bool {
        use crate::ast::expr::UnaryOp as U;
        let mut pure = true;
        Self::walk_operands(e, &mut |x| {
            pure &= match &x.kind {
                ExprKind::Number(_)
                | ExprKind::StringLiteral(_)
                | ExprKind::Ident(_)
                | ExprKind::Binary { .. }
                | ExprKind::Conditional { .. }
                | ExprKind::Concatenation(_)
                | ExprKind::Replication(_)
                | ExprKind::Inside(_)
                | ExprKind::MemberAccess(_)
                | ExprKind::Index { .. }
                | ExprKind::RangeSelect(_)
                | ExprKind::Range(..)
                | ExprKind::Paren(_) => true,
                ExprKind::Unary { op, .. } => {
                    !matches!(op, U::PreIncr | U::PreDecr | U::PostIncr | U::PostDecr)
                }
                ExprKind::SystemCall(call) => call.name == SVA_SIG_MARKER,
                _ => false,
            };
        });
        pure
    }

    /// The sites `tick_sva_sites_inner` steps, in index order: those whose
    /// clock event is recorded, those every pass visits and those that may
    /// have something in flight. Any other site would only skip. `None`
    /// while the index does not cover every site (one registered during the
    /// edge pass, by a sequence end point read for the first time): then
    /// all are stepped, and the next pass builds the index again with every
    /// site visited, as the attempts this tick starts are not in
    /// `SvaScan::busy`.
    fn sva_tick_order(&mut self) -> Option<Vec<usize>> {
        let fired = std::mem::take(&mut self.sva_scan.fired);
        match self.sva_scan.built {
            Some((m, g)) if m == self.sva_sites.len() && g == self.sva_sites_gen => {}
            _ => {
                self.sva_scan.built = None;
                return None;
            }
        }
        let mut order = fired;
        order.extend_from_slice(&self.sva_scan.every);
        let flags = &self.sva_scan.busy_flag;
        order.extend(self.sva_scan.busy.iter().copied().filter(|&i| flags[i]));
        order.sort_unstable();
        order.dedup();
        Some(order)
    }

    /// After a tick: whether each stepped site may still have something in
    /// flight (`SvaScan::busy`).
    fn sva_scan_note_busy(&mut self, order: &[usize]) {
        for &i in order {
            if i < self.sva_scan.busy_flag.len() {
                self.sva_scan_set_busy(i, !self.sva_sites[i].idle());
            }
        }
    }

    fn sva_scan_set_busy(&mut self, i: usize, busy: bool) {
        let scan = &mut self.sva_scan;
        if busy && !scan.busy_flag[i] {
            scan.busy.push(i);
        }
        scan.busy_flag[i] = busy;
    }

    pub(super) fn tick_sva_sites_inner(&mut self) {
        // §16.14.6.2: the procedural instances queued so far mature (no
        // flush point can drop them any more); each starts an attempt at the
        // next tick of its leading clock.
        if !self.sva_proc_pending.is_empty() {
            for (idx, _, env) in std::mem::take(&mut self.sva_proc_pending) {
                if let Some(site) = self.sva_sites.get_mut(idx) {
                    site.matured.push(env);
                    if idx < self.sva_scan.busy_flag.len() {
                        self.sva_scan_set_busy(idx, true);
                    }
                }
            }
        }
        // The clock events since the last call, and those a deferred tick
        // recorded (`note_sva_edges`).
        self.sva_note_edges();
        self.sva_owed = false;
        // Use indices so we can call &mut self methods inside the loop
        // without holding a borrow on self.sva_sites. The sites any of whose
        // steps below can do something (`sva_tick_order`), or all of them.
        let order = self.sva_tick_order();
        let steps = order.as_ref().map_or(self.sva_sites.len(), Vec::len);
        for k in 0..steps {
            let i = order.as_ref().map_or(k, |o| o[k]);
            if self.finished {
                break;
            }
            if self.sva_sites[i].by_sample != self.sva_tick_samples {
                continue;
            }
            if self.sva_sites[i].future.is_some() {
                self.sva_run_deferred(i);
                if self.finished {
                    break;
                }
            }
            // Only the sites whose clock event was recorded tick. The others
            // check their asynchronous abort conditions (§16.12.14).
            let fired = std::mem::take(&mut self.sva_sites[i].fired);
            // §16.13: a tick of only a later clock of a multiclocked
            // sequence moves the attempts in flight and starts none.
            let mut clk_mask = std::mem::take(&mut self.sva_sites[i].clk_mask);
            let multiclock = !self.sva_sites[i].sub_clocks.is_empty();
            // §16.14.6: an instance maturing in a time step whose tick has
            // passed (one queued after a `#0`) starts its attempt at that
            // tick; the attempts in flight have taken it already.
            let late = !fired
                && !self.sva_sites[i].matured.is_empty()
                && self.sva_sites[i].tick_time == Some(self.time);
            if late {
                // That tick was the leading clock's.
                clk_mask |= 1;
            }
            let lead = !multiclock || clk_mask & 1 != 0;
            if !fired && !late {
                if self.sva_sites[i].async_abort
                    && !self.sva_sites[i].attempts.is_empty()
                    && self.sva_sites[i].future.is_none()
                {
                    self.sva_abort_step_site(i);
                }
                continue;
            }
            self.sva_sites[i].tick_time = Some(self.time);
            if !self.sva_sites[i].seq_reads.is_empty() {
                self.seq_note_reader_tick(i);
            }
            let node = self.sva_sites[i].node.clone();
            // §16.12.14: attempts an abort settled since the last tick come
            // first; a `disable iff` at this tick does not reach them.
            let (settled, settled_meta) = if late {
                (Vec::new(), Vec::new())
            } else {
                (
                    std::mem::take(&mut self.sva_sites[i].settled),
                    std::mem::take(&mut self.sva_sites[i].settled_meta),
                )
            };
            // LRM §16.5.1: the referenced-signal ids whose Preponed samples
            // this fire's predicates must read through the sampled-value overlay.
            let sampled_ids = std::mem::take(&mut self.sva_sites[i].sampled_ids);
            let sampled_names = std::mem::take(&mut self.sva_sites[i].sampled_names);
            let prev_active = self.active_sva_site.replace(i);
            let prev_activation_scope = self.activation_scope.borrow().clone();
            *self.activation_scope.borrow_mut() = Some(self.sva_sites[i].scope.clone());
            // LRM §16.9.3: refresh the past-value snapshots BEFORE anything
            // evaluates, so `$past(<sig>)` in a consequent that comes due
            // this tick reads the previous cycle's sample too. A late start
            // reads the ones its tick took.
            if !late && lead {
                self.refresh_sva_past_snapshots(i, &sampled_ids);
            }
            // On a sampling edge, refresh sampled-value history before
            // evaluating a disable condition that refers to that history.
            if self.sva_cancel_disabled(i) {
                self.sva_sites[i].sampled_ids = sampled_ids;
                self.sva_sites[i].sampled_names = sampled_names;
                self.sva_report_outcomes(i, settled, settled_meta);
                self.active_sva_site = prev_active;
                *self.activation_scope.borrow_mut() = prev_activation_scope;
                continue;
            }
            if self.sva_sites[i].future.is_some() {
                let mask = multiclock.then_some(clk_mask);
                self.sva_defer_tick(i, &sampled_ids, &sampled_names, mask, lead, late);
                self.sva_sites[i].sampled_ids = sampled_ids;
                self.sva_sites[i].sampled_names = sampled_names;
                self.active_sva_site = prev_active;
                *self.activation_scope.borrow_mut() = prev_activation_scope;
                continue;
            }
            let new_meta = SvaAttemptMeta {
                start_time: self.time,
                clock_steps: 0,
                locals: None,
            };
            // Attempts restored from a checkpoint have no meta; pad into
            // lockstep before pushing the tick's new attempts.
            let n = self.sva_sites[i].attempts.len();
            if self.sva_sites[i].attempt_meta.len() != n {
                let padded = self.sva_take_meta(i, n);
                self.sva_sites[i].attempt_meta = padded;
            }
            // §20.12 Off/Kill: no new attempt; those in flight go on.
            // A sequence monitor (#1717, kind 3) always starts a fresh
            // attempt each clock tick: `$assertoff`/`$assertkill` all concern
            // assertions, not sequence evaluation.
            let is_monitor = self.sva_sites[i].kind == 3;
            let starts = is_monitor || !self.assert_ctl_on || self.sva_site_ctl(i).enabled();
            let mut started = 0usize;
            if self.sva_sites[i].procedural && lead {
                // §16.14.6: one attempt per matured instance, none
                // otherwise, starting at the leading clock's tick — a
                // tick of only a later clock of a multiclocked property
                // (§16.13) moves attempts in flight and starts none, so
                // the matured instances wait for the leading tick.
                for env in std::mem::take(&mut self.sva_sites[i].matured) {
                    if starts {
                        let st = Self::sva_new_state(&node, &env);
                        let mut meta = new_meta.clone();
                        // §16.14.6.1: the action blocks read the automatic
                        // variables as the instance captured them.
                        let captured = &self.sva_sites[i].captured;
                        if !captured.is_empty() {
                            meta.locals = Some(std::rc::Rc::new(
                                captured
                                    .iter()
                                    .filter_map(|(k, n)| env.get(*k).map(|v| (n.clone(), v.clone())))
                                    .collect(),
                            ));
                        }
                        self.sva_sites[i].attempts.push(st);
                        self.sva_sites[i].attempt_meta.push(meta);
                        started += 1;
                    }
                }
            } else if starts && lead {
                let st = Self::sva_new_state(&node, &self.sva_sites[i].lv_init);
                self.sva_sites[i].attempts.push(st);
                self.sva_sites[i].attempt_meta.push(new_meta.clone());
                started = 1;
            }
            // IEEE 1800-2017 Clause 39: report Start where a new attempt is
            // pushed, before advancing it, so Kill/Reset in the callback can
            // discard even a single-cycle attempt.
            if self.vpi_assert_on && !is_monitor {
                for _ in 0..started {
                    self.vpi_assert_fire(i, vpi_assert::CB_START, new_meta.start_time);
                }
            }
            let saved = self.install_preponed(&sampled_ids);
            let saved_names = self.install_preponed_names(&sampled_names);
            // A late start steps only the attempts it started (the last ones;
            // a Kill or Reset from a start callback may have dropped them):
            // the older ones took this tick's step already, and stay where
            // assertion controls reach them.
            let skip = if late {
                self.sva_sites[i].attempts.len().saturating_sub(started)
            } else {
                0
            };
            let mut results: Vec<SvaOutcome> = settled;
            let mut result_meta: Vec<SvaAttemptMeta> = settled_meta;
            result_meta.resize(results.len(), new_meta);
            let mask = multiclock.then_some(clk_mask);
            self.sva_step_attempts(i, &node, mask, skip, &mut results, &mut result_meta);
            self.restore_preponed_names(saved_names);
            self.restore_preponed(saved);
            self.sva_sites[i].sampled_ids = sampled_ids;
            self.sva_sites[i].sampled_names = sampled_names;
            // IEEE 1800-2017 Clause 39: with stepping enabled, report attempts
            // still in flight after advancing; `sva_report_outcomes` reports
            // the ones it decided.
            if self.vpi_assert_on && !is_monitor {
                self.vpi_assert_fire_steps(i, skip);
            }
            if is_monitor {
                if results.contains(&SvaOutcome::Pass) {
                    // A body that compiled to no plain sequence recorded
                    // no valuations in `sva_step_attempts`; the end
                    // itself still counts.
                    if self.sva_sites[i]
                        .seq_endpoint
                        .as_ref()
                        .is_some_and(|ep| ep.last_end != Some(self.time))
                    {
                        self.seq_endpoint_record(i, vec![Vec::new()]);
                    }
                    note_event_trigger();
                    let site = &mut self.sva_sites[i];
                    // Queue the event once per match tick (§16.9.5).
                    if let Some(name) = self.seq_monitor_names.get(&site.stat_key).cloned() {
                        self.seq_monitor_fired.push(name);
                        self.seq_monitor_wake = true;
                    }
                }
            } else {
                self.sva_report_outcomes(i, results, result_meta);
            }
            self.active_sva_site = prev_active;
            *self.activation_scope.borrow_mut() = prev_activation_scope;
        }
        if let Some(order) = order {
            self.sva_scan_note_busy(&order);
        }
        // §16.9.5 (#1717): fire sequence-monitor events after the loop so no
        // `&mut self` conflicts with the `sva_sites` borrows. Dedup so aliased
        // names fire once (a double toggle would cancel the `@(seq)` edge).
        if !self.seq_monitor_fired.is_empty() {
            self.seq_monitor_fired.sort_unstable();
            self.seq_monitor_fired.dedup();
            for name in std::mem::take(&mut self.seq_monitor_fired) {
                self.fire_named_event(&name);
            }
        }
    }

    /// Advance the attempts of site `i` by one tick: those that end go to
    /// `results` and `result_meta`, the others stay in flight. `clk_mask`:
    /// the clocks that ticked, for a multiclocked sequence. The first `skip`
    /// attempts took this tick's step already.
    pub(super) fn sva_step_attempts(
        &mut self,
        i: usize,
        node: &SvaNode,
        clk_mask: Option<u64>,
        skip: usize,
        results: &mut Vec<SvaOutcome>,
        result_meta: &mut Vec<SvaAttemptMeta>,
    ) {
        if let Some(mask) = clk_mask {
            self.sva_clk_mask = mask;
        }
        let mut attempts = std::mem::take(&mut self.sva_sites[i].attempts);
        let mut metas = self.sva_take_meta(i, attempts.len());
        let mut live: Vec<SvaState> = Vec::with_capacity(attempts.len());
        let mut live_meta: Vec<SvaAttemptMeta> = Vec::with_capacity(attempts.len());
        let all_matches = self.sva_sites[i].all_matches;
        for (k, (mut st, mut meta)) in attempts.drain(..).zip(metas.drain(..)).enumerate() {
            if k < skip {
                live.push(st);
                live_meta.push(meta);
                continue;
            }
            meta.clock_steps += 1;
            if all_matches {
                // §16.9.11: an empty match does not activate `triggered`
                // or `matched`, so an end-point site (and a standalone
                // sequence monitor) reports nonempty matches only, with
                // their local valuations (§16.10).
                let endpoint = self.sva_sites[i].seq_endpoint.is_some();
                let step = match (node, &mut st) {
                    (SvaNode::Seq(nfa, _), SvaState::Seq(run)) => Some(
                        self.sva_run_advance_ex(nfa, run, false, endpoint),
                    ),
                    _ => None,
                };
                if let Some((matched, alive)) = step {
                    if !matched.is_empty() {
                        if endpoint {
                            self.seq_endpoint_record(i, matched);
                        }
                        results.push(SvaOutcome::Pass);
                        result_meta.push(meta.clone());
                    }
                    if alive {
                        live.push(st);
                        live_meta.push(meta);
                    }
                    continue;
                }
            }
            match self.sva_advance(node, &mut st) {
                Some(r) => {
                    results.push(r);
                    result_meta.push(meta);
                }
                None => {
                    live.push(st);
                    live_meta.push(meta);
                }
            }
        }
        // §16.7: an attempt with a long legal delay remains live;
        // dropping it at a fixed queue depth changes assertion results.
        self.sva_clk_mask = u64::MAX;
        self.sva_sites[i].attempts = live;
        self.sva_sites[i].attempt_meta = live_meta;
    }

    /// The assertion API data (IEEE 1800-2017 Clause 39) of the `n` attempts
    /// in flight at site `i`, taken out of the site. An attempt without any
    /// (one restored from a checkpoint) starts now.
    pub(super) fn sva_take_meta(&mut self, i: usize, n: usize) -> Vec<SvaAttemptMeta> {
        let mut metas = std::mem::take(&mut self.sva_sites[i].attempt_meta);
        metas.resize(
            n,
            SvaAttemptMeta {
                start_time: self.time,
                clock_steps: 0,
                locals: None,
            },
        );
        metas
    }

    /// Tally the attempts of site `i` that ended, and run their actions.
    /// `metas` holds the attempts' assertion API data (IEEE 1800-2017
    /// Clause 39), in step with `results`.
    pub(super) fn sva_report_outcomes(
        &mut self,
        i: usize,
        results: Vec<SvaOutcome>,
        metas: Vec<SvaAttemptMeta>,
    ) {
        let span_key = self.sva_sites[i].stat_key;
        let site_loc = self.sva_sites[i].stat_loc;
        let site_kind = self.sva_sites[i].kind;
        for (k, r) in results.into_iter().enumerate() {
            // The callback comes before the action block, which may end the
            // simulation.
            // §16.14.6.1: the automatic variables this attempt's actions read.
            self.sva_action_locals = metas.get(k).and_then(|m| m.locals.clone());
            if self.vpi_assert_on {
                let start = metas.get(k).map_or(self.time, |m| m.start_time);
                let reason = match r {
                    SvaOutcome::Pass => vpi_assert::CB_SUCCESS,
                    SvaOutcome::Fail => vpi_assert::CB_FAILURE,
                    SvaOutcome::Vacuous => vpi_assert::CB_VACUOUS_SUCCESS,
                };
                if reason == vpi_assert::CB_FAILURE {
                    self.vpi_assert_fire(i, vpi_assert::CB_STEP_FAILURE, start);
                }
                self.vpi_assert_fire(i, reason, start);
            }
            match r {
                SvaOutcome::Pass => self.sva_tally(i, span_key, true),
                SvaOutcome::Fail => self.sva_tally(i, span_key, false),
                SvaOutcome::Vacuous => {
                    // #1885 / §16.14.8: a vacuous success is a bare implication
                    // (or followed/sequence) whose antecedent produced no
                    // match -- the reference reports it (runs the pass action)
                    // only when an explicit control enables vacuous pass actions
                    // ($assertpasson / $assertvacuouson), never by default, even
                    // though §20.11's literal default is that the enabled vacuous
                    // pass action runs.
                    let vac_enabled = self.assert_ctl_on
                        && self.sva_site_ctl(i).pass_action(true);
                    let stat =
                        self.assertion_stats
                            .entry(span_key)
                            .or_insert_with(|| AssertionStat {
                                kind: site_kind,
                                loc: Some(site_loc),
                                pass_count: 0,
                                fail_count: 0,
                            });
                    stat.kind = site_kind;
                    if site_kind != 2 && vac_enabled {
                        if self.coverage_control.record(&self.sva_sites[i].scope, span_key, true) { stat.pass_count = stat.pass_count.saturating_add(1); }
                        self.fire_sva_action(i, true, true);
                    }
                }
            }
        }
        self.sva_action_locals = None;
    }

    /// Collect bare-signal `$past` argument names into the site's
    /// snapshot ring, pushing this cycle's sampled value and trimming to a
    /// max depth. Each unique signal gets its own ring; index 0 = this
    /// cycle, index N = N cycles ago.
    pub(super) fn refresh_sva_past_snapshots(&mut self, site_idx: usize, sampled_ids: &[usize]) {
        const PAST_MAX_DEPTH: usize = 16;
        // Deduplicated at registration: a duplicate name would make ring[1]
        // another copy of the current cycle instead of the prior one.
        if self.sva_sites[site_idx].past_names.is_empty() {
            return;
        }
        let names = std::mem::take(&mut self.sva_sites[site_idx].past_names);
        for name in &names {
            // The sampled (Preponed) value when the site tracks the signal.
            let pre = self
                .signal_name_to_id
                .get(name.as_str())
                .copied()
                .filter(|id| sampled_ids.contains(id))
                .and_then(|id| self.sva_preponed.get(&id).cloned())
                .or_else(|| self.sva_preponed_names.get(name.as_str()).cloned());
            let v = pre
                .or_else(|| self.get_signal_value_by_name(name))
                .unwrap_or_else(|| Value::zero(32));
            let snaps = &mut self.sva_sites[site_idx].past_snapshots;
            let ring = match snaps.get_mut(name.as_str()) {
                Some(r) => r,
                None => snaps.entry(name.clone()).or_default(),
            };
            ring.push_front(v);
            while ring.len() > PAST_MAX_DEPTH {
                ring.pop_back();
            }
        }
        self.sva_sites[site_idx].past_names = names;
    }

    /// The `SVA_SIG_MARKER` read of the signal `h` names, when it names a
    /// whole signal of the table (not an array, a queue, an associative
    /// array or a string): resolved as `fast_signal_read` resolves it, and
    /// read as it reads the cell (`sva_signal_value`).
    fn sva_whole_signal_marker(
        &self,
        h: &HierarchicalIdentifier,
        span: Span,
    ) -> Option<Expression> {
        // §8.23, §14.13: a qualified property or clockvar cannot
        // be replaced by a module signal with the same last component.
        if h.path.iter().any(|s| s.scoped) {
            return None;
        }
        let name = self.resolve_hier_name(h).into_owned();
        if h.path.len() > 1 && !name.contains('.') {
            return None;
        }
        let &id = self.signal_name_to_id.get(name.as_str())?;
        if self.has_array_entry(&name)
            || self.has_array_2d_or_nd(&name)
            || self.has_dynamic_array(&name)
            || self.has_assoc_entry(&name)
            || self.string_signals.contains(&name)
        {
            return None;
        }
        Some(Self::sva_signal_marker(id, span))
    }

    /// The `SVA_SIG_MARKER` read of signal `id`.
    fn sva_signal_marker(id: usize, span: Span) -> Expression {
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: SVA_SIG_MARKER.to_string(),
                args: vec![Expression::new(
                    ExprKind::Number(Box::new(NumberLiteral::Integer {
                        size: None,
                        signed: false,
                        base: NumberBase::Decimal,
                        value: id.to_string(),
                        cached_val: crate::ast::cache::LiteralCache::new(None),
                    })),
                    span,
                )],
            })),
            span,
        )
    }

    /// §16.12, §23.3.3: a `disable iff` guard's whole reads of the parent
    /// nets that port connections pasted into the instance as rooted names
    /// (`$root.<parent>.<net>`, see core's `mark_actual_rooted`), as signal
    /// markers. When such a name's joined path is hierarchical (has a `.`)
    /// and names a table entry, `resolve_hier_name_slow` returns that path
    /// from every scope and at every time: the probes that depend on the
    /// running frame match bare identifiers only. The guard can then count
    /// as quiet (`sva_quiet_disable`) and keep its result while its cells
    /// hold (`SvaClockedSite::guard_memo`), as a guard of the instance's own
    /// names does. Only the operators of a quiet guard are walked; a
    /// selected or bare rooted name, or one that resolves to anything but
    /// its own path, stays a name, and the guard is then evaluated at every
    /// pass as before.
    fn sva_resolve_rooted_reads(&self, e: &mut Expression) {
        match &mut e.kind {
            ExprKind::Ident(h) => {
                if h.root != Some(crate::ast::expr::HierRoot::Root)
                    || h.path.iter().any(|s| !s.selects.is_empty())
                {
                    return;
                }
                let raw = h
                    .path
                    .iter()
                    .map(|s| s.name.name.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                if !raw.contains('.') || self.resolve_hier_name(h) != raw.as_str() {
                    return;
                }
                if let Some(marker) = self.sva_whole_signal_marker(h, e.span) {
                    *e = marker;
                }
            }
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                self.sva_resolve_rooted_reads(inner)
            }
            ExprKind::Binary { left, right, .. } => {
                if !has_pattern(right) {
                    self.sva_resolve_rooted_reads(left);
                }
                if !has_pattern(left) {
                    self.sva_resolve_rooted_reads(right);
                }
            }
            _ => {}
        }
    }

    /// Replace each plain signal read in a concurrent assertion's body with
    /// an `SVA_SIG_MARKER` read of its signal id, resolved once in the
    /// registering scope: the generic identifier path re-ran its class,
    /// local and interface probes on every clock of every assertion. The
    /// argument of a sampled-value function stays a name (its history is
    /// keyed by name), as does the base of a select.
    pub(super) fn sva_resolve_signals(&self, e: &mut Expression) {
        match &mut e.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.iter().any(|s| !s.selects.is_empty()) {
                    return;
                }
                if let Some(marker) = self.sva_whole_signal_marker(h, e.span) {
                    *e = marker;
                }
            }
            ExprKind::SystemCall(bx_system_call24) => {let (name, args) = (&mut bx_system_call24.name, &mut bx_system_call24.args);
                if matches!(
                    name.as_str(),
                    "$past" | "$rose" | "$fell" | "$stable" | "$changed" | "$sampled"
                ) {
                    return;
                }
                // The width or type of a cast (`W'(x)`) is read by name.
                let skip = usize::from(matches!(
                    name.as_str(),
                    "$__xz_size_cast" | "$__xz_named_cast" | "$__xz_type_cast"
                ));
                for a in args.iter_mut().skip(skip) {
                    self.sva_resolve_signals(a);
                }
            }
            // §16.10: the operand of a match item's `++` / `--` is an
            // lvalue (a local variable, or the actual a local output
            // formal flows out into), not a read: it stays a name so the
            // increment writes it, as an assignment's lvalue does.
            ExprKind::Unary { op, .. }
                if matches!(
                    op,
                    crate::ast::expr::UnaryOp::PostIncr
                        | crate::ast::expr::UnaryOp::PreIncr
                        | crate::ast::expr::UnaryOp::PostDecr
                        | crate::ast::expr::UnaryOp::PreDecr
                ) => {}
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                self.sva_resolve_signals(operand)
            }
            // A side compared with a bare pattern stays a name: the pattern
            // takes that side's declared type (§10.9).
            ExprKind::Binary { left, right, .. } => {
                if !has_pattern(right) {
                    self.sva_resolve_signals(left);
                }
                if !has_pattern(left) {
                    self.sva_resolve_signals(right);
                }
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_resolve_signals(condition);
                self.sva_resolve_signals(then_expr);
                self.sva_resolve_signals(else_expr);
            }
            ExprKind::Concatenation(parts) => {
                for p in parts {
                    self.sva_resolve_signals(p);
                }
            }
            ExprKind::Index { index, .. } => self.sva_resolve_signals(index),
            // §16.13: the operand of an inner clock of a multiclocked
            // sequence; its events are resolved with the site's clocks.
            ExprKind::SvaClocked(bx_sva_clocked14) => { let body = &mut bx_sva_clocked14.body; self.sva_resolve_signals(body) },
            _ => {}
        }
    }

    /// The value behind an `SVA_SIG_MARKER` read.
    pub(super) fn sva_sig_read(&self, args: &[Expression]) -> Value {
        if args.len() == 2 {
            return self.sva_lv_read(args);
        }
        if args.len() == 3 {
            return self.sva_const_read(args);
        }
        self.sva_signal_value(Self::sva_signal_marker_id(args).unwrap_or(usize::MAX))
    }

    pub(super) fn sva_signal_marker_id(args: &[Expression]) -> Option<usize> {
        match &args.first()?.kind {
            ExprKind::Number(bx_number2) if matches!(&**bx_number2, NumberLiteral::Integer { .. }) => { let NumberLiteral::Integer {  value, ..  } = &**bx_number2 else { unreachable!() }; value.parse().ok() },
            _ => None,
        }
    }

    fn sva_signal_value(&self, id: usize) -> Value {
        let Some(v) = self.signal_table.get(id) else {
            return Value::new(1);
        };
        let mut v = v.clone();
        if self.signal_signed[id] {
            v.is_signed = true;
        }
        if self.signal_real[id] {
            v.is_real = true;
        }
        v
    }

    /// The width of an `SVA_SIG_MARKER` read: its signal's declared width, or
    /// for a local variable (§16.10) its slot's.
    pub(super) fn sva_sig_width(&self, args: &[Expression]) -> Option<u32> {
        let k = match &args.first()?.kind {
            ExprKind::Number(bx_number3) if matches!(&**bx_number3, NumberLiteral::Integer { .. }) => {let NumberLiteral::Integer {  value, ..  } = &**bx_number3 else { unreachable!() };
                value.parse::<usize>().ok()?
            }
            _ => return None,
        };
        if args.len() == 2 {
            return self.sva_lv.get(k).map(|v| v.width);
        }
        if args.len() == 3 {
            return self.sva_consts.get(k).map(|v| v.width);
        }
        self.signal_widths.get(k).copied()
    }

    /// The sign of an `SVA_SIG_MARKER` read (§11.8.1): with one argument its
    /// signal's declared sign, with two (a local variable, §16.10) its slot's
    /// type, with three (an operand kept from the tick) the kept value's.
    /// None when the marker names no signal, slot or kept operand.
    pub(super) fn sva_sig_signed(&self, args: &[Expression]) -> Option<bool> {
        let k = Self::sva_signal_marker_id(args)?;
        match args.len() {
            2 => self
                .sva_lv_types
                .get(k)
                .map(|t| t.1)
                .or_else(|| self.sva_lv.get(k).map(|v| v.is_signed)),
            3 => self.sva_consts.get(k).map(|v| v.is_signed),
            _ => self.signal_signed.get(k).copied(),
        }
    }

    /// §16.10: a local variable read (a two-argument `SVA_SIG_MARKER`: the
    /// slot, then 1) from the thread being evaluated.
    #[inline(never)]
    pub(super) fn sva_lv_read(&self, args: &[Expression]) -> Value {
        let k = match &args[0].kind {
            ExprKind::Number(bx_number4) if matches!(&**bx_number4, NumberLiteral::Integer { .. }) => {let NumberLiteral::Integer {  value, ..  } = &**bx_number4 else { unreachable!() };
                value.parse::<usize>().unwrap_or(usize::MAX)
            }
            _ => usize::MAX,
        };
        self.sva_lv.get(k).cloned().unwrap_or_else(|| Value::new(1))
    }

    /// The marker read of local variable slot `k` (see `sva_lv_read`).
    pub(super) fn sva_lv_marker(k: usize, span: crate::ast::Span) -> Expression {
        let num = |v: usize| {
            Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::Integer {
                    size: None,
                    signed: false,
                    base: NumberBase::Decimal,
                    value: v.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                span,
            )
        };
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: SVA_SIG_MARKER.to_string(),
                args: vec![num(k), num(1)],
            })),
            span,
        )
    }

    /// §16.10: give each local variable declared in `e` (by a property or a
    /// sequence instance: `$sva_locals(<decl>..., <body>)`) its own slot, and
    /// turn every reference to it in its scope into a slot marker read. The
    /// declarations become initialising assignments (dropped when there are
    /// none); the slot types go to `sva_lv_types`, their initial values to
    /// `init`.
    pub(super) fn sva_bind_locals(
        &self,
        e: &mut Expression,
        names: &HashMap<String, usize>,
        init: &mut Vec<Value>,
    ) -> Vec<(u32, bool, bool)> {
        let mut types = Vec::new();
        self.sva_bind_locals_in(e, names, init, &mut types);
        types
    }

    pub(super) fn sva_bind_locals_in(
        &self,
        e: &mut Expression,
        names: &HashMap<String, usize>,
        init: &mut Vec<Value>,
        types: &mut Vec<(u32, bool, bool)>,
    ) {
        let span = e.span;
        match &mut e.kind {
            ExprKind::SystemCall(bx_system_call25) if bx_system_call25.name == "$sva_locals" && !bx_system_call25.args.is_empty() => {let (_name, args) = (&mut bx_system_call25.name, &mut bx_system_call25.args);
                let mut body = args.pop().unwrap();
                let mut scope = names.clone();
                let mut assigns: Vec<Expression> = Vec::new();
                for decl in args.iter() {
                    let ExprKind::SystemCall(bx_system_call26) = &decl.kind else {
                        continue;
                    };let d = &bx_system_call26.args;
                    let (Some(ExprKind::TypeLiteral(dt)), Some(ExprKind::Ident(h))) =
                        (d.first().map(|x| &x.kind), d.get(1).map(|x| &x.kind))
                    else {
                        continue;
                    };
                    let Some(seg) = h.path.last() else {
                        continue;
                    };
                    let w = super::elaborate::resolve_type_width(
                        dt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                    .max(1);
                    let signed = self.type_is_signed_concrete(dt);
                    let two_state = super::elaborate::is_type_two_state(dt);
                    let k = init.len();
                    let mut v = if two_state {
                        Value::zero(w)
                    } else {
                        Value::new(w)
                    };
                    v.is_signed = signed;
                    init.push(v);
                    types.push((w, signed, two_state));
                    if let Some(iv) = d.get(2) {
                        let mut iv = iv.clone();
                        self.sva_bind_locals_in(&mut iv, &scope, init, types);
                        assigns.push(Expression::new(
                            ExprKind::AssignExpr {
                                lvalue: Box::new(Self::sva_lv_marker(k, decl.span)),
                                rvalue: Box::new(iv),
                            },
                            decl.span,
                        ));
                    }
                    scope.insert(seg.name.name.clone(), k);
                }
                self.sva_bind_locals_in(&mut body, &scope, init, types);
                if assigns.is_empty() {
                    *e = body;
                } else {
                    assigns.push(body);
                    *args = assigns;
                }
            }
            ExprKind::Ident(h) => {
                if names.is_empty() || h.root.is_some() || h.path.len() != 1 {
                    return;
                }
                let Some(&k) = names.get(h.path[0].name.name.as_str()) else {
                    return;
                };
                let selects = std::mem::take(&mut h.path[0].selects);
                let mut out = Self::sva_lv_marker(k, span);
                for mut sel in selects {
                    self.sva_bind_locals_in(&mut sel, names, init, types);
                    out = match sel.kind {
                        ExprKind::Range(l, r) => Expression::new(
                            ExprKind::RangeSelect(Box::new(RangeSelectData {
                                expr: Box::new(out),
                                kind: crate::ast::expr::RangeKind::Constant,
                                left: l,
                                right: r,
                            })),
                            span,
                        ),
                        _ => Expression::new(
                            ExprKind::Index {
                                expr: Box::new(out),
                                index: Box::new(sel),
                            },
                            span,
                        ),
                    };
                }
                *e = out;
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                self.sva_bind_locals_in(operand, names, init, types)
            }
            ExprKind::Binary { left, right, .. }
            | ExprKind::AssignExpr {
                lvalue: left,
                rvalue: right,
            }
            | ExprKind::Range(left, right) => {
                self.sva_bind_locals_in(left, names, init, types);
                self.sva_bind_locals_in(right, names, init, types);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_bind_locals_in(condition, names, init, types);
                self.sva_bind_locals_in(then_expr, names, init, types);
                self.sva_bind_locals_in(else_expr, names, init, types);
            }
            ExprKind::Call(bx_call7) => {let args = &mut bx_call7.args;
                for a in args {
                    self.sva_bind_locals_in(a, names, init, types);
                }
             },
            ExprKind::SystemCall(bx_system_call27) => {let args = &mut bx_system_call27.args;
                for a in args {
                    self.sva_bind_locals_in(a, names, init, types);
                }
             },
            ExprKind::Concatenation(args) => {
                for a in args {
                    self.sva_bind_locals_in(a, names, init, types);
                }
             }
            ExprKind::Replication(bx_replication4) => {let (count, exprs) = (&mut bx_replication4.count, &mut bx_replication4.exprs);
                self.sva_bind_locals_in(count, names, init, types);
                for a in exprs {
                    self.sva_bind_locals_in(a, names, init, types);
                }
            }
            ExprKind::Index { expr, index } => {
                self.sva_bind_locals_in(expr, names, init, types);
                self.sva_bind_locals_in(index, names, init, types);
            }
            ExprKind::RangeSelect(bx_range_select10) => {let (expr, left, right) = (&mut bx_range_select10.expr, &mut bx_range_select10.left, &mut bx_range_select10.right);
                self.sva_bind_locals_in(expr, names, init, types);
                self.sva_bind_locals_in(left, names, init, types);
                self.sva_bind_locals_in(right, names, init, types);
            }
            ExprKind::Inside(bx_inside4) => {let (expr, ranges) = (&mut bx_inside4.expr, &mut bx_inside4.ranges);
                self.sva_bind_locals_in(expr, names, init, types);
                for r in ranges {
                    self.sva_bind_locals_in(r, names, init, types);
                }
            }
            ExprKind::MemberAccess(bx_member_access14) => {let expr = &mut bx_member_access14.expr;
                self.sva_bind_locals_in(expr, names, init, types)
            }
            ExprKind::SvaClocked(bx_sva_clocked15) => { let body = &mut bx_sva_clocked15.body; self.sva_bind_locals_in(body, names, init, types) },
            _ => {}
        }
    }

    /// §16.14.6.1: the automatic variables of the running procedure that the
    /// action blocks of a procedural concurrent assertion read are captured
    /// with the instance too, into slots of their own the property never
    /// reads; `fire_sva_action` gives them to the action as locals.
    fn sva_capture_action_locals(
        &self,
        actions: [Option<&Statement>; 2],
        captured: &mut Vec<(usize, String)>,
        init: &mut Vec<Value>,
        types: &mut Vec<(u32, bool, bool)>,
    ) {
        let Some(frame) = self.local_stack.last() else {
            return;
        };
        for st in actions.into_iter().flatten() {
            super::elaborate::for_each_stmt_expr(st, &mut |e| {
                super::elaborate::for_each_sub_expr(e, &mut |x| {
                    let ExprKind::Ident(h) = &x.kind else {
                        return;
                    };
                    if h.root.is_some() || h.path.len() != 1 {
                        return;
                    }
                    let name = &h.path[0].name.name;
                    if captured.iter().any(|(_, n)| n == name) {
                        return;
                    }
                    if let Some(v) = frame.get(name.as_str()) {
                        let k = init.len();
                        init.push(v.clone());
                        types.push((v.width, v.is_signed, false));
                        captured.push((k, name.clone()));
                    }
                })
            });
        }
    }

    /// §16.14.6.1: the automatic variables of the running procedure that a
    /// procedural concurrent assertion reads become slots too, filled with
    /// their values each time the statement executes (`captured`). A static
    /// process-block local (§6.21) is not captured: it is sampled in the
    /// Preponed region like a signal, unless read through a `const'` cast,
    /// whose value is saved when the attempt is queued (`in_const`).
    pub(super) fn sva_capture_proc_locals(
        &self,
        e: &mut Expression,
        captured: &mut Vec<(usize, String)>,
        init: &mut Vec<Value>,
        types: &mut Vec<(u32, bool, bool)>,
        in_const: bool,
    ) {
        let span = e.span;
        // §16.5.1: when a past value of an automatic variable is referenced
        // by a sampled value function, the current value is taken instead.
        // The captured slot has no sample history, so `$past(av)` read the
        // default value; rewrite it (and the edge functions, whose past
        // and current samples then coincide) before capturing.
        if let ExprKind::SystemCall(call) = &e.kind
            && matches!(
                call.name.as_str(),
                "$past" | "$rose" | "$fell" | "$stable" | "$changed"
            )
            && let Some(operand) = call.args.first().cloned()
        {
            let call_name = call.name.clone();
            let call_args = call.args.clone();
            let is_auto = |n: &str| {
                !self.static_block_decl_names.contains(n)
                    && self
                        .local_stack
                        .last()
                        .is_some_and(|m| m.contains_key(n))
            };
            let mut names: Vec<String> = Vec::new();
            super::elaborate::for_each_sub_expr(&operand, &mut |x| {
                if let ExprKind::Ident(h) = &x.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                {
                    names.push(h.path[0].name.name.clone());
                }
            });
            let bit = |v: &str| {
                Expression::new(
                    ExprKind::Number(Box::new(NumberLiteral::Integer {
                        size: Some(1),
                        signed: false,
                        base: NumberBase::Decimal,
                        value: v.to_string(),
                        cached_val: crate::ast::cache::LiteralCache::new(None),
                    })),
                    span,
                )
            };
            if !names.is_empty() && names.iter().all(|n| is_auto(n)) {
                *e = match call_name.as_str() {
                    "$past" => operand,
                    "$stable" => bit("1"),
                    _ => bit("0"),
                };
                self.sva_capture_proc_locals(e, captured, init, types, in_const);
                return;
            }
            // `$past(b[i])` with automatic `i`: the index is current, the
            // indexed value is past — `$past(b)[i]`.
            if call_name == "$past"
                && let ExprKind::Index { expr, index } = &operand.kind
            {
                let base = (**expr).clone();
                let index = (**index).clone();
                let mut idx_names: Vec<String> = Vec::new();
                super::elaborate::for_each_sub_expr(&index, &mut |x| {
                    if let ExprKind::Ident(h) = &x.kind
                        && h.root.is_none()
                        && h.path.len() == 1
                    {
                        idx_names.push(h.path[0].name.name.clone());
                    }
                });
                if !idx_names.is_empty() && idx_names.iter().all(|n| is_auto(n)) {
                    let mut args = call_args;
                    args[0] = base;
                    *e = Expression::new(
                        ExprKind::Index {
                            expr: Box::new(Expression::new(
                                ExprKind::SystemCall(Box::new(SystemCallData {
                                    name: "$past".to_string(),
                                    args,
                                })),
                                span,
                            )),
                            index: Box::new(index),
                        },
                        span,
                    );
                    self.sva_capture_proc_locals(e, captured, init, types, in_const);
                    return;
                }
            }
        }
        match &mut e.kind {
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.len() != 1 {
                    return;
                }
                let name = h.path[0].name.name.clone();
                if !in_const && self.static_block_decl_names.contains(name.as_str()) {
                    // §16.14.6.1: sampled in the Preponed region, by name
                    // (`block_static_names` in `register_sva_site`).
                    return;
                }
                let k = if let Some((k, _)) = captured.iter().find(|(_, n)| *n == name) {
                    *k
                } else {
                    // §16.14.6.1: a static block local under `const'` lives
                    // in its cell, not in a frame.
                    let Some(v) = self
                        .local_stack
                        .last()
                        .and_then(|m| m.get(name.as_str()))
                        .or_else(|| {
                            (in_const && self.static_block_decl_names.contains(name.as_str()))
                                .then(|| self.sig_get(name.as_str()))
                                .flatten()
                        })
                    else {
                        return;
                    };
                    let k = init.len();
                    init.push(v.clone());
                    types.push((v.width, v.is_signed, false));
                    captured.push((k, name));
                    k
                };
                let selects = std::mem::take(&mut h.path[0].selects);
                let mut out = Self::sva_lv_marker(k, span);
                for mut sel in selects {
                    self.sva_capture_proc_locals(&mut sel, captured, init, types, in_const);
                    out = match sel.kind {
                        ExprKind::Range(l, r) => Expression::new(
                            ExprKind::RangeSelect(Box::new(RangeSelectData {
                                expr: Box::new(out),
                                kind: crate::ast::expr::RangeKind::Constant,
                                left: l,
                                right: r,
                            })),
                            span,
                        ),
                        _ => Expression::new(
                            ExprKind::Index {
                                expr: Box::new(out),
                                index: Box::new(sel),
                            },
                            span,
                        ),
                    };
                }
                *e = out;
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => {
                self.sva_capture_proc_locals(operand, captured, init, types, in_const)
            }
            ExprKind::Binary { left, right, .. }
            | ExprKind::AssignExpr {
                lvalue: left,
                rvalue: right,
            }
            | ExprKind::Range(left, right) => {
                self.sva_capture_proc_locals(left, captured, init, types, in_const);
                self.sva_capture_proc_locals(right, captured, init, types, in_const);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.sva_capture_proc_locals(condition, captured, init, types, in_const);
                self.sva_capture_proc_locals(then_expr, captured, init, types, in_const);
                self.sva_capture_proc_locals(else_expr, captured, init, types, in_const);
            }
            ExprKind::Call(bx_call8) => {let args = &mut bx_call8.args;
                for a in args {
                    self.sva_capture_proc_locals(a, captured, init, types, in_const);
                }
             },
            ExprKind::SystemCall(bx_system_call28) => {
                let in_const = in_const || bx_system_call28.name == "$__xz_const_cast";
                for a in &mut bx_system_call28.args {
                    self.sva_capture_proc_locals(a, captured, init, types, in_const);
                }
             },
            ExprKind::Concatenation(args) => {
                for a in args {
                    self.sva_capture_proc_locals(a, captured, init, types, in_const);
                }
             }
            ExprKind::Index { expr, index } => {
                self.sva_capture_proc_locals(expr, captured, init, types, in_const);
                self.sva_capture_proc_locals(index, captured, init, types, in_const);
            }
            ExprKind::RangeSelect(bx_range_select11) => {let (expr, left, right) = (&mut bx_range_select11.expr, &mut bx_range_select11.left, &mut bx_range_select11.right);
                self.sva_capture_proc_locals(expr, captured, init, types, in_const);
                self.sva_capture_proc_locals(left, captured, init, types, in_const);
                self.sva_capture_proc_locals(right, captured, init, types, in_const);
            }
            ExprKind::Inside(bx_inside5) => {let (expr, ranges) = (&mut bx_inside5.expr, &mut bx_inside5.ranges);
                self.sva_capture_proc_locals(expr, captured, init, types, in_const);
                for r in ranges {
                    self.sva_capture_proc_locals(r, captured, init, types, in_const);
                }
            }
            _ => {}
        }
    }

    /// §16.15: the `default disable iff` that governs an assertion in
    /// `scope` — declared there, in an enclosing generate scope of the same
    /// module instance, or in an enclosing nested module/interface/program
    /// declaration (`t::m1::m2` is governed by a default declared in
    /// `t::m1` or in `t`). It does not reach into a child instance.
    pub(super) fn sva_default_disable_for(&self, scope: &str) -> Option<Expression> {
        if self.sva_default_disable.is_empty() {
            return None;
        }
        let top = self.module.name.as_str();
        let mut cur = scope;
        loop {
            if let Some(g) = self.sva_default_disable.get(cur) {
                return Some(g.clone());
            }
            // The enclosing scope: a `.` step leaves a generate or named
            // block (or a child instance, which stops the walk below); a
            // `::` step leaves a nested declaration, which §16.15 extends
            // through.
            let dot = cur.rfind('.');
            let decl = cur.rfind("::");
            let (parent, nested_decl) = match (dot, decl) {
                (Some(d), Some(c)) if c > d => (&cur[..c], true),
                (Some(d), _) => (&cur[..d], false),
                (None, Some(c)) => (&cur[..c], true),
                (None, None) => return None,
            };
            if !nested_decl {
                // A module instance's default does not reach its children:
                // stepping out of an instance scope ends the walk. The
                // instance path is the scope below the top module, with
                // nested-declaration segments spelled either way.
                let rel = cur
                    .strip_prefix(top)
                    .map(|r| r.trim_start_matches('.'))
                    .unwrap_or(cur);
                let dotted = rel.trim_start_matches(':').replace("::", ".");
                if rel.is_empty()
                    || self.instance_by_path(rel).is_some()
                    || self.instance_by_path(&dotted).is_some()
                {
                    return None;
                }
            }
            cur = parent;
        }
    }

    /// Walk `expr` and append every bare signal name referenced by a
    /// `$past(<signal>[, N])` system call to `out`. Used to refresh
    /// per-site snapshots once per clock fire.
    pub(super) fn collect_past_arg_names(&self, expr: &Expression, out: &mut Vec<String>) {
        match &expr.kind {
            ExprKind::SystemCall(bx_system_call29)
                if matches!(
                    bx_system_call29.name.as_str(),
                    "$past" | "$rose" | "$fell" | "$stable" | "$changed"
                ) =>
            {let (_name, args) = (&bx_system_call29.name, &bx_system_call29.args);
                if let Some(arg) = args.first() {
                    if let ExprKind::Ident(h) = &arg.kind {
                        out.push(self.resolve_hier_name(h).into_owned());
                    }
                }
                for a in args {
                    self.collect_past_arg_names(a, out);
                }
            }
            ExprKind::SystemCall(bx_system_call30) => {let args = &bx_system_call30.args;
                for a in args {
                    self.collect_past_arg_names(a, out);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.collect_past_arg_names(left, out);
                self.collect_past_arg_names(right, out);
            }
            // §16.10: a match item, `(e, v = $past(x))`.
            ExprKind::AssignExpr { lvalue, rvalue } => {
                self.collect_past_arg_names(lvalue, out);
                self.collect_past_arg_names(rvalue, out);
            }
            ExprKind::Unary { operand, .. } => {
                self.collect_past_arg_names(operand, out);
            }
            ExprKind::Paren(inner) => {
                self.collect_past_arg_names(inner, out);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.collect_past_arg_names(condition, out);
                self.collect_past_arg_names(then_expr, out);
                self.collect_past_arg_names(else_expr, out);
            }
            ExprKind::Call(bx_call9) => {let (func, args) = (&bx_call9.func, &bx_call9.args);
                self.collect_past_arg_names(func, out);
                for a in args {
                    self.collect_past_arg_names(a, out);
                }
            }
            ExprKind::SvaClocked(bx_sva_clocked16) => {let body = &bx_sva_clocked16.body;
                self.collect_past_arg_names(body, out);
            }
            ExprKind::Inside(bx_inside6) => {let (expr, ranges) = (&bx_inside6.expr, &bx_inside6.ranges);
                self.collect_past_arg_names(expr, out);
                for r in ranges {
                    self.collect_past_arg_names(r, out);
                }
            }
            ExprKind::Range(lo, hi) => {
                self.collect_past_arg_names(lo, out);
                self.collect_past_arg_names(hi, out);
            }
            ExprKind::Concatenation(items) => {
                for i in items {
                    self.collect_past_arg_names(i, out);
                }
            }
            ExprKind::Replication(bx_replication5) => {let (count, exprs) = (&bx_replication5.count, &bx_replication5.exprs);
                self.collect_past_arg_names(count, out);
                for i in exprs {
                    self.collect_past_arg_names(i, out);
                }
            }
            ExprKind::Index { expr, index } => {
                self.collect_past_arg_names(expr, out);
                self.collect_past_arg_names(index, out);
            }
            ExprKind::RangeSelect(bx_range_select12) => {let (expr, left, right) = (&bx_range_select12.expr, &bx_range_select12.left, &bx_range_select12.right);
                self.collect_past_arg_names(expr, out);
                self.collect_past_arg_names(left, out);
                self.collect_past_arg_names(right, out);
            }
            ExprKind::MemberAccess(bx_member_access15) => {let expr = &bx_member_access15.expr;
                self.collect_past_arg_names(expr, out);
            }
            ExprKind::AssignmentPattern(items) => {
                for it in items {
                    if let crate::ast::expr::AssignmentPatternItem::Keyed(k, _) = it {
                        self.collect_past_arg_names(k, out);
                    }
                    self.collect_past_arg_names(it.expr(), out);
                }
            }
            ExprKind::TypedPattern { pattern, .. } => {
                self.collect_past_arg_names(pattern, out);
            }
            ExprKind::StreamOp(bx_stream_op1) => {let (slice_size, exprs) = (&bx_stream_op1.slice_size, &bx_stream_op1.exprs);
                if let Some(s) = slice_size {
                    self.collect_past_arg_names(s, out);
                }
                for i in exprs {
                    self.collect_past_arg_names(i, out);
                }
            }
            ExprKind::NamedArg(bx_named_arg4) if bx_named_arg4.expr.is_some() => {let Some(e) = bx_named_arg4.expr.as_ref() else { unreachable!() };
                self.collect_past_arg_names(e, out);
            }
            _ => {}
        }
    }

    /// `Insn::AssertImm` (#1920): an immediate `assert`/`assume`/`cover`
    /// whose predicate the bytecode compiler already evaluated into a
    /// register. Mirrors the interpreter's `StatementKind::Assertion` arm
    /// exactly — the §20.12 control state, the §16.5 site tally and the
    /// §16.3 default `$error` on failure — minus the predicate evaluation.
    /// Out of line so the executors' hot loops stay as they are without
    /// assertions (the `cov_count` precedent).
    #[inline(never)]
    pub(super) fn vm_assert_imm(&mut self, pred: &Value, data: &super::bytecode::AssertImmData) {
        use crate::ast::stmt::{AssertionKind, StatementKind};
        let StatementKind::Assertion(a) = &data.stmt.kind else {
            return;
        };
        let passed = pred.is_true();
        // §20.12: an assertion that is off is not evaluated. The predicate
        // was computed by pure register insns (the compiler gates on that),
        // so only the tally and the report are skipped. The named-block
        // chain (§21.2.1.7) names the scope the control identity and the
        // failure report print, exactly as the interpreter's `%m` would.
        let mut pushed = 0usize;
        if self.assert_ctl_on || !passed {
            // #1991 : an assertion compiled inside an INLINED
            // callee names the callee's DECLARING scope, not the caller's
            // instance. The winning inline key resolves to the same chain
            // the interpreter's `subroutine_m_entry` builds (`top.i0` +
            // `f_bare`, `cpkg` + `pkg_fn`); the named-block tail inside
            // the body (A04/A05's `inner`/`mylbl`) still appends after it
            // — the inliner-seeded leaf at `data.scope[0]` is superseded
            // by the chain's own leaf.
            if let Some(key) = data.callee.as_deref() {
                for entry in self.subroutine_key_m_entry(key) {
                    self.m_scope_stack.push(entry);
                    pushed += 1;
                }
                for n in data.scope.iter().skip(1) {
                    self.m_scope_stack.push(n.to_string());
                    pushed += 1;
                }
            } else {
                for n in data.scope.iter() {
                    self.m_scope_stack.push(n.to_string());
                    pushed += 1;
                }
            }
        }
        let ctl = if self.assert_ctl_on {
            let st = self
                .assert_ctl_state(&self.imm_assert_ident(a, data.label.as_deref()));
            if !st.enabled() {
                for _ in 0..pushed {
                    self.m_scope_stack.pop();
                }
                return;
            }
            st
        } else {
            Default::default()
        };
        // Track per-site tallies for end-of-sim summary + JSON DB.
        let kind_tag: u8 = match a.kind {
            AssertionKind::Assert => 0,
            AssertionKind::Assume => 1,
            AssertionKind::Cover => 2,
        };
        let src = self.current_src_file();
        let stat_key = Self::assert_stat_key(a.span.start as usize, src);
        self.note_assert_label(stat_key, data.label.as_deref());
        let cov_scope = self.running_instance_scope().to_owned();
        let entry = self.assertion_stats.entry(stat_key).or_insert_with(|| {
            super::sva_state::AssertionStat {
                kind: kind_tag,
                loc: Some((src, a.span.start as usize)),
                pass_count: 0,
                fail_count: 0,
            }
        });
        if passed {
            if self.coverage_control.record(&cov_scope, stat_key, true) { entry.pass_count = entry.pass_count.saturating_add(1); }
        } else {
            if self.coverage_control.record(&cov_scope, stat_key, false) { entry.fail_count = entry.fail_count.saturating_add(1); }
        }
        if !passed && kind_tag != 2 && ctl.fail_action() {
            // §16.3: with no `else` clause a failure calls `$error` (a cover
            // has no failure action).
            self.emit_severity_text("Error", ASSERT_DEFAULT_ERROR);
        }
        for _ in 0..pushed {
            self.m_scope_stack.pop();
        }
    }
}
