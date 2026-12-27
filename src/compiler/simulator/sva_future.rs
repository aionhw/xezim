//! Global clocking future sampled value functions (IEEE 1800-2023 §16.9.4).
//!
//! `$future_gclk(v)` is the sampled value of `v` at the next global clock
//! tick, so a tick of an assertion that reads one cannot be evaluated when
//! it happens. The tick is queued instead: every operand that belongs to it
//! is read then and kept, and the future functions stay as reads of the
//! sample of the time step the tick is finally run in. The next global clock
//! tick, strictly later than the queued one, runs it and its action block.
//!
//! The attempt still ends at its own last tick. A `disable iff` or a Kill
//! that comes after a queued tick waits in the queue behind it, and reaches
//! only the attempts that go on.
//!
//! An asynchronous abort condition (§16.12.14) of such a property is checked
//! at the assertion's ticks, not in the time steps between them.

use super::*;
use crate::elaborate::for_each_sub_expr;

/// What an assertion waits for, and the ticks that wait.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SvaFuture {
    /// The global clocking event.
    pub(super) clock: Vec<SvaClockEvent>,
    /// It happened and the queue has not been run since.
    pub(super) fired: bool,
    pub(super) queue: VecDeque<SvaDeferred>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) enum SvaDeferred {
    Tick(Box<SvaDeferredTick>),
    /// `disable iff` held: the attempts still in flight are dropped.
    Disable,
    /// Assertion control Kill, of every attempt or of those started at a time.
    Kill(Option<u64>),
}

/// One tick of the assertion clock.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct SvaDeferredTick {
    pub(super) time: u64,
    /// The site's node with the operands of this tick replaced by `consts`.
    pub(super) node: SvaNode,
    pub(super) consts: Vec<Value>,
    /// The local variables of each attempt this tick starts.
    pub(super) starts: Vec<SvaEnv>,
    /// The clocks that ticked, for a multiclocked sequence (§16.13).
    pub(super) clk_mask: Option<u64>,
    /// Only the attempts it starts take the tick (§16.14.6).
    pub(super) late: bool,
}

/// Whether `name` is a future sampled value function.
fn is_future_fn(name: &str) -> bool {
    matches!(
        name,
        "$future_gclk" | "$rising_gclk" | "$falling_gclk" | "$steady_gclk" | "$changing_gclk"
    )
}

/// The edge and signal of the global clocking argument the parser gives a
/// future function. Without one (no global clocking) the call is not a read
/// of a future sample.
fn future_clock_arg(e: &Expression) -> Option<(Option<Edge>, &Expression)> {
    let ExprKind::SystemCall(call) = &e.kind else {
        return None;
    };
    let (name, args) = (&call.name, &call.args);
    if !is_future_fn(name) || args.len() != 2 {
        return None;
    }
    let ExprKind::SystemCall(clocking) = &args[1].kind else {
        return None;
    };
    let (name, args) = (&clocking.name, &clocking.args);
    if name != "$__xz_clocking_arg" || args.len() != 2 {
        return None;
    }
    let code = match &args[0].kind {
        ExprKind::Number(number) => match number.as_ref() {
            NumberLiteral::Integer { value, .. } => value.as_str(),
            _ => "0",
        },
        _ => "0",
    };
    let edge = match code {
        "1" => Some(Edge::Posedge),
        "2" => Some(Edge::Negedge),
        "3" => Some(Edge::Edge),
        _ => None,
    };
    Some((edge, &args[1]))
}

/// Whether `e` can only be evaluated when its tick is run: it reads a future
/// sample, or a local variable of the attempt (§16.10).
fn waits(e: &Expression) -> bool {
    let mut hit = false;
    for_each_sub_expr(e, &mut |x| {
        hit |= match &x.kind {
            ExprKind::SystemCall(call) => {
                (call.name == SVA_SIG_MARKER && call.args.len() == 2) || future_clock_arg(x).is_some()
            }
            _ => false,
        }
    });
    hit
}

