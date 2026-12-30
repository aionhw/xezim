//! Delay values and intra-assignment timing controls.

use super::*;
use crate::ast::types::{StructUnionType, UnpackedDimension};

impl Simulator {
    /// Evaluate a `#delay` expression to an integer number of simulator ticks.
    /// A real-valued delay (e.g. `#1.5`, or `#0.5` under a finer `\`timescale`)
    /// is rounded to the nearest tick — LRM §3.14.3 rounds delays to the time
    /// precision. Crucially this avoids reading a real Value's raw float *bits*
    /// as a huge integer (the old `to_u64()` did, scheduling the continuation
    /// astronomically far out so it never fired and the process was lost).
    pub(in crate::compiler::simulator) fn eval_delay_ticks(&mut self, d: &Expression) -> u64 {
        let precision_diff = self.current_precision_diff();
        self.eval_delay_ticks_with_precision(d, precision_diff)
    }

    pub(in crate::compiler::simulator) fn eval_delay_ticks_with_precision(
        &mut self,
        d: &Expression,
        precision_diff: i32,
    ) -> u64 {
        let v = self.eval_expr(d);
        self.delay_value_to_ticks(&v, d, precision_diff)
    }

    pub(in crate::compiler::simulator) fn delay_value_to_ticks(
        &mut self,
        v: &Value,
        d: &Expression,
        precision_diff: i32,
    ) -> u64 {
        // §3.14.3: `1step` is one tick of the global precision, whatever
        // the running scope's precision (#615).
        if matches!(&d.kind, ExprKind::SystemCall(__z)
            if matches!(&**__z, SystemCallData { name, .. } if name == super::elaborate::ONE_STEP_DELAY))
        {
            return 1;
        }
        self.delay_value_to_ticks_at(v, d.span, precision_diff)
    }

    /// [`Self::delay_value_to_ticks`] for a delay other than `1step`,
    /// given the delay expression's source span (for the warning).
    pub(in crate::compiler::simulator) fn delay_value_to_ticks_at(
        &mut self,
        v: &Value,
        span: crate::ast::Span,
        precision_diff: i32,
    ) -> u64 {
        let raw = if v.is_real {
            let f = v.to_f64();
            // Diagnose a pathological real delay: non-finite (NaN/inf) or
            // absurdly large. A huge `#delay` parks the process ~forever — which
            // reads as "the clock stopped" — and is almost always a bit-garbage
            // value (an IEEE-754 pattern read as a ~1e18 number) or a divide that
            // produced inf/NaN. Warn once per site so the offending delay names
            // itself in the log instead of silently freezing a clock.
            if (!f.is_finite() || f >= 1e15)
                && self.warned_delay_spikes.insert(span.start as usize)
            {
                let loc = self
                    .span_file_line_in(span, None)
                    .map(|l| format!(" at {}", l))
                    .unwrap_or_default();
                self.warn_delay_spike(f, &loc);
            }
            if f.is_finite() && f > 0.0 { f } else { 0.0 }
        } else {
            // §9.4.1 (#1717): a delay expression containing any X or Z bit
            // shall be interpreted as zero delay.
            if v.has_xz() {
                return 0;
            }
            return Self::quantize_integral_delay_ticks(v.to_u64().unwrap_or(0), precision_diff);
        };
        // §3.14.3: a delay rounds to the CURRENT MODULE's time precision, not
        // the (finer) global tick — `#1.55` in a 1ns/100ps module is 1.6ns,
        // and `#0.04` collapses to 0. `raw` is already tick-denominated (the
        // elaborator pre-scales by the module unit), so quantize to the
        // module-precision-per-tick grid. The grid ratio comes from EXPONENT
        // arithmetic (10^n is exact in f64 for small n; dividing seconds
        // values is not), and `round_time_units` keeps a half-grid delay
        // that arrived as x.49999999999996 from rounding the wrong way.
        Self::quantize_delay_ticks(raw, precision_diff)
    }

    /// §9.4.5, §10.4.2: a compiled `lhs <= #(d) rhs` to a whole variable
    /// (`Insn::NbaAssignDelayedReg`), scheduled exactly as
    /// `exec_nonblocking_assign_parts` and `exec_nba_value_assign` schedule
    /// the same statement: the delay rounded to the executing scope's
    /// precision (`eval_delay_ticks`), a zero delay into this time step's
    /// NBA region, any other into the delayed-NBA map `d` ticks out.
    pub(in crate::compiler::simulator) fn exec_compiled_delayed_nba(
        &mut self,
        d: &crate::compiler::bytecode::NbaAssignDelayedRegData,
        delay_val: &Value,
        val: Value,
    ) {
        let id = d.signal_id as usize;
        // `compile_nba_intra_delay` admits only ids that fit a `SigId`, so
        // never a `PackedMem` element id.
        debug_assert!(!super::packed_mem::is_packed_id(id));
        let precision_diff = self.current_precision_diff();
        let span = crate::ast::Span::new(d.delay_span.0, d.delay_span.1);
        let ticks = self.delay_value_to_ticks_at(delay_val, span, precision_diff);
        if ticks == 0 {
            let value = val.resize_for_assign(d.width);
            if self.nba_behind_queued_partial(id) {
                self.queue_slow_nba(NbaEntry {
                    value,
                    resolved_id: Some(id),
                    slow: None,
                });
            } else {
                self.nba_fast_index.insert(id, self.nba_fast.len());
                self.nba_fast.push(NbaFast {
                    block_index: 0,
                    signal_id: id,
                    value,
                    mask: None,
                });
            }
        } else {
            let v = self.fit_value_to_signal(id, &val);
            let seq = self.nba_seq_counter;
            self.nba_seq_counter += 1;
            self.delayed_nba_map
                .insert((self.time + ticks, seq), DelayedNba::Whole { id, val: v });
        }
    }

    fn warn_delay_spike(&self, f: f64, loc: &str) {
        eprintln!(
            "[xezim][warning] a #delay evaluated to a pathological real value {:.4e}{} \
                 at time {} — the process is parked far in the future, so a clock driven \
                 by it will appear to stop. This usually means the delay expression \
                 produced NaN/inf or IEEE-754 bit garbage.",
            f, loc, self.time
        );
    }

    /// Ticks of the run-time delay `v` of a compiled continuous assignment
    /// to signal `id` (`BlockingAssignDelayedReg`), converted as
    /// [`Self::delay_value_to_ticks`] converts the interpreter's: §3.14.3
    /// rounds a real to the module precision, `10^precision_diff` ticks, and
    /// §9.4.1 makes an x/z delay zero. A pathological real warns once per
    /// net, since the compiled store carries no source span.
    pub(in crate::compiler::simulator) fn compiled_delay_ticks(
        &mut self,
        v: &Value,
        id: usize,
        precision_diff: i32,
    ) -> u64 {
        if !v.is_real {
            if v.has_xz() {
                return 0;
            }
            return Self::quantize_integral_delay_ticks(v.to_u64().unwrap_or(0), precision_diff);
        }
        let f = v.to_f64();
        if (!f.is_finite() || f >= 1e15) && self.warned_delay_spikes.insert(usize::MAX - id) {
            let loc = format!(" for `{}`", self.name_for_id(id));
            self.warn_delay_spike(f, &loc);
        }
        let raw = if f.is_finite() && f > 0.0 { f } else { 0.0 };
        Self::quantize_delay_ticks(raw, precision_diff)
    }

    /// §3.14.1: `raw` global ticks rounded to the running scope's precision,
    /// 10^`precision_diff` ticks. A count of 2^52 or more is a whole number
    /// already: the relative nudge used before, `x * (1 + 1e-12)`, moved
    /// `#9200s` under a 1 ps precision with a 1 fs tick by 9.2 ns.
    #[inline]
    pub(in crate::compiler::simulator) fn quantize_delay_ticks(
        raw: f64,
        precision_diff: i32,
    ) -> u64 {
        use super::elaborate::{round_time_units, scale_pow10};
        if precision_diff > 0 {
            scale_pow10(
                round_time_units(scale_pow10(raw, -precision_diff)),
                precision_diff,
            ) as u64
        } else {
            raw.round() as u64
        }
    }