fn call(name: &str, args: Vec<Expression>, span: crate::ast::Span) -> Expression {
    Expression::new(
        ExprKind::SystemCall(Box::new(SystemCallData {
            name: name.to_string(),
            args,
        })),
        span,
    )
}

fn binary(op: BinaryOp, left: Expression, right: Expression) -> Expression {
    let span = left.span;
    Expression::new(
        ExprKind::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        },
        span,
    )
}

fn one_bit(v: bool, span: crate::ast::Span) -> Expression {
    Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: Some(1),
            signed: false,
            base: NumberBase::Binary,
            value: u8::from(v).to_string(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })),
        span,
    )
}

/// An operator whose operands are sized on their own and whose result is one
/// bit (§11.6.1): its value does not depend on the expression around it.
fn is_one_bit_op(op: &BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::LogAnd
            | BinaryOp::LogOr
            | BinaryOp::Eq
            | BinaryOp::Neq
            | BinaryOp::CaseEq
            | BinaryOp::CaseNeq
            | BinaryOp::WildcardEq
            | BinaryOp::WildcardNeq
            | BinaryOp::Lt
            | BinaryOp::Leq
            | BinaryOp::Gt
            | BinaryOp::Geq
    )
}

impl Simulator {
    /// The global clock the future functions in `body` wait for, if any.
    pub(super) fn sva_future_clock(&mut self, body: &Expression) -> Option<Box<SvaFuture>> {
        let mut event = None;
        for_each_sub_expr(body, &mut |x| {
            if event.is_none()
                && let Some((edge, clk)) = future_clock_arg(x)
            {
                event = Some(EventExpr {
                    edge,
                    expr: clk.clone(),
                    iff: None,
                    span: x.span,
                });
            }
        });
        let clock = self.sva_clock_events(vec![event?], false, false);
        Some(Box::new(SvaFuture {
            clock,
            fired: false,
            queue: VecDeque::new(),
        }))
    }

    /// Record a global clock tick for site `i`.
    pub(super) fn sva_note_future_edge(&mut self, i: usize) {
        let Some(mut future) = self.sva_sites[i].future.take() else {
            return;
        };
        if self.sva_events_fired(&mut future.clock) {
            future.fired = true;
            self.sva_owed = true;
        }
        self.sva_sites[i].future = Some(future);
    }

    /// Put `cancel` behind the ticks that wait at site `i`. False when none
    /// does, and the caller cancels at once.
    pub(super) fn sva_defer_cancel(&mut self, i: usize, cancel: SvaDeferred) -> bool {
        let now = self.time;
        let Some(future) = self.sva_sites[i].future.as_mut() else {
            return false;
        };
        let mut dropped = Vec::new();
        // §16.9.4: a Kill spares the attempts whose last tick is in an
        // earlier time step, not those of this one.
        if let SvaDeferred::Kill(at) = &cancel {
            if at.is_none_or(|t| t == now)
                && let Some(SvaDeferred::Tick(tick)) = future.queue.back_mut()
                && tick.time == now
            {
                dropped = std::mem::take(&mut tick.starts);
                if at.is_none() {
                    future.queue.pop_back();
                }
            }
        }
        let queued = !future.queue.is_empty();
        if queued
            && !(matches!(cancel, SvaDeferred::Disable)
                && matches!(future.queue.back(), Some(SvaDeferred::Disable)))
        {
            future.queue.push_back(cancel);
        }
        if self.vpi_assert_on {
            for _ in dropped {
                self.vpi_assert_fire(i, vpi_assert::CB_KILL, now);
            }
        }
        queued
    }

    /// Queue this tick of site `i` until the next global clock tick. `lead`
    /// and `late` as in `tick_sva_sites_inner`.
    pub(super) fn sva_defer_tick(
        &mut self,
        i: usize,
        sampled_ids: &[usize],
        sampled_names: &[String],
        clk_mask: Option<u64>,
        lead: bool,
        late: bool,
    ) {
        let enabled = !self.assert_ctl_on || self.sva_site_ctl(i).enabled();
        let mut starts = Vec::new();
        if self.sva_sites[i].procedural {
            starts = std::mem::take(&mut self.sva_sites[i].matured);
        } else if lead {
            starts.push(self.sva_sites[i].lv_init.clone());
        }
        if !enabled {
            starts.clear();
        }
        let node = self.sva_sites[i].node.clone();
        let saved = self.install_preponed(sampled_ids);
        let saved_names = self.install_preponed_names(sampled_names);
        let mut consts = Vec::new();
        let node = self.sva_fold_node(&node, &mut consts);
        self.restore_preponed_names(saved_names);
        self.restore_preponed(saved);
        let started = starts.len();
        let time = self.time;
        if let Some(future) = self.sva_sites[i].future.as_mut() {
            future
                .queue
                .push_back(SvaDeferred::Tick(Box::new(SvaDeferredTick {
                    time,
                    node,
                    consts,
                    starts,
                    clk_mask,
                    late,
                })));
        }
        // The attempts start now, whenever they are decided (Clause 39).
        if self.vpi_assert_on {
            for _ in 0..started {
                self.vpi_assert_fire(i, vpi_assert::CB_START, time);
            }
        }
    }

    /// After a global clock tick: run the ticks site `i` queued in earlier
    /// time steps, and the cancellations behind them.
    pub(super) fn sva_run_deferred(&mut self, i: usize) {
        let fired = self.sva_sites[i]
            .future
            .as_mut()
            .is_some_and(|f| std::mem::take(&mut f.fired));
        if !fired {
            return;
        }
        let prev_active = self.active_sva_site.replace(i);
        let prev_scope = self.activation_scope.borrow().clone();
        *self.activation_scope.borrow_mut() = Some(self.sva_sites[i].scope.clone());
        while !self.finished {
            let now = self.time;
            let Some(future) = self.sva_sites[i].future.as_mut() else {
                break;
            };
            if matches!(future.queue.front(), Some(SvaDeferred::Tick(t)) if t.time >= now) {
                break;
            }
            match future.queue.pop_front() {
                Some(SvaDeferred::Tick(tick)) => self.sva_run_tick(i, *tick),
                Some(SvaDeferred::Disable) => self.sva_drop_attempts(i),
                Some(SvaDeferred::Kill(at)) => self.vpi_assert_kill_attempts(i, at),
                None => break,
            }
        }
        self.active_sva_site = prev_active;
        *self.activation_scope.borrow_mut() = prev_scope;
    }

    fn sva_run_tick(&mut self, i: usize, tick: SvaDeferredTick) {
        let n = self.sva_sites[i].attempts.len();
        let mut metas = self.sva_take_meta(i, n);
        let meta = SvaAttemptMeta {
            start_time: tick.time,
            clock_steps: 0,
            locals: None,
        };
        metas.resize(n + tick.starts.len(), meta);
        self.sva_sites[i].attempt_meta = metas;
        for env in &tick.starts {
            let st = Self::sva_new_state(&tick.node, env);
            self.sva_sites[i].attempts.push(st);
        }
        let skip = if tick.late { n } else { 0 };
        let ids = std::mem::take(&mut self.sva_sites[i].sampled_ids);
        let names = std::mem::take(&mut self.sva_sites[i].sampled_names);
        let saved = self.install_preponed(&ids);
        let saved_names = self.install_preponed_names(&names);
        let outer = std::mem::replace(&mut self.sva_consts, tick.consts);
        let (mut results, mut result_meta) = (Vec::new(), Vec::new());
        self.sva_step_attempts(
            i,
            &tick.node,
            tick.clk_mask,
            skip,
            &mut results,
            &mut result_meta,
        );
        self.sva_consts = outer;
        self.restore_preponed_names(saved_names);
        self.restore_preponed(saved);
        self.sva_sites[i].sampled_ids = ids;
        self.sva_sites[i].sampled_names = names;
        if self.vpi_assert_on {
            self.vpi_assert_fire_steps(i, skip);
        }
        self.sva_report_outcomes(i, results, result_meta);
    }