    /// §3.14.1, §9.4.1: an integral tick count rounded to the running scope's
    /// precision, 10^`precision_diff` ticks, ties away from zero, in integer
    /// arithmetic. Converting the count to binary64 first lost its low bits
    /// above 2^53 ticks (`#(64'd9007199254740993)` under 1 fs woke at
    /// ...992).
    #[inline]
    pub(in crate::compiler::simulator) fn quantize_integral_delay_ticks(
        raw: u64,
        precision_diff: i32,
    ) -> u64 {
        if precision_diff <= 0 {
            return raw;
        }
        match 10u64.checked_pow(precision_diff as u32) {
            Some(grid) => {
                let rem = raw % grid;
                (raw / grid + u64::from(rem >= grid - rem)).saturating_mul(grid)
            }
            // Half a grid step is more than any count: every count rounds to 0.
            None => 0,
        }
    }

    /// IEEE 1800-2017 §9.4.5 intra-assignment delay: `lhs = #d rhs` /
    /// `lhs <= #d rhs` is canonicalized at source level (see
    /// `crate::intra_delay`) into `lhs = $__xz_intra_delay(d, rhs)`.
    /// Returns `(delay_expr, rhs_expr)` when `rvalue` is that marker.
    /// §14.16 `cb.out <= ##N rhs` marker: returns (count_expr, rhs).
    pub(in crate::compiler::simulator) fn intra_cycle_marker(
        rvalue: &Expression,
    ) -> Option<(&Expression, &Expression)> {
        match &rvalue.kind {
            ExprKind::SystemCall(bx_system_call)
                if bx_system_call.name == crate::intra_delay::INTRA_CYCLE_MARKER && bx_system_call.args.len() == 2 =>
            {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                Some((&args[0], &args[1]))
            }
            _ => None,
        }
    }

    /// A blocking assignment's rvalue carries an intra-assignment delay or
    /// event control (the pre-parse markers), so executing it suspends.
    pub(in crate::compiler::simulator) fn intra_timing_suspends(rvalue: &Expression) -> bool {
        Self::intra_delay_marker(rvalue).is_some() || Self::intra_event_shape(rvalue).is_some()
    }

    /// For an intra-assignment event marker `$__xz_intra_ev(n, edge, sig,
    /// rhs)` (compact single-term form) or the generalized list marker
    /// `$__xz_intra_evl(n, rhs, N, e0,s0,i0, …)` (multi-term / `edge` /
    /// `iff`), return `(rhs_arg, terms)` where `terms` is one repeat's
    /// `(edge_arg_index, sig_expr, iff_expr)` list and `rhs_arg` is the arg
    /// holding the pre-saved RHS to assign. `edge_arg` values: 0 = plain
    /// level change (`@(sig)`), 1 = posedge, 2 = negedge, 3 = `edge`. An
    /// `iff` with no source guard is the `1'b1` always-true sentinel.
    pub(in crate::compiler::simulator) fn intra_event_shape(
        rvalue: &Expression,
    ) -> Option<(usize, Vec<(usize, Expression, Option<Expression>)>)> {
        let ExprKind::SystemCall(bx_system_call1) = &rvalue.kind else {
            return None;
        };let (name, args) = (&bx_system_call1.name, &bx_system_call1.args);
        let n = Self::read_int_lit(args.get(2));
        let len = match name.as_str() {
            crate::intra_delay::INTRA_EVENT_MARKER => 4,
            crate::intra_delay::INTRA_EVENT_LIST_MARKER => 3 + 3 * n,
            _ => return None,
        };
        if args.len() != len {
            return None;
        }
        if name == crate::intra_delay::INTRA_EVENT_MARKER {
            // (n, edge, sig, rhs)
            return Some((3, vec![(1, args[2].clone(), None)]));
        }
        // (n, rhs, N, e0,s0,i0, …)
        let mut terms = Vec::with_capacity(n);
        for k in 0..n {
            let base = 3 + 3 * k;
            terms.push((base, args[base + 1].clone(), Some(args[base + 2].clone())));
        }
        Some((1, terms))
    }

    /// Read a decimal integer `NumberLiteral`, or fall back to `0` (used for
    /// the list marker's term count `N` and edge codes, which the rewriter
    /// always emits as plain integer literals).
    fn read_int_lit(arg: Option<&Expression>) -> usize {
        match arg.map(|e| &e.kind) {
            Some(ExprKind::Number(n)) if matches!(&**n, NumberLiteral::Integer { .. }) => {
                let NumberLiteral::Integer { value, .. } = &**n else { unreachable!() };
                value.parse::<usize>().unwrap_or(0)
            }
            _ => 0,
        }
    }

    pub(in crate::compiler::simulator) fn intra_delay_marker(
        rvalue: &Expression,
    ) -> Option<(&Expression, &Expression)> {
        match &rvalue.kind {
            ExprKind::SystemCall(bx_system_call2)
                if bx_system_call2.name == crate::intra_delay::INTRA_DELAY_MARKER && bx_system_call2.args.len() == 2 =>
            {let (_name, args) = (&bx_system_call2.name, &bx_system_call2.args);
                Some((&args[0], &args[1]))
            }
            _ => None,
        }
    }