    /// At the end of simulation, the attempts a `disable iff` or a Kill in
    /// the queue would have dropped are gone; the queued ticks, whose future
    /// samples never came, decide nothing.
    pub(super) fn sva_end_deferred(&mut self, i: usize) {
        let Some(future) = self.sva_sites[i].future.as_mut() else {
            return;
        };
        for item in std::mem::take(&mut future.queue) {
            match item {
                SvaDeferred::Tick(_) => {}
                SvaDeferred::Disable => self.sva_drop_attempts(i),
                SvaDeferred::Kill(at) => self.vpi_assert_kill_attempts(i, at),
            }
        }
    }

    /// The value behind a three-argument `SVA_SIG_MARKER`: an operand kept
    /// from the tick being run.
    pub(super) fn sva_const_read(&self, args: &[Expression]) -> Value {
        Self::sva_signal_marker_id(args)
            .and_then(|k| self.sva_consts.get(k).cloned())
            .unwrap_or_else(|| Value::new(1))
    }

    fn sva_keep(v: Value, consts: &mut Vec<Value>, span: crate::ast::Span) -> Expression {
        consts.push(v);
        let mut marker = Self::sva_lv_marker(consts.len() - 1, span);
        if let ExprKind::SystemCall(call) = &mut marker.kind {
            call.args.push(call.args[1].clone());
        }
        marker
    }

    /// `e` as a whole: its value now when nothing in it waits.
    fn sva_fold_leaf(&mut self, e: &Expression, consts: &mut Vec<Value>) -> Expression {
        if waits(e) {
            return self.sva_fold_expr(e, consts);
        }
        let v = self.sva_eval_env(e, &mut Vec::new());
        Self::sva_keep(v, consts, e.span)
    }

    /// `e` with the operands that do not wait replaced by their values now.
    /// The operators whose operands take their size from the expression
    /// around them (§11.6.1) are kept, and so are literals, which may be
    /// unsized.
    fn sva_fold_expr(&mut self, e: &Expression, consts: &mut Vec<Value>) -> Expression {
        if let Some(read) = self.sva_fold_future(e, consts) {
            return read;
        }
        let waiting = waits(e);
        let mut out = e.clone();
        match &mut out.kind {
            ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::Empty
            | ExprKind::AssignmentPattern(_) => {}
            ExprKind::SystemCall(call) if call.name == SVA_SIG_MARKER && call.args.len() == 2 => {}
            ExprKind::Paren(inner) => **inner = self.sva_fold_expr(inner, consts),
            ExprKind::Unary { operand, .. } => **operand = self.sva_fold_expr(operand, consts),
            ExprKind::Binary { op, left, right } if waiting || !is_one_bit_op(op) => {
                **left = self.sva_fold_expr(left, consts);
                **right = self.sva_fold_expr(right, consts);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                **condition = self.sva_fold_expr(condition, consts);
                **then_expr = self.sva_fold_expr(then_expr, consts);
                **else_expr = self.sva_fold_expr(else_expr, consts);
            }
            ExprKind::Concatenation(parts) if waiting => {
                for p in parts {
                    *p = self.sva_fold_expr(p, consts);
                }
            }
            ExprKind::Replication(replication) if waiting => {
                for p in &mut replication.exprs {
                    *p = self.sva_fold_expr(p, consts);
                }
            }
            ExprKind::Inside(inside) if waiting => {
                *inside.expr = self.sva_fold_expr(&inside.expr, consts);
                for r in &mut inside.ranges {
                    if let ExprKind::Range(lo, hi) = &mut r.kind {
                        **lo = self.sva_fold_expr(lo, consts);
                        **hi = self.sva_fold_expr(hi, consts);
                    } else {
                        *r = self.sva_fold_expr(r, consts);
                    }
                }
            }
            ExprKind::SystemCall(call) if waiting => {
                // The width or type of a cast is not a value.
                let skip = usize::from(matches!(
                    call.name.as_str(),
                    "$__xz_size_cast" | "$__xz_named_cast" | "$__xz_type_cast"
                ));
                for a in call.args.iter_mut().skip(skip) {
                    *a = self.sva_fold_expr(a, consts);
                }
            }
            ExprKind::Call(call) if waiting => {
                for a in &mut call.args {
                    *a = self.sva_fold_expr(a, consts);
                }
            }
            ExprKind::Index { expr, index } if waiting => {
                **expr = self.sva_fold_expr(expr, consts);
                **index = self.sva_fold_expr(index, consts);
            }
            ExprKind::RangeSelect(select) if waiting => {
                *select.expr = self.sva_fold_expr(&select.expr, consts);
                *select.left = self.sva_fold_expr(&select.left, consts);
                *select.right = self.sva_fold_expr(&select.right, consts);
            }
            ExprKind::MemberAccess(access) if waiting => {
                *access.expr = self.sva_fold_expr(&access.expr, consts);
            }
            _ if waiting => {}
            _ => {
                let v = self.eval_expr(e);
                return Self::sva_keep(v, consts, e.span);
            }
        }
        out
    }

    /// A future function as an expression on the sample of the time step it
    /// is evaluated in (`$sampled`), and on the operand's value now.
    fn sva_fold_future(&mut self, e: &Expression, consts: &mut Vec<Value>) -> Option<Expression> {
        future_clock_arg(e)?;
        let ExprKind::SystemCall(sample) = &e.kind else {
            return None;
        };
        let (name, args) = (&sample.name, &sample.args);
        let span = e.span;
        let next = call("$sampled", vec![args[0].clone()], span);
        if name == "$future_gclk" {
            return Some(next);
        }
        let now = self.eval_expr(&next);
        let to = match name.as_str() {
            "$rising_gclk" => LogicBit::One,
            "$falling_gclk" => LogicBit::Zero,
            _ => {
                let op = if name == "$steady_gclk" {
                    BinaryOp::CaseEq
                } else {
                    BinaryOp::CaseNeq
                };
                return Some(binary(op, next, Self::sva_keep(now, consts, span)));
            }
        };
        if now.get_bit(0) == to {
            return Some(one_bit(false, span));
        }
        let lsb = binary(BinaryOp::BitAnd, next, one_bit(true, span));
        Some(binary(
            BinaryOp::CaseEq,
            Expression::new(ExprKind::Paren(Box::new(lsb)), span),
            one_bit(to == LogicBit::One, span),
        ))
    }

    fn sva_fold_items(
        &mut self,
        items: &[SvaMatchItem],
        consts: &mut Vec<Value>,
    ) -> Vec<SvaMatchItem> {
        items
            .iter()
            .map(|it| SvaMatchItem {
                slot: it.slot,
                // A subroutine call runs when the tick does (§16.11).
                expr: if it.slot.is_none() && !waits(&it.expr) {
                    it.expr.clone()
                } else {
                    self.sva_fold_expr(&it.expr, consts)
                },
            })
            .collect()
    }

    fn sva_fold_nfa(&mut self, nfa: &SvaNfa, consts: &mut Vec<Value>) -> SvaNfa {
        let states = nfa
            .states
            .iter()
            .map(|edges| {
                edges
                    .iter()
                    .map(|e| self.sva_fold_edge(e, consts))
                    .collect()
            })
            .collect();
        SvaNfa {
            states,
            start: nfa.start,
            accept: nfa.accept,
            clk: nfa.clk.clone(),
        }
    }