    /// Freeze a selected RHS before trying the array and scalar capture paths.
    /// Each path then sees the same label even when its selector calls a function.
    pub(in crate::compiler::simulator) fn freeze_array_rhs_selectors(
        &mut self,
        rhs: &Expression,
    ) -> Option<Expression> {
        let rhs = Self::unparen(rhs);
        if !self.has_any_arrays_2d_or_nd()
            || !matches!(rhs.kind, ExprKind::Index { .. })
            || Self::cond_expr_is_effect_free(rhs, false)
        {
            return None;
        }
        // Freeze just select chains on a name. Expressions that produce an
        // array by calling a function keep their own call-result handling.
        let mut base = rhs;
        let mut selects = 0;
        while let ExprKind::Index { expr, .. } = &base.kind {
            selects += 1;
            base = expr;
        }
        let name = match &base.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => self
                .expr_assoc_name(base)
                .unwrap_or_else(|| self.resolve_hier_name(h).into_owned()),
            ExprKind::MemberAccess(bx_member_access) if Self::operand_chain_effect_free(base) => {
                self.expr_assoc_name(base)?
            }
            _ => return None,
        };
        let rank = if self.has_array_2d(&name) {
            2
        } else {
            self.array_nd_opt(&name)?.0.len()
        };
        (rank > selects).then(|| self.freeze_conditional_path(rhs, true))
    }

    /// §10.10: capture a one-dimensional unpacked array in element order.
    pub(in crate::compiler::simulator) fn capture_array_rhs(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<Vec<Value>> {
        let dst = self.array_operand_name(lhs)?;
        if self.is_associative_array(&dst)
            || self.has_array_2d_or_nd(&dst)
            || self.queue_elem_struct(&dst).is_some()
        {
            return None;
        }
        let mut rhs = rhs;
        while let ExprKind::Paren(inner) = &rhs.kind {
            rhs = inner;
        }
        // Existing slice capture retains indexed direction and declared bounds.
        if matches!(rhs.kind, ExprKind::RangeSelect(_)) {
            return None;
        }
        let mut items = Vec::new();
        // §10.10.3: only the OUTER `{}` of an unpacked-array concatenation
        // delimits elements. A nested `{...}` — which is what each inner item
        // is, for a packed vector or a string — is a self-determined
        // concatenation that is a single element and must NOT be re-flattened
        // (that split a packed `{4'h1, 4'h2}` into two bytes and a string
        // `{"e3=", s}` into two elements, #1875).
        fn flatten<'a>(e: &'a Expression, out: &mut Vec<&'a Expression>) {
            match &e.kind {
                ExprKind::Concatenation(xs) => out.extend(xs.iter()),
                ExprKind::Paren(x) => match &x.kind {
                    ExprKind::Concatenation(xs) => out.extend(xs.iter()),
                    _ => out.push(x),
                },
                _ => out.push(e),
            }
        }
        if let ExprKind::AssignmentPattern(xs) = &rhs.kind {
            // §7.4.5: the items of a collection of arrays are rows, not
            // values; `capture_intra_pattern` captures each one nested.
            if !self.concat_has_non_array_elements(&dst) {
                return None;
            }
            // Positional patterns include already captured intra-assignment
            // operands. Keyed/default patterns retain their existing path.
            if !xs
                .iter()
                .all(|x| matches!(x, AssignmentPatternItem::Ordered(_)))
            {
                return None;
            }
            // §11.6.1: each item in the element type, as without the delay.
            let shape = self.intra_element_shape(&dst);
            let mut values = Vec::new();
            for x in xs {
                match &x.expr().kind {
                    // §10.9.1 `'{n{a, b}}`: the items, read once, repeated
                    // n times.
                    ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                        let n = self.eval_expr(count).to_u64().unwrap_or(0) as usize;
                        let once: Vec<Value> = exprs
                            .iter()
                            .map(|e| self.intra_item_value(shape.as_ref(), e))
                            .collect();
                        for _ in 0..n {
                            values.extend(once.iter().cloned());
                        }
                    }
                    _ => values.push(self.intra_item_value(shape.as_ref(), x.expr())),
                }
            }
            return Some(values);
        }
        if !matches!(
            rhs.kind,
            ExprKind::Concatenation(_) | ExprKind::Call(_)
        ) && self.array_operand_name(rhs).is_none()
        {
            return None;
        }
        flatten(rhs, &mut items);
        let expand_rows = self.concat_has_non_array_elements(&dst);
        Some(self.unpacked_concat_operand_values(items, expand_rows, None))
    }

    pub(in crate::compiler::simulator) fn saved_array_pattern(
        &mut self,
        values: Vec<Value>,
        span: crate::ast::Span,
    ) -> Expression {
        let items = values
            .into_iter()
            .map(|v| AssignmentPatternItem::Ordered(self.make_intra_saved_expr(v, span)))
            .collect();
        Expression::new(ExprKind::AssignmentPattern(items), span)
    }

    /// §9.4.5: capture the right-hand side of an intra-assignment timing
    /// control when the statement runs, against its target as an
    /// assignment without the timing control would evaluate it: at the
    /// target's width (§11.6.1), and a pattern shaped by a packed target
    /// (§10.9). A pattern for any other target takes its shape from the
    /// target only when it is stored, so each item's value is captured
    /// instead, keys and nesting kept, and the delayed store runs the
    /// pattern of captured values. Returns that right-hand side and the
    /// statement that frees the captured items after the store, if any.
    pub(in crate::compiler::simulator) fn capture_intra_rhs(
        &mut self,
        lvalue: &Expression,
        rhs: &Expression,
        span: crate::ast::Span,
    ) -> (Expression, Option<Statement>) {
        match self.capture_pending_intra_rhs(lvalue, rhs, span) {
            PendingIntraRhs::Value(val) => (self.make_intra_saved_expr(val, span), None),
            PendingIntraRhs::Expr { expr, release } => (expr, release),
        }
    }

    /// §9.4.5: capture the right-hand side of an intra-assignment timing
    /// control when the statement runs, returning a `PendingIntraRhs::Value`
    /// for all scalar/packed/handle/real/string targets (zero `intra_saved`
    /// map insertion, zero `idx.to_string()`, zero `$__xz_intra_saved` AST
    /// synthesis) or `PendingIntraRhs::Expr` for unpacked aggregate patterns
    /// and collection snapshots.
    pub(in crate::compiler::simulator) fn capture_pending_intra_rhs(
        &mut self,
        lvalue: &Expression,
        rhs: &Expression,
        span: crate::ast::Span,
    ) -> PendingIntraRhs {
        // §25.9: the interface instance the right-hand side names now.
        if let Some(bound) = self.capture_vif_rhs(lvalue, rhs) {
            return PendingIntraRhs::Expr {
                expr: Self::bound_iface_expr(bound.as_deref(), span),
                release: None,
            };
        }
        // §9.4.5: capture a computed receiver once before the array
        // probes. Leaf lookup can then use the held handle after the call.
        let rhs = Self::unparen(rhs);
        let frozen = if Self::recv_chain_call(rhs).is_some() {
            Some(self.freeze_conditional_path(rhs, true))
        } else {
            self.freeze_array_rhs_selectors(rhs)
        };
        let rhs = frozen.as_ref().unwrap_or(rhs);
        if let ExprKind::AssignmentPattern(items) = &lvalue.kind {
            let values = self.resolve_lhs_pattern_rhs_values(rhs, items.len());
            let slots: Vec<_> = (self.intra_saved_next..)
                .take(values.len())
                .collect();
            return PendingIntraRhs::Expr {
                expr: self.saved_array_pattern(values, span),
                release: Some(Self::intra_release_stmt(&slots, span)),
            };
        }
        let mut inner = rhs;
        while let ExprKind::Paren(e) = &inner.kind {
            inner = e;
        }
        // §11.4.11: a conditional of unpacked aggregates (`c ? '{1, 2} :
        // '{3, 4}`) selects its operand now, and that operand is captured.
        // An operand read through a call, or both operands merged under an
        // unknown condition, are already a snapshot taken now.
        if matches!(inner.kind, ExprKind::Conditional { .. })
            && let Some(selected) = self.selected_aggregate_rhs(Some(lvalue), inner)
        {
            if matches!(&selected.kind, ExprKind::Ident(h)
                if h.path.len() == 1 && h.path[0].name.name.starts_with("__xz_cond_aggregate_"))
            {
                return PendingIntraRhs::Expr {
                    expr: selected,
                    release: None,
                };
            }
            return self.capture_pending_intra_rhs(lvalue, &selected, span);
        }
        if let Some((expr, release)) = self.delayed_struct_collections_snapshot(inner, span) {
            return PendingIntraRhs::Expr { expr, release };
        }
        if let Some(values) = self.capture_array_rhs(lvalue, inner) {
            return PendingIntraRhs::Expr {
                expr: self.saved_array_pattern(values, span),
                release: None,
            };
        }
        // §9.4.5, §7.6: any other unpacked array (a whole multidimensional
        // array, a subarray or slice of one, an array of unpacked structs, a
        // class property's row) is read element by element now. It was
        // captured as one scalar, so the delayed store wrote zeros.
        if let Some((expr, release)) = self.delayed_struct_queue_snapshot(inner, span) {
            return PendingIntraRhs::Expr { expr, release };
        }
        if let Some((expr, release)) = self.unpacked_array_snapshot(inner, span) {
            return PendingIntraRhs::Expr { expr, release };
        }
        if matches!(inner.kind, ExprKind::AssignmentPattern(_)) {
            // A packed target shapes the pattern now; its value is the one
            // evaluation of the items (a second would repeat their calls).
            if let Some(v) = self.eval_pattern_for_lvalue(lvalue, inner) {
                return PendingIntraRhs::Value(v);
            }
            let mut slots = Vec::new();
            let shape = self.intra_target_shape(lvalue);
            let captured = self.capture_intra_pattern(inner, &mut slots, shape.as_ref());
            return PendingIntraRhs::Expr {
                expr: captured,
                release: Some(Self::intra_release_stmt(&slots, span)),
            };
        }
        PendingIntraRhs::Value(self.eval_target_rhs(lvalue, rhs))
    }

    pub(in crate::compiler::simulator) fn alloc_intra_cond_pid(&mut self) -> usize {
        let off = self.intra_cond_next;
        self.intra_cond_next = self.intra_cond_next.wrapping_add(1);
        INTRA_NBA_PID - 1 - (off as usize & 0x3FFF_FFFF)
    }

    /// Execute a deferred §9.4.5 intra-assignment write stored in a `ProcCont`.
    pub(in crate::compiler::simulator) fn exec_pending_intra_write(
        &mut self,
        intra: &PendingIntraWrite,
    ) {
        if intra.is_nba {
            let mut pushed_this = false;
            let mut pushed_cls = false;
            let mut pushed_root = false;
            let mut pushed_dyn = false;
            let mut saved_hint: Option<Option<String>> = None;
            let mut static_key: Option<String> = None;
            if let Some(ctx) = intra.nba_ctx.as_deref() {
                if let Some(ref hint) = ctx.scope_hint {
                    saved_hint = Some(self.name_resolve_hint.replace(Some(hint.clone())));
                }
                if let Some(h) = ctx.this_handle {
                    self.this_stack.push(Some(h));
                    pushed_this = true;
                }
                if let Some(ref cls) = ctx.class_context {
                    self.class_context_stack.push(Some(cls.clone()));
                    pushed_cls = true;
                }
                if let Some((ref name, ref val, ref declared)) = ctx.root_frame {
                    let class = declared.clone().or_else(|| {
                        val.to_u64()
                            .and_then(|h| self.heap.get(h as usize))
                            .and_then(|o| o.as_ref())
                            .map(|o| o.class_name.to_string())
                    });
                    let mut frame: HashMap<String, Value> = HashMap::default();
                    let mut types = self.take_pooled_types();
                    if let Some(c) = class {
                        types.0.insert(name.clone(), c);
                    }
                    frame.insert(name.clone(), val.clone());
                    self.push_local_frame_typed(frame, types);
                    pushed_root = true;
                }
                if let Some((ref bare, ref mapped)) = ctx.local_rename {
                    self.local_dyn.push(vec![(bare.clone(), mapped.clone())]);
                    pushed_dyn = true;
                }
                static_key = ctx.static_key.clone();
            }
            match &intra.rhs {
                PendingIntraRhs::Value(val) => {
                    let val = self.fill_into_real_target(&intra.target, val.clone());
                    if let Some(key) = static_key {
                        let w = self.infer_lhs_width(&intra.target);
                        self.enqueue_context_nba(
                            NbaEntry {
                                value: val.resize_for_assign(w),
                                resolved_id: None,
                                slow: Some(Box::new(NbaSlow {
                                    specialization: self.current_spec.clone(),
                                    elements: None,
                                    struct_pattern: None,
                                    lhs: None,
                                    static_key: Some(key),
                                    static_slice: None,
                                    this_handle: None,
                                    class_context: None,
                                    root_frame: intra
                                        .nba_ctx
                                        .as_deref()
                                        .and_then(|c| c.root_frame.clone()),
                                    local_rename: None,
                                    virtual_iface: None,
                                })),
                            },
                            0,
                        );
                    } else {
                        self.exec_nba_value_assign(
                            &intra.target,
                            &intra.target,
                            val,
                            Some(0),
                            None,
                            intra.rhs_is_string,
                        );
                    }
                }
                PendingIntraRhs::Expr { expr, release } => {
                    let dummy = Statement::new(
                        StatementKind::NonblockingAssign {
                            lvalue: intra.target.clone(),
                            delay: None,
                            rvalue: expr.clone(),
                        },
                        intra.span,
                    );
                    self.exec_nonblocking_assign_parts(
                        &dummy,
                        &intra.target,
                        None,
                        expr,
                        Some(0),
                    );
                    if let Some(release) = release
                        && let StatementKind::Expr(e) = &release.kind
                        && let ExprKind::SystemCall(bx_system_call3) = &e.kind
                    {let (name, args) = (&bx_system_call3.name, &bx_system_call3.args);
                        self.exec_system_task(name, args);
                    }
                }
            }
            if pushed_dyn {
                self.local_dyn.pop();
            }
            if pushed_root {
                self.pop_local_frame();
            }
            if pushed_cls {
                self.class_context_stack.pop();
            }
            if pushed_this {
                self.this_stack.pop();
            }
            if let Some(prev) = saved_hint {
                Self::recycle_string(
                    &mut self.hint_string_pool,
                    self.name_resolve_hint.replace(prev),
                );
            }
            return;
        }
        match &intra.rhs {
            PendingIntraRhs::Value(val) => {
                self.exec_pending_intra_blocking_value(
                    &intra.target,
                    val.clone(),
                    intra.rhs_is_string,
                );
            }
            PendingIntraRhs::Expr { expr, release } => {
                let dummy = Statement::new(
                    StatementKind::BlockingAssign {
                        lvalue: intra.target.clone(),
                        rvalue: expr.clone(),
                    },
                    intra.span,
                );
                self.exec_stmt_blocking_assign_body(&dummy, &intra.target, expr);
                if let Some(release) = release
                    && let StatementKind::Expr(e) = &release.kind
                    && let ExprKind::SystemCall(bx_system_call4) = &e.kind
                {let (name, args) = (&bx_system_call4.name, &bx_system_call4.args);
                    self.exec_system_task(name, args);
                }
            }
        }
    }

    pub(in crate::compiler::simulator) fn exec_pending_intra_blocking_value(
        &mut self,
        lvalue: &Expression,
        val: Value,
        rhs_is_string: bool,
    ) {
        if Self::lvalue_has_incdec_index(lvalue)
            && let Some(new_lhs) = self.rewrite_lvalue_index_side_effects(lvalue)
        {
            self.exec_pending_intra_blocking_value(&new_lhs, val, rhs_is_string);
            return;
        }
        let whole = matches!(lvalue.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_));
        if self.has_indexed_scopes()
            && whole
            && let Some(l) = self.inst_array_member_canon(lvalue)
        {
            self.exec_pending_intra_blocking_value(&l, val, rhs_is_string);
            return;
        }
        if whole && let Some(l) = self.vif_aggregate_canon(lvalue) {
            self.exec_pending_intra_blocking_value(&l, val, rhs_is_string);
            return;
        }
        if !self.active_union_tag.is_empty() || !self.tagged_union_strings.is_empty() {
            if let Some((Some(lname), _, _)) = self.tagged_union_dt_of_expr(lvalue) {
                class_metadata!(self.active_union_tag, remove(&lname));
                class_metadata!(self.tagged_union_strings, remove(&lname));
            } else if let ExprKind::Ident(lh) = &lvalue.kind
                && lh.path.len() == 1
                && lh.path[0].selects.is_empty()
            {
                let lname = self.resolve_hier_name(lh);
                class_metadata!(self.active_union_tag, remove(&*lname));
            }
        }
        let val = self.fill_into_real_target(lvalue, val);
        let val = if !val.is_real && !rhs_is_string && self.lvalue_is_string_target(lvalue) {
            val.sv_string_strip_nul()
        } else {
            val
        };
        self.assign_value(lvalue, &val);
        self.settle_after_proc_write();
    }

    /// Decode either intra-assignment event marker (`INTRA_EVENT_LIST_MARKER` or
    /// `INTRA_EVENT_MARKER`) into `(repeat_count, event_control, rhs_expr)`.
    pub(in crate::compiler::simulator) fn intra_event_parts<'e>(
        &mut self,
        rvalue: &'e Expression,
        span: crate::ast::Span,
    ) -> Option<(u64, crate::ast::stmt::EventControl, &'e Expression)> {
        let (rhs_arg, terms) = Self::intra_event_shape(rvalue)?;
        let ExprKind::SystemCall(bx_system_call5) = &rvalue.kind else {
            return None;
        };let args = &bx_system_call5.args;
        // §9.4.5 (#1717): a repeat count <= 0, X, or Z acts as if there is
        // no repeat construct (signed i64, never zero-extending negative
        // 32-bit values to ~4.29B).
        let nv = self.eval_expr(&args[0]);
        let n_val = if nv.has_xz() {
            0
        } else {
            nv.to_i64().unwrap_or(0)
        };
        let expr_list: Vec<EventExpr> = terms
            .into_iter()
            .map(|(edge_arg, sig, iff)| {
                let edge_code = self.eval_expr(&args[edge_arg]).to_u64().unwrap_or(0);
                EventExpr {
                    edge: match edge_code {
                        1 => Some(Edge::Posedge),
                        2 => Some(Edge::Negedge),
                        3 => Some(Edge::Edge),
                        _ => None,
                    },
                    expr: sig,
                    iff,
                    span,
                }
            })
            .collect();
        Some((
            n_val.max(0) as u64,
            crate::ast::stmt::EventControl::EventExpr(expr_list),
            &args[rhs_arg],
        ))
    }

    /// Re-park a `ProcCont` carrying a multi-event `PendingIntraWrite` that
    /// woke on a single-shot waiter (instance event, condition waiter, NBA
    /// region waiter, or due-now clocking event) with `remaining_events > 1`.
    pub(in crate::compiler::simulator) fn rearm_pending_intra_waiter(
        &mut self,
        pid: usize,
        pc: &ProcCont,
    ) {
        let mut next_pc = pc.clone();
        let Some(intra) = next_pc.pending_intra.as_deref_mut() else {
            return;
        };
        let Some(event) = intra.rearm_event.take() else {
            self.exec_pending_intra_write(intra);
            return;
        };
        let next_count = intra.remaining_events.saturating_sub(1);
        intra.remaining_events = next_count;
        let span = intra.span;
        let park_pid = if is_intra_nba_pid(pid) {
            INTRA_NBA_PID
        } else {
            pid
        };
        if next_count == 0 {
            let done = next_pc.pending_intra.take();
            if let Some(done) = done {
                self.exec_pending_intra_write(&done);
            }
            if !is_intra_nba_pid(pid) {
                self.run_process_stmts(pid, &next_pc);
            }
            return;
        }
        let null_body = Statement::new(StatementKind::Null, span);
        if let Err(unparked) =
            self.park_event_control_cont(park_pid, &event, next_count, &null_body, span, next_pc)
            && let Some(done) = unparked.pending_intra.as_deref()
        {
            self.exec_pending_intra_write(done);
            if !is_intra_nba_pid(pid) {
                let mut rest = unparked;
                rest.pending_intra = None;
                self.run_process_stmts(pid, &rest);
            }
        }
    }

    /// The struct value `e` (a call, a pattern, `q.pop_back()`) stored now as a
    /// struct of type `su` would be, read back as a pattern of its members.
    fn snapshot_struct_value(
        &mut self,
        e: &Expression,
        su: &StructUnionType,
        slots: &mut Vec<u64>,
    ) -> Expression {
        const ITEM: &str = "__xz_pattern_item__";
        self.reset_scratch_struct(ITEM, su);
        self.assign_pattern_or_leaf(ITEM, &DataType::Struct(su.clone()), e);
        self.snapshot_struct(ITEM, su, e.span, slots)
    }

    /// §7.2.1, §10.4.2: the value of `lvalue <= rvalue` read now, when the
    /// target is an unpacked struct with queue, dynamic or associative
    /// members, an array of them, or a struct in a static collection of a
    /// class: a pattern of the captured members and the
    /// statement that frees them. `None`, with nothing read, for another target.
    pub(in crate::compiler::simulator) fn capture_nba_struct(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<(Expression, Option<Statement>)> {
        // §7.2, §10.4.2: a nested struct in an object has no value of its own
        // to schedule, with or without collection members.
        // Nor has an element of a static collection (§8.9).
        let nested = self
            .class_nested_struct_read(lvalue)
            .or_else(|| self.static_collection_struct_elem(lvalue));
        if nested.is_none() && !self.struct_colls_possible() {
            return None;
        }
        let whole = nested.is_some();
        let in_object = !self.no_class_objects() && self.chain_may_name_struct_prop(lvalue);
        if !whole && !in_object && !self.root_may_hold_struct(lvalue) {
            return None;
        }
        let mut target = nested;
        if in_object && target.is_none() {
            target = self
                .class_struct_nba_target(lvalue)
                .or_else(|| self.class_member_struct_elem(lvalue).map(|(_, su)| su));
        }
        if target.is_none() && self.root_may_hold_struct(lvalue) {
            target = self
                .flat_member_name(lvalue)
                .and_then(|name| self.struct_copy_target(name).1);
        }
        let mut rhs = Self::unparen(rvalue);
        let Some(su) = target else {
            if let ExprKind::AssignmentPattern(items) = &rhs.kind {
                return self.capture_nba_struct_items(lvalue, items, rhs.span);
            }
            // A whole array of such structs is captured from a plain name.
            return self.delayed_struct_collections_snapshot(rhs, rhs.span);
        };
        if !whole && !self.struct_has_collection_member(&su) {
            return None;
        }
        let selected;
        if matches!(rhs.kind, ExprKind::Conditional { .. })
            && let Some(e) = self.selected_aggregate_rhs(Some(lvalue), rhs)
        {
            selected = e;
            rhs = &selected;
        }
        if let Some(captured) = self.delayed_struct_collections_snapshot(rhs, rhs.span) {
            return Some(captured);
        }
        let mut slots = Vec::new();
        let captured = self.snapshot_struct_value(rhs, &su, &mut slots);
        Some((captured, Some(Self::intra_release_stmt(&slots, rhs.span))))
    }

    /// §10.4.2, §10.9.1: the pattern `items` for the one-dimensional array of
    /// structs `lvalue`, each item read now with its collection members.
    /// `None`, with nothing read, for any other target or item.
    fn capture_nba_struct_items(
        &mut self,
        lvalue: &Expression,
        items: &[AssignmentPatternItem],
        span: crate::ast::Span,
    ) -> Option<(Expression, Option<Statement>)> {
        let name = self
            .expr_assoc_name(lvalue)
            .or_else(|| self.flat_member_name(lvalue))?;
        if self.has_array_2d_or_nd(&name) {
            return None;
        }
        let su = self.queue_elem_struct(&name)?;
        if !self.struct_has_collection_member(&su)
            || !items.iter().all(|item| {
                matches!(
                    item,
                    AssignmentPatternItem::Ordered(e)
                        | AssignmentPatternItem::Keyed(_, e)
                        | AssignmentPatternItem::Default(e)
                    if !matches!(
                        e.kind,
                        ExprKind::Replication(_) | ExprKind::Concatenation(_)
                    )
                )
            })
        {
            return None;
        }
        let mut slots = Vec::new();
        let mut captured = Vec::with_capacity(items.len());
        for item in items {
            captured.push(match item {
                AssignmentPatternItem::Ordered(e) => {
                    AssignmentPatternItem::Ordered(self.snapshot_struct_value(e, &su, &mut slots))
                }
                AssignmentPatternItem::Keyed(key, e) => AssignmentPatternItem::Keyed(
                    key.clone(),
                    self.snapshot_struct_value(e, &su, &mut slots),
                ),
                AssignmentPatternItem::Default(e) => {
                    AssignmentPatternItem::Default(self.snapshot_struct_value(e, &su, &mut slots))
                }
                other => other.clone(),
            });
        }
        Some((
            Expression::new(ExprKind::AssignmentPattern(captured), span),
            Some(Self::intra_release_stmt(&slots, span)),
        ))
    }

    /// §7.2.1 and §9.4.5: a struct is sampled with its collection
    /// members, including their lengths, keys and defaults.
    fn delayed_struct_collections_snapshot(
        &mut self,
        expr: &Expression,
        span: crate::ast::Span,
    ) -> Option<(Expression, Option<Statement>)> {
        if !matches!(
            expr.kind,
            ExprKind::Ident(_)
                | ExprKind::MemberAccess(_)
                | ExprKind::Index { .. }
                | ExprKind::RangeSelect(_)
        ) || !Self::operand_chain_effect_free(expr)
        {
            return None;
        }
        let mut slots = Vec::new();
        let snapshot = if let Some((array, extents, _)) = self.fixed_array_snapshot_shape(expr) {
            let su = self.queue_elem_struct(&array.root_name)?;
            if !self.struct_has_collection_member(&su) || array.names.iter().any(Option::is_none) {
                return None;
            }
            self.snapshot_struct_rows(&array.names, &extents, &su, span, &mut slots)
        } else if let Some((root, su)) = self.class_struct_part_storage(expr) {
            self.snapshot_struct(&root, &su, span, &mut slots)
        } else {
            let name = self
                .expr_assoc_name(expr)
                .or_else(|| self.class_struct_element_path(expr))
                .or_else(|| {
                    let (handle, prop) = self.class_prop_receiver(expr)?;
                    self.class_prop_struct(handle, &prop)?;
                    Some(format!("{handle}#{prop}"))
                })
                .or_else(|| self.flat_member_name(expr))?;
            let (storage, decl) = self.struct_copy_target(name.clone());
            let su = self
                .queue_elem_struct(&name)
                .or(decl)
                .or_else(|| self.struct_elem_type(expr))?;
            if !self.struct_has_collection_member(&su) {
                return None;
            }
            if let Some(size) = self.live_coll_size(&name) {
                if size > 1 << 20 {
                    return None;
                }
                let dim = UnpackedDimension::Unsized(span);
                return Some((
                    self.snapshot_struct_member(
                        &name,
                        &DataType::Struct(su),
                        &[dim],
                        span,
                        &mut slots,
                    ),
                    Some(Self::intra_release_stmt(&slots, span)),
                ));
            }
            if self.is_associative_array(&name) {
                return None;
            }
            self.snapshot_struct(&storage, &su, span, &mut slots)
        };
        Some((snapshot, Some(Self::intra_release_stmt(&slots, span))))
    }

    pub(in crate::compiler::simulator) fn struct_has_collection_member(
        &self,
        su: &StructUnionType,
    ) -> bool {
        su.members.iter().any(|member| {
            member.declarators.iter().any(|decl| {
                self.member_dims(&member.data_type, &decl.dimensions)
                    .iter()
                    .any(|dim| Self::coll_kind_of(std::slice::from_ref(dim)).is_some())
            }) || self
                .unpacked_struct_of(&member.data_type)
                .is_some_and(|nested| self.struct_has_collection_member(&nested))
        })
    }

    fn snapshot_struct_rows(
        &mut self,
        names: &[Option<String>],
        extents: &[usize],
        su: &StructUnionType,
        span: crate::ast::Span,
        slots: &mut Vec<u64>,
    ) -> Expression {
        let Some((_, remaining)) = extents.split_first() else {
            return self.snapshot_struct(names[0].as_deref().unwrap(), su, span, slots);
        };
        let stride = remaining.iter().product::<usize>();
        let items = names
            .chunks(stride)
            .map(|row| {
                AssignmentPatternItem::Ordered(
                    self.snapshot_struct_rows(row, remaining, su, span, slots),
                )
            })
            .collect();
        Expression::new(ExprKind::AssignmentPattern(items), span)
    }

    /// Whether `e` is `q.pop_front()` or `q.pop_back()` in either parse shape.
    fn is_pop_call(e: &Expression) -> bool {
        let ExprKind::Call(call) = &Self::unparen(e).kind else {
            return false;
        };
        let method = match &call.func.kind {
            ExprKind::MemberAccess(access) => Some(access.member.name.as_str()),
            ExprKind::Ident(h) if h.path.len() >= 2 => h.path.last().map(|s| s.name.name.as_str()),
            _ => None,
        };
        matches!(method, Some("pop_front" | "pop_back"))
    }

    /// §7.4.5, §7.5, §7.8, §7.10: the row `e` selects from a collection
    /// whose elements are arrays (`q[1]` of `int q[$][$]` or `row_t q[$]`),
    /// or that whole collection (`q`), read now as a pattern nested like its
    /// remaining dimensions. None, with no select evaluated, when `e` is
    /// neither.
    fn capture_collection_row(
        &mut self,
        e: &Expression,
        slots: &mut Vec<u64>,
    ) -> Option<Expression> {
        use crate::compiler::elaborate::Dim;
        let (root, selects) = Self::split_row_selects(e);
        let named = matches!(root.kind, ExprKind::Ident(_) | ExprKind::MemberAccess(_));
        if !named {
            return None;
        }
        let name = self
            .expr_assoc_name(&root)
            .or_else(|| self.pending_coll_dst(&root))
            .or_else(|| self.flat_member_name(&root))?;
        let dims = self.root_coll_shape(&name)?.dims.clone();
        if dims.len() < 2 || selects.len() >= dims.len() || dims.iter().all(|d| matches!(d, Dim::Fixed(_))) {
            return None;
        }
        let dt = self
            .class_member_coll_type(&name)
            .cloned()
            .or_else(|| self.p_elem_type(&name))?;
        let declared = self.unpacked_decl_dims_of(&name).unwrap_or_default();
        let literal = |v: i64| Box::new(Self::int_literal_expr(v, e.span));
        let mut rest = Vec::new();
        for (k, dim) in dims.iter().enumerate().skip(selects.len()) {
            rest.push(match dim {
                Dim::Dyn => UnpackedDimension::Unsized(e.span),
                Dim::Queue => UnpackedDimension::Queue {
                    max_size: None,
                    span: e.span,
                },
                Dim::Assoc(_) => UnpackedDimension::Associative {
                    data_type: None,
                    span: e.span,
                },
                Dim::Fixed(bounds) => {
                    let (lo, hi) = (*bounds)?;
                    // The declared bounds may leave out a dynamic dimension,
                    // so they are matched from the last one.
                    let descending = declared
                        .len()
                        .checked_sub(dims.len() - k)
                        .is_some_and(|i| declared[i] == (hi, lo));
                    let (left, right) = if descending { (hi, lo) } else { (lo, hi) };
                    UnpackedDimension::Range {
                        left: literal(left),
                        right: literal(right),
                        span: e.span,
                    }
                }
            });
        }
        let mut row = name;
        let mut base = root;
        for index in &selects {
            // §7.10.1: `$` is the last element of the collection selected.
            let index = self.capture_index_literal(index, &base);
            row = if self.is_associative_array(&row) {
                let key = self.eval_assoc_key(&row, &index)?;
                Self::name_with_key(&row, &key.to_canon_string())
            } else {
                let i = self.eval_expr(&index).to_index()?;
                Self::name_with_index(&row, i)
            };
            base = Expression::new(
                ExprKind::Index {
                    expr: Box::new(base),
                    index: Box::new(index),
                },
                e.span,
            );
        }
        Some(self.snapshot_struct_member(&row, &dt, &rest, e.span, slots))
    }

    /// Give every member of the scratch struct `name` its default value
    /// (§6.8), so it keeps nothing of the struct it held before.
    pub(in crate::compiler::simulator) fn reset_scratch_struct(
        &mut self,
        name: &str,
        su: &StructUnionType,
    ) {
        let mut leaves = Vec::new();
        self.unpacked_struct_leaf_defaults(name, su, 0, &mut leaves);
        for (leaf, value, _) in leaves {
            self.set_signal_value_by_name(&leaf, value);
        }
        for (member, kind, dt, string_key) in self.struct_coll_members(su) {
            let member = format!("{name}.{member}");
            if !self.ensure_struct_member_coll(&member) {
                self.register_struct_member_coll_as(&member, kind, &dt, string_key);
            }
            self.clear_coll(&member, kind);
        }
    }

    fn snapshot_struct(
        &mut self,
        name: &str,
        su: &StructUnionType,
        span: crate::ast::Span,
        slots: &mut Vec<u64>,
    ) -> Expression {
        let mut items = Vec::new();
        for member in &su.members {
            for decl in &member.declarators {
                let path = format!("{name}.{}", decl.name.name);
                let dims = self.member_dims(&member.data_type, &decl.dimensions);
                let value =
                    self.snapshot_struct_member(&path, &member.data_type, &dims, span, slots);
                items.push(AssignmentPatternItem::Ordered(value));
            }
        }
        Expression::new(ExprKind::AssignmentPattern(items), span)
    }

    fn snapshot_struct_member(
        &mut self,
        name: &str,
        dt: &DataType,
        dims: &[UnpackedDimension],
        span: crate::ast::Span,
        slots: &mut Vec<u64>,
    ) -> Expression {
        let Some((dim, tail)) = dims.split_first() else {
            if let Some(su) = self.unpacked_struct_of(dt) {
                return self.snapshot_struct(name, &su, span, slots);
            }
            let v = self.struct_leaf_value(name).unwrap_or_else(|| {
                let width = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                self.formal_type_default(dt, width.max(1))
            });
            return self.kept_item(v, span, slots);
        };
        let mut items = Vec::new();
        let dim = std::slice::from_ref(dim);
        match Self::coll_kind_of(dim) {
            Some(StructCollKind::Assoc) => {
                for key in self.assoc_top_level_keys(name) {
                    let key_value = if self.is_string_keyed_array(name) {
                        Expression::new(
                            ExprKind::StringLiteral(Self::name_key_value(&key).to_sv_string()),
                            span,
                        )
                    } else {
                        let key_value = self.assoc_foreach_key_value(name, &key);
                        self.value_method_arg_expr(&key_value)
                    };
                    let value = self.snapshot_struct_member(
                        &format!("{name}[{key}]"),
                        dt,
                        tail,
                        span,
                        slots,
                    );
                    items.push(AssignmentPatternItem::Keyed(key_value, value));
                }
                let default = self.assoc_default_val(name);
                if let Some(default) = default {
                    items.push(AssignmentPatternItem::Default(
                        self.value_method_arg_expr(&default),
                    ));
                }
            }
            kind => {
                let indices = if kind.is_some() {
                    (0..self.get_queue_size(name) as i64).collect()
                } else {
                    self.member_dim_indices(dim)
                        .and_then(|mut dims| dims.pop())
                        .unwrap_or_default()
                };
                for index in indices {
                    let value = self.snapshot_struct_member(
                        &format!("{name}[{index}]"),
                        dt,
                        tail,
                        span,
                        slots,
                    );
                    items.push(AssignmentPatternItem::Ordered(value));
                }
            }
        }
        Expression::new(ExprKind::AssignmentPattern(items), span)
    }

    /// §7.6 and §9.4.5: a whole queue or dynamic array of unpacked
    /// structs needs both its live length and each element's field values.
    fn delayed_struct_queue_snapshot(
        &mut self,
        e: &Expression,
        span: crate::ast::Span,
    ) -> Option<(Expression, Option<Statement>)> {
        if !matches!(e.kind, ExprKind::Ident(_) | ExprKind::MemberAccess(_))
            || !Self::operand_chain_effect_free(e)
        {
            return None;
        }
        let name = self.array_operand_name(e)?;
        let size = self.live_coll_size(&name)?;
        let su = self.queue_elem_struct(&name)?;
        if size == 0 {
            return Some((Expression::new(ExprKind::Concatenation(Vec::new()), span), None));
        }
        if size > 1 << 20 {
            return None;
        }
        let suffixes = self.unpacked_struct_leaf_keys("", &su);
        let mut rows = Vec::new();
        for i in 0..size {
            for (suffix, width, _) in &suffixes {
                if *width > 0 {
                    let value = self
                        .struct_leaf_value(&format!("{name}[{i}]{suffix}"))
                        .unwrap_or_else(|| Value::new(*width));
                    rows.push((format!("[{i}]{suffix}"), value));
                }
            }
        }
        let mut slots = Vec::new();
        let pattern = self.kept_element_pattern(Self::leaf_rows(rows), span, &mut slots);
        Some((pattern, Some(Self::intra_release_stmt(&slots, span))))
    }

    /// The statement that frees the captured pattern items `slots` once the
    /// store that reads them has run.
    fn intra_release_stmt(slots: &[u64], span: crate::ast::Span) -> Statement {
        let args = slots
            .iter()
            .map(|&idx| Self::intra_slot_literal(idx, span))
            .collect();
        Statement::new(
            StatementKind::Expr(Expression::new(
                ExprKind::SystemCall(Box::new(SystemCallData {
                    name: INTRA_RELEASE_MARKER.to_string(),
                    args,
                })),
                span,
            )),
            span,
        )
    }

    /// §7.6, §9.4.5: the unpacked array `e` (see `unpacked_array_leaves`)
    /// read now, as an assignment pattern of the captured elements nested
    /// like the array, with the statement that frees them after the store.
    /// None, with nothing read, when `e` names no such array.
    pub(in crate::compiler::simulator) fn unpacked_array_snapshot(
        &mut self,
        e: &Expression,
        span: crate::ast::Span,
    ) -> Option<(Expression, Option<Statement>)> {
        let e = Self::unparen(e);
        if !matches!(
            e.kind,
            ExprKind::Ident(_)
                | ExprKind::Index { .. }
                | ExprKind::RangeSelect(_)
                | ExprKind::MemberAccess(_)
        ) {
            return None;
        }
        let leaves = self.unpacked_array_leaves(e)?;
        let rows = Self::leaf_rows(leaves);
        let mut slots = Vec::new();
        let captured = self.kept_element_pattern(rows, span, &mut slots);
        Some((captured, Some(Self::intra_release_stmt(&slots, span))))
    }

    /// §7.6: the pattern to assign for `lvalue = rvalue`, whole arrays, when
    /// either is a fixed array member of a structure that a subroutine frame
    /// or an object holds: such a member has no store of its own to copy.
    pub(in crate::compiler::simulator) fn held_struct_array_copy(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<(Expression, Option<Statement>)> {
        let source = self.held_struct_array_member(rvalue);
        if source.is_none() && self.held_struct_array_member(lvalue).is_none() {
            return None;
        }
        if let Some(captured) = self.unpacked_array_snapshot(rvalue, rvalue.span) {
            return Some(captured);
        }
        let (base, member, indices) = source?;
        let rows = indices
            .iter()
            .map(|index| {
                let value = self.eval_expr(&Self::read_elem_path(&base, &member, index));
                (index.iter().map(i64::to_string).collect(), value)
            })
            .collect();
        let mut slots = Vec::new();
        let captured = self.kept_element_pattern(rows, rvalue.span, &mut slots);
        Some((captured, Some(Self::intra_release_stmt(&slots, rvalue.span))))
    }

    /// Leaf paths (`[1][0]`, `[1].a`) split into one step per dimension or
    /// member, in declared order, so `kept_element_pattern` nests them.
    fn leaf_rows(leaves: Vec<(String, Value)>) -> Vec<(Vec<String>, Value)> {
        leaves
            .into_iter()
            .map(|(suffix, v)| {
                let path = suffix
                    .split(['[', '.'])
                    .filter(|c| !c.is_empty())
                    .map(|c| c.trim_end_matches(']').to_string())
                    .collect();
                (path, v)
            })
            .collect()
    }

    /// The pattern `e` with each item's value captured (`capture_intra_rhs`),
    /// each in the type of the element `shape` matches it to, if known.
    fn capture_intra_pattern(
        &mut self,
        e: &Expression,
        slots: &mut Vec<u64>,
        shape: Option<&super::intra_pattern_shape::ItemShape>,
    ) -> Expression {
        use crate::ast::expr::AssignmentPatternItem as Item;
        match &e.kind {
            ExprKind::Paren(inner) => self.capture_intra_pattern(inner, slots, shape),
            ExprKind::AssignmentPattern(items) => {
                if let Some(super::intra_pattern_shape::ItemShape::Struct(su)) = shape {
                    let members = su.members.iter().map(|m| m.declarators.len()).sum();
                    if let Some(expanded) = self.struct_replication_items(su, items, members) {
                        // §10.9.2: each replicated member takes its own type.
                        // Capturing the repeated expression in only the first
                        // member's type loses wider bits and four-state values.
                        let expanded = expanded
                            .into_iter()
                            .map(|e| Item::Ordered(e.clone()))
                            .collect();
                        let pattern = Expression::new(ExprKind::AssignmentPattern(expanded), e.span);
                        return self.capture_intra_pattern(&pattern, slots, shape);
                    }
                }
                let shapes = match shape {
                    Some(s) => self.intra_item_shapes(s, items),
                    None => Vec::new(),
                };
                let mut out = Vec::with_capacity(items.len());
                for (k, item) in items.iter().enumerate() {
                    let sh = shapes.get(k).and_then(Option::as_ref);
                    out.push(match item {
                        Item::Ordered(x) => Item::Ordered(self.capture_intra_pattern(x, slots, sh)),
                        Item::Named(n, x) => {
                            Item::Named(n.clone(), self.capture_intra_pattern(x, slots, sh))
                        }
                        Item::Typed(t, x) => {
                            Item::Typed(t.clone(), self.capture_intra_pattern(x, slots, sh))
                        }
                        Item::Default(x) => Item::Default(self.capture_intra_pattern(x, slots, sh)),
                        Item::Keyed(k, x) => {
                            Item::Keyed(k.clone(), self.capture_intra_pattern(x, slots, sh))
                        }
                    });
                }
                Expression::new(ExprKind::AssignmentPattern(out), e.span)
            }
            // `'{n{a, b}}`: the count stays, the items are captured, each
            // matched to an element as the replication is.
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                let mut out = Vec::with_capacity(exprs.len());
                for x in exprs {
                    out.push(self.capture_intra_pattern(x, slots, shape));
                }
                Expression::new(
                    ExprKind::Replication(Box::new(ReplicationData {
                        count: count.clone(),
                        exprs: out,
                    })),
                    e.span,
                )
            }
            _ => {
                // §7.10.1, §11.4.2: a select that is not a plain read
                // (`q[$]`, `q[q.size() - 1]`, `q[i++]`) names its element
                // once, before the members of a struct element are read.
                let folded = matches!(
                    shape,
                    Some(super::intra_pattern_shape::ItemShape::Struct(_))
                )
                .then(|| self.rewrite_lvalue_index_side_effects(e))
                .flatten();
                let e = folded.as_ref().unwrap_or(e);
                // §7.4.5, §7.10, §10.9.1: a row of a collection of arrays
                // (`'{q[1], q[0]}` of `int q[$][$]`) supplies its elements.
                if let Some(row) = self.capture_collection_row(e, slots) {
                    return row;
                }
                // §10.9.1: an array matched to a sub-array (`'{wc, wc}`)
                // supplies its elements, read now.
                // A target whose shape is not known here (a class property,
                // a member path) takes an array item the same way: an
                // unpacked array is only ever matched to a sub-array.
                if !matches!(
                    shape,
                    Some(
                        super::intra_pattern_shape::ItemShape::Leaf(_)
                            | super::intra_pattern_shape::ItemShape::Struct(_)
                    )
                ) && let Some(elems) = self.array_item_elements(e)
                {
                    // `[1][0]` or, for an element that is an unpacked
                    // struct, `[1].a`: one path step per dimension or member,
                    // in declared order, so the steps nest positionally.
                    let rows = Self::leaf_rows(elems);
                    return self.kept_element_pattern(rows, e.span, slots);
                }
                // §7.2, §10.9.2: a whole unpacked struct matched to a struct
                // element (`'{sa[1], sa[0]}`) has no value of its own, only
                // member leaves: each is read now, nested like the members.
                // Captured as one value, it filled every member with it. A
                // class property's target has no known shape; an element of
                // its struct array (`'{ks[1], ks[0]}`) is recognized by itself.
                let elem_su = match shape {
                    Some(super::intra_pattern_shape::ItemShape::Struct(su)) => Some(su.clone()),
                    None if matches!(e.kind, ExprKind::Index { .. }) => self.struct_elem_type(e),
                    _ => None,
                };
                if let Some(su) = elem_su
                    && matches!(
                        e.kind,
                        ExprKind::Ident(_) | ExprKind::Index { .. } | ExprKind::MemberAccess(_)
                    )
                    && Self::cond_expr_is_effect_free(e, false)
                    && !su.members.iter().any(|m| {
                        m.declarators.iter().any(|d| {
                            d.dimensions.iter().any(|dim| {
                                !matches!(
                                    dim,
                                    crate::ast::types::UnpackedDimension::Range { .. }
                                        | crate::ast::types::UnpackedDimension::Expression { .. }
                                )
                            })
                        })
                    })
                {
                    let mut leaves = Vec::new();
                    self.unpacked_struct_leaves("", e, &su, 0, &mut leaves);
                    if !leaves.is_empty() {
                        let values = leaves
                            .into_iter()
                            .map(|(key, leaf, _, _)| (key, self.eval_expr(&leaf)))
                            .collect();
                        return self.kept_element_pattern(Self::leaf_rows(values), e.span, slots);
                    }
                }
                // §7.2, §13.4.1: any other struct-valued item (a call, a
                // conditional, `q.pop_back()`, a struct with a dynamic
                // member) is stored now as an element of its type would be,
                // and its members are read back from there.
                if let Some(super::intra_pattern_shape::ItemShape::Struct(su)) = shape
                    && (Self::is_pop_call(e) || self.expr_is_struct_pattern_item(e, su))
                {
                    if Self::operand_chain_effect_free(e)
                        && let Some(source) = self
                            .flat_member_name(e)
                            .filter(|name| self.struct_storage_exists(name, su))
                    {
                        return self.snapshot_struct(&source, su, e.span, slots);
                    }
                    return self.snapshot_struct_value(e, su, slots);
                }
                let val = self.intra_item_value(shape, e);
                self.kept_item(val, e.span, slots)
            }
        }
    }

    /// A captured value as an item of the pattern the delayed store runs.
    fn kept_item(
        &mut self,
        val: Value,
        span: crate::ast::Span,
        slots: &mut Vec<u64>,
    ) -> Expression {
        let idx = self.intra_saved_next;
        self.intra_saved_next += 1;
        self.intra_saved.insert(idx, val);
        slots.push(idx);
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: INTRA_KEPT_MARKER.to_string(),
                args: vec![Self::intra_slot_literal(idx, span)],
            })),
            span,
        )
    }

    /// Captured array elements, each with its index path, as a pattern
    /// nested by dimension in declared order.
    fn kept_element_pattern(
        &mut self,
        rows: Vec<(Vec<String>, Value)>,
        span: crate::ast::Span,
        slots: &mut Vec<u64>,
    ) -> Expression {
        let mut items = Vec::new();
        let mut rows = rows.into_iter().peekable();
        while let Some((mut path, v)) = rows.next() {
            if path.len() <= 1 {
                items.push(AssignmentPatternItem::Ordered(
                    self.kept_item(v, span, slots),
                ));
                continue;
            }
            let head = path.remove(0);
            let mut group = vec![(path, v)];
            while rows.peek().is_some_and(|(p, _)| p.first() == Some(&head)) {
                let Some((mut p, v)) = rows.next() else {
                    break;
                };
                p.remove(0);
                group.push((p, v));
            }
            items.push(AssignmentPatternItem::Ordered(
                self.kept_element_pattern(group, span, slots),
            ));
        }
        Expression::new(ExprKind::AssignmentPattern(items), span)
    }

    pub(in crate::compiler::simulator) fn intra_slot_literal(
        idx: u64,
        span: crate::ast::Span,
    ) -> Expression {
        Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: Some(64),
                signed: false,
                base: NumberBase::Decimal,
                // The literal cache is skipped by checkpoint serialization.
                // Keep the slot in the literal itself for restore and release.
                value: idx.to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(Some((idx, 0u64, 64u32))),
            })),
            span,
        )
    }

    /// Stash a §9.4.5 RHS value evaluated at statement-execution time and
    /// synthesize the `$__xz_intra_saved(idx)` expression that retrieves it
    /// when the delayed assignment finally runs — the pre-computed Value
    /// survives process rescheduling this way.
    pub(in crate::compiler::simulator) fn make_intra_saved_expr(
        &mut self,
        val: Value,
        span: crate::ast::Span,
    ) -> Expression {
        let idx = self.intra_saved_next;
        self.intra_saved_next += 1;
        self.intra_saved.insert(idx, val);
        Expression::new(
            ExprKind::SystemCall(Box::new(SystemCallData {
                name: INTRA_SAVED_MARKER.to_string(),
                args: vec![Self::intra_slot_literal(idx, span)],
            })),
            span,
        )
    }
}