    fn sva_fold_edge(&mut self, edge: &SvaEdge, consts: &mut Vec<Value>) -> SvaEdge {
        match edge {
            SvaEdge::Check(e, to) => SvaEdge::Check(self.sva_fold_leaf(e, consts), *to),
            SvaEdge::Assign(items, to) => SvaEdge::Assign(self.sva_fold_items(items, consts), *to),
            SvaEdge::Sub(c, to) => SvaEdge::Sub(Box::new(self.sva_fold_compound(c, consts)), *to),
            SvaEdge::Eps(_)
            | SvaEdge::Tick(_)
            | SvaEdge::Sync(_)
            | SvaEdge::Endpoint { .. } => edge.clone(),
        }
    }

    fn sva_fold_compound(&mut self, c: &SvaCompound, consts: &mut Vec<Value>) -> SvaCompound {
        match c {
            SvaCompound::And(a, b) => {
                SvaCompound::And(self.sva_fold_nfa(a, consts), self.sva_fold_nfa(b, consts))
            }
            SvaCompound::Intersect(a, b) => {
                SvaCompound::Intersect(self.sva_fold_nfa(a, consts), self.sva_fold_nfa(b, consts))
            }
            SvaCompound::Throughout(e, s) => {
                SvaCompound::Throughout(self.sva_fold_leaf(e, consts), self.sva_fold_nfa(s, consts))
            }
            SvaCompound::FirstMatch(s) => SvaCompound::FirstMatch(self.sva_fold_nfa(s, consts)),
            SvaCompound::Delay(lo, hi) => SvaCompound::Delay(*lo, *hi),
            SvaCompound::Repeat(s, lo, hi) => {
                SvaCompound::Repeat(self.sva_fold_nfa(s, consts), *lo, *hi)
            }
            SvaCompound::Until { left, right } => SvaCompound::Until {
                left: self.sva_fold_nfa(left, consts),
                right: self.sva_fold_nfa(right, consts),
            },
        }
    }

    /// `node` for the tick happening now. The automata keep their shape, so
    /// the attempts in flight carry over from one tick's node to the next.
    fn sva_fold_node(&mut self, node: &SvaNode, consts: &mut Vec<Value>) -> SvaNode {
        let mut sub = |n: &SvaNode| Box::new(self.sva_fold_node(n, consts));
        match node {
            SvaNode::Not(a) => SvaNode::Not(sub(a)),
            SvaNode::And(a, b) => SvaNode::And(sub(a), sub(b)),
            SvaNode::Or(a, b) => SvaNode::Or(sub(a), sub(b)),
            SvaNode::Iff(a, b) => SvaNode::Iff(sub(a), sub(b)),
            SvaNode::Implies(a, b) => SvaNode::Implies(sub(a), sub(b)),
            SvaNode::Until {
                left,
                right,
                strong,
            } => SvaNode::Until {
                left: sub(left),
                right: sub(right),
                strong: *strong,
            },
            SvaNode::Seq(nfa, strong) => SvaNode::Seq(self.sva_fold_nfa(nfa, consts), *strong),
            SvaNode::Impl {
                ante,
                overlap,
                cons,
            } => SvaNode::Impl {
                ante: self.sva_fold_nfa(ante, consts),
                overlap: *overlap,
                cons: Box::new(self.sva_fold_node(cons, consts)),
            },
            SvaNode::Followed {
                ante,
                overlap,
                cons,
            } => SvaNode::Followed {
                ante: self.sva_fold_nfa(ante, consts),
                overlap: *overlap,
                cons: Box::new(self.sva_fold_node(cons, consts)),
            },
            SvaNode::Eventually(e) => SvaNode::Eventually(self.sva_fold_leaf(e, consts)),
            SvaNode::Always(e) => SvaNode::Always(self.sva_fold_leaf(e, consts)),
            SvaNode::Abort {
                cond,
                accept,
                sync,
                body,
            } => SvaNode::Abort {
                cond: self.sva_fold_leaf(cond, consts),
                accept: *accept,
                sync: *sync,
                body: Box::new(self.sva_fold_node(body, consts)),
            },
        }
    }
}
