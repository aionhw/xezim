//! Statement execution.

use super::*;

impl Simulator {
    /// Outlined from `exec_statement` so the dispatcher's stack frame
    /// stays small: this arm's locals inflated every call's frame (the
    /// dispatcher recursed with a 7.8 KB frame per level).
    #[inline(never)]

    /// §10.6.1/§10.6.2 concatenation LHS on `assign`/`deassign`/
    /// `force`/`release` (#1873 item 2): a concat target is decomposed into
    /// its member signals, each driven by the corresponding bit slice of the
    /// RHS (fitted to the concat's total width, MSB-first). Each member is
    /// tracked as its own override so a change to the source re-slices and
    /// re-drives every member on refresh (mirroring the plain `assign_value`
    /// concat fill), and `deassign`/`release` on the concat releases every
    /// member. Returns `true` if `lvalue` was a concatenation and every
    /// member was handled here.
    fn apply_concat_override(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        is_force: bool,
    ) -> bool {
        let ExprKind::Concatenation(parts) = &lvalue.kind else {
            return false;
        };
        let tw: u32 = parts.iter().map(|p| self.infer_lhs_width(p)).sum();
        if tw == 0 {
            return true;
        }
        let mut rv = self.eval_override(|sim| {
            if Self::rhs_takes_context(rvalue) {
                sim.eval_target_rhs(lvalue, rvalue)
            } else {
                sim.eval_expr(rvalue)
            }
        });
        if rv.width != tw {
            rv = if rv.is_real {
                Value::from_real_wrapped(rv.to_f64(), tw.max(1))
            } else {
                rv.resize_for_assign(tw)
            };
        }
        self.decompose_apply_concat_lhs(lvalue, &rv, rvalue, tw as usize - 1, 0, tw, is_force);
        true
    }

    /// Recursively apply concat members, drilling into nested concatenations
    /// down to individual signals so each leaf is armed as its own override
    /// (releasing/overwriting a prior entry with the same name). `hi`/`lo`
    /// are the absolute bit range of `lvalue` within the whole top-level
    /// concat (fitted to `tw`); a leaf is applied with slice `(hi, lo, tw)`.
    fn decompose_apply_concat_lhs(
        &mut self,
        lvalue: &Expression,
        rv: &Value,
        rvalue: &Expression,
        hi: usize,
        lo: usize,
        tw: u32,
        is_force: bool,
    ) {
        let ExprKind::Concatenation(parts) = &lvalue.kind else {
            let pv = rv.range_select(hi, lo);
            self.apply_single_pc_override(
                lvalue,
                &pv,
                rv,
                rvalue,
                Some((hi as u32, lo as u32, tw)),
                is_force,
            );
            return;
        };
        let mut off = lo; // cursor walks upward, LSB-first across the concat
        for part in parts.iter().rev() {
            let pw = self.infer_lhs_width(part);
            if pw == 0 {
                continue;
            }
            let p_hi = off + pw as usize - 1;
            let p_lo = off;
            if let ExprKind::Concatenation(_) = &part.kind {
                self.decompose_apply_concat_lhs(part, rv, rvalue, p_hi, p_lo, tw, is_force);
            } else {
                let pv = rv.range_select(p_hi, p_lo);
                self.apply_single_pc_override(
                    part,
                    &pv,
                    rv,
                    rvalue,
                    Some((p_hi as u32, p_lo as u32, tw)),
                    is_force,
                );
            }
            off += pw as usize;
        }
    }

    /// Apply one member override of a concat (or a whole-target override
    /// with `slice = None`) through the two-layer proc-assign/force model.
    /// `whole` is the value of `rvalue` in the concatenation's width, which
    /// `v`, the member's bits, is part of.
    #[inline(never)]
    fn apply_single_pc_override(
        &mut self,
        lvalue: &Expression,
        v: &Value,
        whole: &Value,
        rvalue: &Expression,
        slice: Option<(u32, u32, u32)>,
        is_force: bool,
    ) {
        // §11.5.1: a member with an x or z index selects nothing.
        if slice.is_some() && self.force_index_xz(lvalue) {
            return;
        }
        // §10.6.2: a member that is part of a signal (`force {v[7:4], w} =
        // e`) is a part force of that signal, on its bits of the
        // concatenation's value.
        if is_force
            && slice.is_some()
            && matches!(
                lvalue.kind,
                ExprKind::Index { .. }
                    | ExprKind::RangeSelect { .. }
                    | ExprKind::MemberAccess { .. }
                    | ExprKind::Ident(_)
            )
            && let Some((sel, clip)) = self.force_select_part(lvalue)
        {
            let slice = Self::clip_force_slice(slice, clip, sel.3);
            let whole_id = self.whole_part_target(lvalue, &sel);
            self.force_partial_slice(sel, rvalue, slice, Some(whole.clone()));
            if whole_id.is_some() && self.vpi_cb_mask != 0 {
                self.vpi_notify_override(vpi_cb::CB_FORCE, whole_id);
            }
            return;
        }
        let target = self.force_target(lvalue);
        let vpi_target = target.as_ref().map(|(_, id)| *id);
        if let Some((_, Some(id))) = &target {
            self.note_late_override_hit(*id);
        }

        if is_force {
            if let Some((_, Some(id))) = &target {
                let id = *id;
                self.unforce_cell(id);
                self.force_active_ids.insert(id);
            }
            if let Some((name, _)) = &target {
                self.forced_names.remove(name);
            }
            self.assign_value(lvalue, v);
            self.ctl_note_deposit(lvalue);
            match &target {
                Some((name, Some(id))) => {
                    self.force_cell(*id, v.clone());
                    self.arm_force_expr_slice(name.clone(), lvalue, rvalue, slice);
                }
                Some((name, None)) => {
                    self.forced_names.insert(name.clone());
                    self.arm_force_expr_slice(name.clone(), lvalue, rvalue, slice);
                }
                None => self.untracked_override_write = true,
            }
        } else {
            if let Some((_, Some(id))) = &target {
                let id = *id;
                self.proc_assign_signals.insert(id, v.clone());
                if self.partial_forces.contains_key(&id) && !self.force_active_ids.contains(&id) {
                    // §10.6.1: the assign drives the bits a part force
                    // leaves free.
                    self.refresh_partial_force(id, lvalue, false);
                } else if !self.force_active_ids.contains(&id)
                    && !self.partial_forces.contains_key(&id)
                {
                    self.unforce_cell(id);
                    self.assign_value(lvalue, v);
                    self.ctl_note_deposit(lvalue);
                    if is_packed_id(id) {
                        self.packed.release_forced(id);
                        self.forced_signals.insert(id, v.clone());
                    } else {
                        let stored = self.signal_table.get(id).cloned().unwrap_or(v.clone());
                        self.forced_signals.insert(id, stored);
                    }
                }
            } else if let Some((name, None)) = &target {
                self.proc_assign_names.insert(name.clone());
                if !self.forced_names.contains(name) {
                    self.forced_names.remove(name);
                    self.assign_value(lvalue, v);
                    self.ctl_note_deposit(lvalue);
                    self.forced_names.insert(name.clone());
                }
            } else {
                self.assign_value(lvalue, v);
                self.untracked_override_write = true;
            }
            self.arm_proc_assign_expr_slice(
                target.as_ref().map(|(n, _)| n.clone()).unwrap_or_default(),
                lvalue,
                rvalue,
                slice,
            );
        }
        if let Some(sig) = vpi_target {
            if self.vpi_cb_mask != 0 {
                let reason = if is_force { vpi_cb::CB_FORCE } else { vpi_cb::CB_ASSIGN };
                self.vpi_notify_override(reason, sig);
            }
        }
    }

    /// §10.6.1/§10.6.2 concatenation LHS on `deassign`/`release`: release
    /// every member signal of the concat. Returns `true` when `lvalue` is a
    /// concatenation. (Release of a variable keeps its last value, so the
    /// members are simply removed from the override layer.)
    fn release_concat_override(&mut self, lvalue: &Expression, is_release: bool) -> bool {
        let ExprKind::Concatenation(parts) = &lvalue.kind else {
            return false;
        };
        for part in parts {
            if let ExprKind::Concatenation(_) = &part.kind {
                self.release_concat_override(part, is_release);
                continue;
            }
            // §11.5.1: a member with an x or z index selects nothing.
            if self.force_index_xz(part) {
                continue;
            }
            // §10.6.2: a member that is part of a signal releases those bits.
            if is_release
                && matches!(
                    part.kind,
                    ExprKind::Index { .. }
                        | ExprKind::RangeSelect { .. }
                        | ExprKind::MemberAccess { .. }
                        | ExprKind::Ident(_)
                )
                && let Some((sel, _)) = self.force_select_part(part)
            {
                let whole_id = self.whole_part_target(part, &sel);
                self.release_partial(sel);
                if whole_id.is_some() && self.vpi_cb_mask != 0 {
                    self.vpi_queue_release(vpi_cb::CB_RELEASE, whole_id);
                }
                continue;
            }
            let target = self.force_target(part);
            if is_release {
                let proc_assign_was_active = match &target {
                    Some((_, Some(id))) => self.proc_assign_signals.contains_key(id),
                    Some((name, None)) => self.proc_assign_names.contains(name),
                    None => false,
                };
                self.release_override(target.as_ref().map(|(n, id)| (n.as_str(), *id)));
                if proc_assign_was_active {
                    self.reestablish_proc_assign(&target);
                }
            } else {
                let force_still_active = match &target {
                    Some((_, Some(id))) => {
                        self.force_active_ids.contains(id)
                            || self.partial_forces.contains_key(id)
                    }
                    Some((name, None)) => self.forced_names.contains(name),
                    None => false,
                };
                match &target {
                    Some((_, Some(id))) => {
                        self.proc_assign_signals.remove(id);
                    }
                    Some((name, None)) => {
                        self.proc_assign_names.remove(name);
                    }
                    None => {}
                }
                self.remove_active_proc_assign(
                    target.as_ref().map(|(n, _)| n.as_str()).unwrap_or(""),
                );
                if !force_still_active {
                    self.release_override(target.as_ref().map(|(n, id)| (n.as_str(), *id)));
                }
            }
            // §38.36.1 cbRelease / cbDeassign of each member, as for a
            // whole target.
            if let Some((_, Some(id))) = target
                && self.vpi_cb_mask != 0
            {
                let reason = if is_release {
                    vpi_cb::CB_RELEASE
                } else {
                    vpi_cb::CB_DEASSIGN
                };
                self.vpi_queue_release(reason, Some(id));
            }
        }
        true
    }

    /// A coverage marker inserted by `--code-coverage`.
    fn is_cov_marker(s: &Statement) -> bool {
        matches!(&s.kind, StatementKind::Expr(e)
            if matches!(&e.kind, ExprKind::SystemCall(__z) if matches!(&**__z, SystemCallData { name, .. }
                if name == super::COV_HIT_TASK || name == super::COV_FSM_TASK)))
    }

    pub fn exec_statement(&mut self, stmt: &Statement) {
        if self.finished
            || self.time > self.max_time
            || self.break_flag
            || self.continue_flag
            || self.return_flag
            || self.self_suspend_pending
        {
            return;
        }
        // §10.4.2 / §25.9: evaluate receiver calls once while capturing an
        // NBA target, before rebasing it to the interface instance. Re-enter
        // with those calls pinned so callbacks still fire once below.
        if let StatementKind::NonblockingAssign { lvalue, rvalue, delay } = &stmt.kind
            && (Self::recv_chain_call(rvalue).is_some() || Self::recv_chain_call(lvalue).is_some())
            && let Some(base) = self.pin_stmt_recv_calls(&[rvalue, lvalue])
        {
            if self.is_unpacked_aggregate_operand(lvalue) || self.is_unpacked_aggregate_operand(rvalue) {
                let rvalue = self.freeze_conditional_path(rvalue, true);
                let lvalue = self.freeze_conditional_path(lvalue, true);
                self.exec_statement(&Statement::new(StatementKind::NonblockingAssign {
                    lvalue, rvalue, delay: delay.clone(),
                }, stmt.span));
            } else {
                self.exec_statement(stmt);
            }
            self.recv_call_memo.truncate(base);
            return;
        }
        // §38.36.1 cbStmt, before the statement runs (interpreted code only).
        if let StatementKind::NonblockingAssign {
            lvalue,
            delay,
            rvalue,
        } = &stmt.kind
            && let Some(selected) = self.selected_aggregate_rhs(Some(lvalue), rvalue)
        {
            self.exec_statement(&Statement::new(
                StatementKind::NonblockingAssign {
                    lvalue: lvalue.clone(),
                    delay: delay.clone(),
                    rvalue: selected,
                },
                stmt.span,
            ));
            return;
        }
        if self.vpi_cb_mask & vpi_cb::m(vpi_cb::CB_STMT) != 0 {
            self.vpi_stmt_hook(stmt, false);
        }
        match &stmt.kind {
            StatementKind::Import(_) | StatementKind::Null => {}
            StatementKind::ScopePop => {
                if let Some(c) = self.task_cleanup.pop() {
                    self.unwind_task_frame(c);
                }
            }
            // INTERNAL continuation sentinel — only meaningful in the
            // suspend-aware `run_process_stmts` stream. If reached here
            // (synchronous exec), it is a no-op.
            StatementKind::ForeachTail(_) => {}
            StatementKind::ForeverTail { .. } => {}
            // Same: the synchronous `for` runs its own step, so the barrier
            // has nothing to do here. (It cannot even be reached with a
            // pending `continue` — the guard above returns first, which is
            // precisely why `run_process_stmts` handles it itself.)
            StatementKind::LoopStep => {}
            StatementKind::Expr(expr) => self.exec_expr_stmt(expr),
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                self.exec_stmt_blocking_assign(stmt, lvalue, rvalue)
            }
            StatementKind::NonblockingAssign {
                lvalue,
                delay,
                rvalue,
            } => {
                self.exec_nonblocking_assign_parts(stmt, lvalue, delay.as_deref(), rvalue, None);
            }
            StatementKind::If {
                unique_priority,
                condition,
                then_stmt,
                else_stmt,
            } => {
                // §12.6.2: `if (cond_predicate) ...` — single `matches` or
                // `&&&`-chained clauses. Pattern `.name` bindings are pushed as
                // each clause succeeds (visible to subsequent clauses and the
                // then-branch) and popped afterwards.
                if Self::cond_uses_pattern_match(condition) {
                    let (val, frames) = self.eval_cond_predicate(condition);
                    if val.is_true() {
                        self.exec_statement(then_stmt);
                        self.pop_pattern_binding_frames(frames);
                    } else {
                        self.pop_pattern_binding_frames(frames);
                        if let Some(el) = else_stmt {
                            self.exec_statement(el);
                        }
                    }
                    return;
                }
                if sv_parser::is_sv2023()
                    && unique_priority.is_some()
                    && self.unique_check_enabled(unique_priority.as_ref())
                {
                    if let Some(selected) = self.select_qualified_if(
                        unique_priority.as_ref(), condition, then_stmt, else_stmt.as_deref(), stmt.span,
                    ) {
                        self.exec_statement(selected);
                    }
                    return;
                }
                if self.eval_expr(condition).is_true() {
                    self.exec_statement(then_stmt);
                } else if let Some(el) = else_stmt {
                    self.exec_statement(el);
                }
            }
            StatementKind::Case {
                unique_priority,
                kind,
                expr,
                items,
            } => {
                // IEEE 1800-2017 §12.6.1 pattern case:
                //   case (expr) matches <pattern> [&&& guard] : stmt ... endcase
                // Distinguished by items carrying a `pattern`.
                if items.iter().any(|i| i.pattern.is_some()) {
                    self.exec_case_matches(expr, items, &kind, unique_priority.as_ref(), stmt.span);
                    return;
                }
                let comparison = self.case_comparison(kind, expr, items);
                // SV-2023: under unique/unique0/priority, pre-pass the items
                // and emit a violation message if multiple match or (for
                // unique/priority) none match without a default.
                let mut matched_states: Option<Vec<bool>> = None;
                // IEEE 1800-2023 §12.4.2/.2.1: under unique/unique0/priority,
                // evaluate the items once (counting matches for the report) and
                // reuse that evaluation for the value selection below, so each
                // item formula is evaluated at most once (a `case inside` that
                // calls functions must not call them twice — §12.5.4). A
                // priority case acts on the first match, so once one is found
                // the item scan stops (no overlap is reported for it; §12.5.3).
                if sv_parser::is_sv2023()
                    && unique_priority.is_some()
                    && self.unique_check_enabled(unique_priority.as_ref())
                {
                    let mut matched = Vec::with_capacity(items.len());
                    let mut match_count = 0usize;
                    let mut has_default = false;
                    let mut scan = true;
                    for item in items.iter() {
                        if item.is_default {
                            has_default = true;
                            matched.push(false);
                            continue;
                        }
                        let mut any = false;
                        if scan {
                            for pat in &item.patterns {
                                if self.case_item_matches(kind, &comparison, pat) {
                                    any = true;
                                    break;
                                }
                            }
                            if any {
                                match_count += 1;
                                if matches!(unique_priority, Some(UniquePriority::Priority)) {
                                    scan = false;
                                }
                            }
                        }
                        matched.push(any);
                    }
                    let qual = match unique_priority {
                        Some(UniquePriority::Unique) => "unique",
                        Some(UniquePriority::Unique0) => "unique0",
                        Some(UniquePriority::Priority) => "priority",
                        None => "",
                    };
                    let atype = match unique_priority {
                        Some(UniquePriority::Unique) => 32,
                        Some(UniquePriority::Unique0) => 64,
                        Some(UniquePriority::Priority) => 128,
                        None => 0,
                    };
                    // IEEE 1800-2023 §12.5.3: only unique/unique0 flag
                    // overlapping case_items; a priority-case acts on the first
                    // match only and overlapping items are allowed (the value-
                    // selection loop below already takes the first match).
                    if match_count > 1
                        && !matches!(unique_priority, Some(UniquePriority::Priority))
                    {
                        self.queue_unique_violation(stmt.span, format!(
                            "Warning: {qual} case statement: multiple items match ({qual} \
                             violation)",
                            qual = qual
                        ), atype);
                    } else if match_count == 0
                        && !has_default
                        && matches!(
                            unique_priority,
                            Some(UniquePriority::Unique) | Some(UniquePriority::Priority)
                        )
                    {
                        self.queue_unique_violation(stmt.span, format!(
                            "Warning: {qual} case statement: no item matches ({qual} \
                             violation)",
                            qual = qual
                        ), atype);
                    }
                    matched_states = Some(matched);
                }
                let mut matched = false;
                for (i, item) in items.iter().enumerate() {
                    if item.is_default {
                        continue;
                    }
                    let hit = match &matched_states {
                        Some(states) => states[i],
                        None => {
                            let mut any = false;
                            for pat in &item.patterns {
                                if self.case_item_matches(kind, &comparison, pat) {
                                    any = true;
                                    break;
                                }
                            }
                            any
                        }
                    };
                    if hit {
                        self.exec_statement(&item.stmt);
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    for item in items {
                        if item.is_default {
                            self.exec_statement(&item.stmt);
                            break;
                        }
                    }
                }
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                if self.try_exec_full_packed_fill(init, condition.as_ref(), step, body) {
                    return;
                }
                // §12.7 / §6.21: a for-loop-declared variable is automatic and
                // scoped to the loop — it must SHADOW any same-named outer
                // signal, not clobber it. Without a local frame the loop var
                // would land on the outer signal (wrong width + destroyed
                // value: `logic idx` outer vs `for (int idx...)` spun forever on
                // a 1-bit counter). Push a throwaway frame so the loop var gets
                // its own declared-width storage; pop it at the arm's end.
                // §12.7.1 / §6.21: for-init-declared variables are scoped to
                // the loop — like foreach index vars, save the outer value and
                // restore it on exit. Without this, a comb block's
                // `for (int i...)` executed by a settle triggered MID-ITERATION
                // of another block's same-named loop (blocking assigns settle
                // synchronously) clobbered the interrupted loop's counter, and
                // that loop silently exited after one iteration.
                let fv_names: Vec<String> = init
                    .iter()
                    .filter_map(|fi| match fi {
                        ForInit::VarDecl { name, .. } => Some(name.name.clone()),
                        _ => None,
                    })
                    .collect();
                let fv_saved = self.open_loop_vars(&fv_names);
                // An init-declared loop variable is automatic and loop-scoped
                // (§12.7/§6.21): it always gets its own frame when the
                // process has none. Probing for same-named outer signals only
                // caught the module-scope / process-scope shapes (u.i) — an
                // INLINED child instance's same-named leaf is invisible to the
                // probe, and the leaf-name fallback in name resolution then
                // bound the bare reads to the child's storage while the writes
                // landed on a bare signal: two different cells (IEEE 1800
                // §23.6 — an unqualified name must not resolve downward
                // into an instance). Pushing unconditionally is cheap and
                // closes every downward-collision shape.
                let shadow_frame = self.local_stack.last().is_none()
                    && init.iter().any(|fi| matches!(fi, ForInit::VarDecl { .. }));
                if shadow_frame {
                    self.push_loop_frame();
                }
                let for_scope_pushed = if !shadow_frame
                    && !fv_names.is_empty()
                    && !self.local_stack.is_empty()
                {
                    let scope_gen = self.next_frame_gen();
                    self.block_scope_saves.push(BlockScopeSave {
                        scope_gen,
                        frame_gen: self.local_gen_stack.last().copied().unwrap_or(0),
                        declared_names: fv_names.clone(),
                        ..Default::default()
                    });
                    true
                } else {
                    false
                };
                // Init-declared loop vars are automatic. With the frame push
                // above they always live in a local frame, never in the bare
                // signal table, so a fork in the body captures the
                // per-iteration value from the frame copy that
                // inherit_fork_child_context gives each child (LRM §9.3.2).
                let mut hidden_statics = None;
                for fi in init {
                    match fi {
                        ForInit::VarDecl {
                            data_type,
                            name,
                            init: e,
                        } => {
                            let rv = self.declare_for_init_var(data_type, &name.name, e);
                            // Declare the loop variable in the current call
                            // frame's local scope (highest read/write
                            // precedence) so its init, the step, and condition
                            // reads all agree — and so it properly *shadows* any
                            // same-named class member (riscv-dv reuses `hart`
                            // both as a field and as a loop variable; without
                            // shadowing the field's stale value made the second
                            // `for (int hart...)` never iterate).
                            if let Some(frame) = self.local_stack.last_mut() {
                                frame.make_mut().insert(name.name.clone(), rv);
                                if let Some(aliases) = self
                                    .local_iface_aliases
                                    .last_mut()
                                    .and_then(Option::as_deref_mut)
                                {
                                    aliases.bindings.remove(&name.name);
                                }
                            } else {
                                self.set_signal_value_by_name(&name.name, rv);
                            }
                            self.hide_loop_static(&name.name, &mut hidden_statics);
                        }
                        ForInit::Assign { lvalue, rvalue } => {
                            let v = self.eval_expr(rvalue);
                            self.assign_value(lvalue, &v);
                        }
                    }
                }
                // Loop vars declared signed (`for (int i = ...)`): the step
                // (`--i`, `i = i-1`) can write back an unsigned result, which
                // would make `i >= 0` always-true and spin a descending loop.
                // Re-assert their signedness after each step (cheap, only for
                // signed-typed for-decl vars).
                let signed_loop_vars: Vec<String> = init
                    .iter()
                    .filter_map(|fi| match fi {
                        ForInit::VarDecl {
                            data_type, name, ..
                        } if self.type_is_signed_concrete(data_type) => Some(name.name.clone()),
                        _ => None,
                    })
                    .collect();
                let loop_limit = procedural_loop_limit();
                let between: Vec<&Expression> = condition.iter().chain(step.iter()).collect();
                let body_scope = self.loop_scope_open(body, &between, &fv_names);
                let mut iters: u64 = 0;
                loop {
                    if self.finished {
                        break;
                    }
                    iters += 1;
                    if iters & LOOP_INTERRUPT_POLL_MASK == 0 && loop_stop_requested() {
                        self.take_interrupt();
                        break;
                    }
                    if let Some(c) = condition {
                        self.reset_hint_to_process_scope();
                        if !self.eval_expr(c).is_true() {
                            break;
                        }
                    }
                    if iters > loop_limit {
                        self.report_loop_limit("for", stmt, loop_limit);
                        break;
                    }
                    self.break_flag = false;
                    self.continue_flag = false;
                    self.exec_statement(body);
                    if self.break_flag {
                        // Keep the flag set while a `disable` unwinds to an
                        // enclosing named block.
                        if self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        break;
                    }
                    self.continue_flag = false;
                    for s in step {
                        self.exec_expr_stmt(s);
                    }
                    for nm in &signed_loop_vars {
                        if let Some(frame) = self.local_stack.last_mut()
                            && frame.contains_key(nm)
                        {
                            if let Some(v) = frame.make_mut().get_mut(nm) {
                                v.is_signed = true;
                                continue;
                            }
                        }
                        if let Some(v) = self.sig_get_mut(nm) {
                            v.is_signed = true;
                        }
                    }
                }
                self.loop_scope_close(body, body_scope);
                if for_scope_pushed {
                    self.sync_parent_frames_to_fork_children();
                    self.block_scope_saves.pop();
                }
                if shadow_frame {
                    self.pop_loop_frame();
                }
                self.unhide_statics(hidden_statics);
                self.restore_loop_vars(&fv_saved);
                // class-perf loop-heat boost (pass C): one call per loop exit.
                self.record_ast_loop_heat(iters);
            }
            // A foreach index variable is automatic and loop-scoped (§12.7.3):
            // like a for-init declaration it always gets its own frame when
            // the process has none. The old same-named-signal probe only
            // caught module-scope / process-scope shapes (u.i); an INLINED
            // child instance's same-named leaf was invisible to it, and the
            // leaf-name fallback then bound the bare index reads to the
            // child's storage while set_loop_var wrote a bare signal — two
            // different cells (IEEE 1800 §23.6). The re-dispatch below
            // sees a local frame and takes the normal path, so every exit of
            // that path pops nothing extra.
            StatementKind::Foreach { vars, .. }
                if self.local_stack.last().is_none() && vars.iter().any(|v| v.is_some()) =>
            {
                self.push_loop_frame();
                self.exec_statement(stmt);
                self.pop_loop_frame();
            }
            StatementKind::Foreach { array, vars, body } => {
                let names: Vec<String> = vars
                    .iter()
                    .filter_map(|v| v.as_ref().map(|id| id.name.clone()))
                    .collect();
                let body_scope = self.loop_scope_open(body, &[array], &names);
                self.exec_stmt_foreach(stmt, array, vars, body);
                self.loop_scope_close(body, body_scope);
            }
            StatementKind::While { condition, body } => {
                let loop_limit = procedural_loop_limit();
                let body_scope = self.loop_scope_open(body, &[condition], &[]);
                let mut i: u64 = 0;
                loop {
                    if self.finished {
                        break;
                    }
                    i += 1;
                    if i & LOOP_INTERRUPT_POLL_MASK == 0 && loop_stop_requested() {
                        self.take_interrupt();
                        break;
                    }
                    self.reset_hint_to_process_scope();
                    let go_on = self.eval_expr(condition).is_true();
                    if go_on && i > loop_limit {
                        self.report_loop_limit("while", stmt, loop_limit);
                        break;
                    }
                    if !go_on {
                        // §12.7.2: a `continue` on the FINAL iteration reaches
                        // this exit with the flag still set (the `for` arm
                        // clears it after the body; `while` re-tests the
                        // condition first). Leaked, it skips every statement
                        // after the loop — a function ends without executing
                        // its `return` and the caller reads a stale slot.
                        self.continue_flag = false;
                        break;
                    }
                    self.break_flag = false;
                    // §12.7.2: clear `continue` before each iteration, as the
                    // `for` loop already did. Left set, the body's very first
                    // statement saw the stale flag and skipped the whole block
                    // every time — the loop variable never advanced and a
                    // `while` containing a `continue` spun forever.
                    self.continue_flag = false;
                    self.exec_statement(body);
                    if self.break_flag {
                        // Keep the flag set while a `disable` unwinds to an
                        // enclosing named block.
                        if self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        break;
                    }
                }
                self.loop_scope_close(body, body_scope);
                // class-perf loop-heat boost (pass C): one call per loop exit.
                self.record_ast_loop_heat(i);
            }
            StatementKind::DoWhile { body, condition } => {
                let loop_limit = procedural_loop_limit();
                let body_scope = self.loop_scope_open(body, &[condition], &[]);
                let mut i: u64 = 0;
                loop {
                    if self.finished {
                        break;
                    }
                    // The condition held at the end of the previous pass.
                    if i >= loop_limit {
                        self.report_loop_limit("do-while", stmt, loop_limit);
                        break;
                    }
                    i += 1;
                    if i & LOOP_INTERRUPT_POLL_MASK == 0 && loop_stop_requested() {
                        self.take_interrupt();
                        break;
                    }
                    self.break_flag = false;
                    self.continue_flag = false;
                    self.exec_statement(body);
                    if self.break_flag {
                        // Keep the flag set while a `disable` unwinds to an
                        // enclosing named block.
                        if self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        break;
                    }
                    self.continue_flag = false;
                    if !self.eval_expr(condition).is_true() {
                        break;
                    }
                }
                self.loop_scope_close(body, body_scope);
                // class-perf loop-heat boost (pass C): one call per loop exit.
                self.record_ast_loop_heat(i);
            }
            StatementKind::Repeat { count, body } => {
                // §12.7.2: full count — the old 10000 cap silently truncated
                // large loops (and negatives-as-unsigned hit it constantly).
                let n = self.repeat_count(count);
                let body_scope = self.loop_scope_open(body, &[], &[]);
                let mut rp_it: u64 = 0;
                for k in 0..n {
                    if self.finished {
                        break;
                    }
                    if k & LOOP_INTERRUPT_POLL_MASK == LOOP_INTERRUPT_POLL_MASK
                        && loop_stop_requested()
                    {
                        self.take_interrupt();
                        break;
                    }
                    self.break_flag = false;
                    self.continue_flag = false;
                    rp_it += 1;
                    self.exec_statement(body);
                    if self.break_flag {
                        // Keep the flag set while a `disable` unwinds to an
                        // enclosing named block.
                        if self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        break;
                    }
                    self.continue_flag = false;
                }
                self.loop_scope_close(body, body_scope);
                // class-perf loop-heat boost (pass C): one call per loop exit.
                self.record_ast_loop_heat(rp_it);
            }
            StatementKind::Forever { body } => {
                let loop_limit = procedural_loop_limit();
                let mut i: u64 = 0;
                loop {
                    if self.finished || self.time > self.max_time {
                        break;
                    }
                    i += 1;
                    // §12.7.2: a `forever` genuinely runs to the end of the
                    // simulation; the only guard is the opt-in
                    // `XEZIM_LOOP_LIMIT` this loop shares with `for`/`while`/
                    // `do-while` (a timing-free `forever` that never yields
                    // would otherwise spin for ever). Unset, there is no
                    // limit but Ctrl-C still stops it.
                    if i > loop_limit {
                        self.report_loop_limit("forever", stmt, loop_limit);
                        break;
                    }
                    if i & LOOP_INTERRUPT_POLL_MASK == 0 && loop_stop_requested() {
                        self.take_interrupt();
                        break;
                    }
                    // §9.3.3 / §12.7.2 loop control, exactly as `while` does
                    // above. This arm honoured NO flag: a `break` left the
                    // body no-opping for the rest of the cap, and — the real
                    // damage — the flag SURVIVED the loop, so every statement
                    // after the `forever` (including `$finish`) was skipped
                    // and the run looked like a hang. Only reachable when the
                    // `forever` is nested inside a block, which is why a
                    // top-level one always worked.
                    self.break_flag = false;
                    self.continue_flag = false;
                    self.exec_statement(body);
                    if self.break_flag {
                        // Keep the flag set while a `disable` unwinds to an
                        // enclosing named block.
                        if self.disable_target.is_none() {
                            self.break_flag = false;
                        }
                        break;
                    }
                }
                // class-perf loop-heat boost (pass C): one call per loop exit.
                self.record_ast_loop_heat(i);
            }
            StatementKind::SeqBlock { stmts, name } => {
                // §9.3.1: a labelled procedural assertion is this block. A
                // `--code-coverage` statement marker beside it is not a
                // statement of the design: counted, it dropped the label of
                // every instrumented one (an `initial` block's, #586).
                if let Some(n) = name {
                    let mut real = stmts.iter().filter(|s| !Self::is_cov_marker(s));
                    if matches!(real.next(), Some(s) if matches!(s.kind, StatementKind::Assertion(_)))
                        && real.next().is_none()
                    {
                        self.assert_wrap_label = Some(n.name.clone());
                    }
                }
                // §6.21: a block-local declaration SHADOWS a same-named module
                // signal — without a frame the frameless VarDecl exec lands on
                // the signal itself and the block's writes clobber the module
                // variable (`begin logic [7:0] v; v = 8'hF0; end` overwrote
                // module `v`). Push a throwaway frame for the block's duration,
                // exactly like the for-loop shadow frame. Only when a direct
                // child declaration actually collides, so the common case pays
                // one scan and no allocation.
                let shadow_frame = self.local_stack.last().is_none()
                    && stmts.iter().any(|s| match &s.kind {
                        StatementKind::VarDecl { declarators, .. }
                        | StatementKind::ParamDecl { declarators, .. } => declarators
                            .iter()
                            .any(|d| self.signal_name_to_id.contains_key(d.name.name.as_str())),
                        _ => false,
                    });
                let owns_loop_frame = self.local_stack.last().is_none()
                    && !shadow_frame
                    && Self::stmts_declare_automatic_vars(stmts);
                if owns_loop_frame {
                    self.push_loop_frame();
                }
                // With a call frame, the block's declarations land in it:
                // open the block's scope so they end with it (§6.21), unless
                // the loop running this body holds it open.
                let scope = if self.hoisted_scope.0 == stmt as *const Statement as usize
                    && self.local_gen_stack.last().copied() == Some(self.hoisted_scope.1)
                {
                    None
                } else {
                    self.block_scope_enter(stmts)
                };
                if shadow_frame {
                    self.push_local_frame(HashMap::default());
                }
                // `automatic` locals declared in this block (see the VarDecl
                // arm) are fork-capturable only while the block is in scope
                // (§6.21): each entry — e.g. each loop iteration — is a fresh
                // variable, so pop them on exit.
                let seq_auto_len = self.auto_loop_vars.len();
                let typedef_undo_mark = self.local_typedef_undo.len();
                // §21.2.1.7: a NAMED block adds its name to the `%m` hierarchy.
                let m_pushed = if let Some(n) = name {
                    self.m_scope_stack.push(n.name.clone());
                    true
                } else {
                    false
                };
                // Track fork..join_none children spawned inside this named
                // block during SYNCHRONOUS exec_statement execution, so a
                // `disable` of the block can kill them (§9.6.2). The
                // suspend-aware runner records these in fork_spawn_cont; this
                // synchronous interpreter does not.
                if name.is_some() {
                    self.sync_named_block_children.push(Vec::new());
                }
                let scope_pushed = if let Some(mut sv) = scope {
                    sv.owns_loop_frame = owns_loop_frame;
                    self.block_scope_saves.push(sv);
                    true
                } else {
                    false
                };
                for s in stmts {
                    if self.finished || self.break_flag || self.continue_flag {
                        break;
                    }
                    self.exec_statement(s);
                }
                if m_pushed {
                    self.m_scope_stack.pop();
                }
                if shadow_frame {
                    self.pop_local_frame();
                }
                if scope_pushed
                    && let Some(sv) = self.block_scope_saves.pop()
                {
                    self.block_scope_exit(stmts, sv);
                } else if owns_loop_frame {
                    self.pop_loop_frame();
                }
                self.auto_loop_vars.truncate(seq_auto_len);
                if self.local_typedef_undo.len() > typedef_undo_mark {
                    self.restore_local_typedefs(typedef_undo_mark);
                }
                // A `disable` naming THIS block ends here; execution resumes
                // after it (§9.6.2).
                let disabled_this_block = if let (Some(target), Some(n)) =
                    (self.disable_target.as_deref(), name.as_ref())
                {
                    if Self::block_name_matches(target, &n.name) {
                        self.disable_target = None;
                        self.disable_check_pending = false;
                        self.break_flag = false;
                        self.continue_flag = false;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                // Drop this block's synchronous fork-children tracking. If
                // the block was disabled, terminate every child (and its
                // descendants): §9.6.2 says all activities enabled within the
                // named block are terminated too.
                if name.is_some()
                    && let Some(children) = self.sync_named_block_children.pop()
                    && disabled_this_block
                {
                    for &c in &children {
                        for d in self.collect_fork_descendants(c) {
                            self.proc_kill(d);
                        }
                        self.proc_kill(c);
                    }
                }
            }
            StatementKind::ParBlock {
                stmts,
                join_type,
                name: block_name,
                ..
            } => {
                // Mirror the suspend-aware path (run_process_stmts): children are
                // parented to the CURRENT pid (not 0) and inherit a *snapshot* of
                // the forking process's context. The snapshot captures automatic
                // variables (e.g. a loop index) by value at fork time, so the
                // canonical `for (int i…) fork … join_none` idiom captures the
                // per-iteration `i` instead of the parent's post-loop value
                // (LRM §9.3.2 automatic-variable semantics).
                // As in run_process_stmts: fork-block declarations are not
                // processes; run them here so each child snapshots them.
                let (spawnable, saved_auto_len, fork_has_scope) =
                    self.exec_fork_block_decls(stmts);
                let mut child_set = HashSet::default();
                for s in spawnable {
                    let pid = self.next_pid;
                    self.next_pid += 1;
                    self.set_process_parent(pid, self.current_pid);
                    // Same scope-hint inheritance as the run_process_stmts
                    // ParBlock arm — §9.3.2, additive.
                    if let Some(h) = self.process_scope_hint.get(&self.current_pid).cloned() {
                        self.process_scope_hint.insert(pid, h);
                    }
                    self.process_origin.insert(pid, (s.span, FORK_CHILD_ORIGIN));
                    self.inherit_fork_child_context(pid);
                    self.inherit_fork_m_scope(pid, self.current_pid, block_name.as_ref());
                    let frame = self.fork_child_frame(s, stmts);
                    self.wake_now(pid, ProcCont::from_frame(frame));
                    child_set.insert(pid);
                }
                self.auto_loop_vars.truncate(saved_auto_len);
                if fork_has_scope
                    && let Some(sv) = self.block_scope_saves.pop()
                {
                    self.block_scope_exit(stmts, sv);
                }
                if let Some(nm) = block_name {
                    self.register_named_fork(&nm.name, &child_set);
                }
                if self.vpi_cb_mask & vpi_cb::m(vpi_cb::CB_START_OF_THREAD) != 0 {
                    self.vpi_threads_started(child_set.iter().copied());
                }
                match join_type {
                    // `join` waits for all, `join_any` for the first; both suspend
                    // the forking process via a JoinWaiter. `join_none` continues.
                    // An empty fork has no children to wait for, so it must NOT
                    // suspend — a childless waiter is never re-checked.
                    // A task entered from C (DPI export) cannot park: run the
                    // scheduler until the join is satisfied, then carry on with
                    // the statements after the fork (#204).
                    JoinType::Join | JoinType::JoinAny
                        if !child_set.is_empty() && self.dpi_export_depth > 0 =>
                    {
                        let (id, wpid, wake) = self.sync_wait_target();
                        self.join_waiters.push(JoinWaiter {
                            parent_pid: wpid,
                            child_pids: child_set,
                            join_type: *join_type,
                            continuation: wake,
                            finished_children: HashSet::default(),
                            wait_fork: false,
                        });
                        self.sync_wait(id);
                    }
                    JoinType::Join | JoinType::JoinAny if !child_set.is_empty() => {
                        self.join_waiters.push(JoinWaiter {
                            parent_pid: self.current_pid,
                            child_pids: child_set,
                            join_type: *join_type,
                            continuation: Vec::new().into(),
                            finished_children: HashSet::default(),
                            wait_fork: false,
                        });
                        self.break_flag = true; // Suspend current execution
                    }
                    // join_none: this process carries on immediately, so the
                    // children are recorded (when inside a synchronous named
                    // block) so a later `disable` of that block kills them.
                    JoinType::JoinNone
                        if !child_set.is_empty()
                            && !self.sync_named_block_children.is_empty() =>
                    {
                        if let Some(top) = self.sync_named_block_children.last_mut() {
                            top.extend(child_set.iter().copied());
                        }
                    }
                    _ => {}
                }
            }
            StatementKind::TimingControl { control, stmt } => {
                match control {
                    // §35.5.2: a delay inside an imported task running on its
                    // own stack parks the calling process (dpi_task.rs).
                    TimingControl::Delay(d) if self.dpi_cur_task.is_some() => {
                        self.dpi_wait_delay(d);
                        self.exec_statement(stmt);
                    }
                    TimingControl::Delay(d) => {
                        // The nested work below (run_events_until, settle,
                        // edge cascades) executes OTHER processes and comb
                        // entries whose dotted-name resolutions leave a sticky
                        // `name_resolve_hint` behind. That residue must not
                        // leak back into THIS process's bare-name resolution:
                        // a leaked sibling-instance hint once made a
                        // testbench's loop variable `c` shadow-resolve to the
                        // DUT instance's `c` (then the per-node cache froze
                        // it and the loop never terminated). Save/restore the
                        // hint across the whole nested-delay window.
                        let saved_hint_nested = self.name_resolve_hint.borrow().clone();
                        let delay = self.eval_delay_ticks(d);
                        // §4.4/§4.5: the NBA region of the CURRENT timestamp
                        // runs after every active-region process at that
                        // timestamp has evaluated its RHS. Flushing here is
                        // premature when this delay is inside an EDGE block:
                        // the remaining blocks on the same edge have not
                        // sampled yet, and committing now lets them read the
                        // post-edge value. A `always @(posedge clk) begin #1;
                        // … end` observer anywhere in a testbench therefore
                        // broke every OTHER clocked block that sampled a
                        // signal written by a sibling block on that edge —
                        // `d <= dut.if.sig;` recorded the new value, so a
                        // one-cycle pipeline check saw no delay at all.
                        // Outside an edge block (a plain initial/task `#d`)
                        // keep flushing: the active region there is just this
                        // process, and `run_events_until` below re-flushes at
                        // the proper point either way.
                        if !self.in_edge_block {
                            self.apply_nba();
                        }
                        self.settle_combinatorial();
                        self.check_edges();
                        let _ = self.drain_edge_cascade(self.cascade_limit);
                        self.snapshot_edge_signals();
                        let target = self.time + delay;
                        // Run scheduled continuations (other processes,
                        // clock toggles, delayed updates) whose fire time
                        // falls inside this delay window so concurrent
                        // blocks advance while we're sleeping in a task.
                        self.park_struct_members(true);
                        let frames = std::mem::take(&mut self.queue_frame_saves);
                        self.run_events_until(target);
                        self.queue_frame_saves = frames;
                        self.unpark_struct_members();
                        if self.time < target {
                            self.set_sim_time(target);
                            publish_sim_time(target);
                        }
                        // Full active→inactive→NBA traversal at the new
                        // time, per LRM §4.4: a delayed update or clocked
                        // block scheduled AT target itself must fire before
                        // the sleeping process resumes.
                        if self.apply_delayed_updates() {
                            self.dirty_any = true;
                        }
                        if self
                            .clock_generators
                            .iter()
                            .any(|c| c.next_toggle_time == self.time)
                        {
                            self.fire_clock_generators();
                            self.dirty_any = true;
                        }
                        if !self.nba_fast.is_empty()
            || !self.nba_queue.is_empty()
            // §15.5.2: a bare `->>` (deferred trigger) must flush with the NBA
            // region even when no NBA DATA is queued.
            || !self.pending_nba_triggers.is_empty()
                || !self.packed_nba.is_empty()
            || !self.pending_nba_instance_triggers.is_empty()
                        {
                            self.apply_nba();
                        }
                        self.settle_combinatorial();
                        self.check_edges();
                        let _ = self.drain_edge_cascade(self.cascade_limit);
                        self.snapshot_edge_signals();
                        // The whole postponed region, not just `$monitor`. This
                        // slot is reached by jumping `self.time` to the delay's
                        // target, and the dump was left out — so the monitor
                        // reported the slot and the waveform did not, and the
                        // changes surfaced later at whatever tick next wrote the
                        // dump. That is why a monitor and a VCD of the same
                        // event disagreed with each other as well as with the
                        // change itself.
                        self.run_postponed_region();
                        *self.name_resolve_hint.borrow_mut() = saved_hint_nested;
                        // The activation goes on after a delay, not at an event control.
                        if !self.settling && delay > 0 {
                            self.delay_resumed.insert(self.current_pid);
                        }
                    }
                    // A task entered from C (DPI export) cannot park: register
                    // the waiter on a wake marker and run the scheduler until
                    // the event fires; the body then runs below (#204).
                    TimingControl::Event(e) if self.dpi_export_depth > 0 => {
                        if let Some(receiver) = self.null_event_receiver(e) {
                            let cond = Self::object_wait_cond(receiver);
                            self.run_nested_until(|sim| sim.wait_condition_true(&cond));
                            if self.finished {
                                return;
                            }
                        }
                        let plan = self.event_list_plan(e);
                        let (id, wpid, wake) = self.sync_wait_target();
                        if let Some(plan) = plan {
                            self.park_event_list(wpid, plan, e, stmt.span, wake);
                        } else {
                            let mut key = None;
                            if let Some(fname) = self.event_control_field_name(e) {
                                key = self.resolve_this_event_field(&fname);
                            }
                            if key.is_none() {
                                if let Some(expr) = Self::event_control_single_expr(e) {
                                    key = self.expr_handle_event_field(&expr);
                                    if key.is_none() {
                                        key = self.expr_instance_event_field_general(&expr);
                                    }
                                }
                            }
                            if let Some(key) = key {
                                self.instance_event_waiters.push(InstanceEventWaiter {
                                    key: InstanceEventKeys::One(key),
                                    pid: wpid,
                                    continuation: wake,
                                    guard: None,
                                });
                            } else {
                                let sens = self.event_to_sens(e);
                                let is_clk_ev = self.is_clocking_event(e);
                                let w = self.make_event_waiter_kind(wpid, sens, wake, is_clk_ev);
                                self.park_event_waiter(w);
                            }
                        }
                        self.sync_wait(id);
                    }
                    TimingControl::Event(e) => {
                        if let Some(plan) = self.event_list_plan(e) {
                            let pid = self.current_pid;
                            let cont = vec![*stmt.clone()].into();
                            self.park_event_list(pid, plan, e, stmt.span, cont);
                            self.break_flag = true;
                            return;
                        }
                        // Class-field named event parked from the synchronous
                        // executor (a `fork ... join_none` body executing
                        // inline, e.g. a heartbeat start function): route to the
                        // per-instance waiter list so `->m_event` can wake it.
                        // Same rationale as the run_process_stmts arm.
                        if let Some(fname) = self.event_control_field_name(e) {
                            if let Some(key) = self.resolve_this_event_field(&fname) {
                                let cont = vec![*stmt.clone()];
                                let pid = self.current_pid;
                                self.instance_event_waiters.push(InstanceEventWaiter {
                                    key: InstanceEventKeys::One(key),
                                    pid,
                                    continuation: cont.into(),
                                    guard: None,
                                });
                                self.break_flag = true;
                                return;
                            }
                        }
                        // Member-reached event property (`@(h.ce)`,
                        // `@(m_events[obj].all_dropped)`) — same routing as the
                        // run_process_stmts arm; without it these fell into the
                        // generic waiter below with a sensitivity that never
                        // matches an instance event.
                        if let Some(expr) = Self::event_control_single_expr(e) {
                            if let Some(key) = self
                                .expr_handle_event_field(&expr)
                                .or_else(|| self.expr_instance_event_field_general(&expr))
                            {
                                let cont = vec![*stmt.clone()];
                                let pid = self.current_pid;
                                self.instance_event_waiters.push(InstanceEventWaiter {
                                    key: InstanceEventKeys::One(key),
                                    pid,
                                    continuation: cont.into(),
                                    guard: None,
                                });
                                self.break_flag = true;
                                return;
                            }
                        }
                        // §15.5: a class event through a null handle.
                        if let Some(receiver) = self.null_event_receiver(e) {
                            let pid = self.current_pid;
                            let cond = Self::object_wait_cond(receiver);
                            let again = Statement::new(
                                StatementKind::TimingControl {
                                    control: TimingControl::Event(e.clone()),
                                    stmt: stmt.clone(),
                                },
                                stmt.span,
                            );
                            let null = Statement::new(StatementKind::Null, stmt.span);
                            let wait = Self::vc_wait_stmt(cond.clone(), &null, stmt.span);
                            self.park_condition_waiter(pid, vec![wait, again].into(), &cond);
                            self.break_flag = true;
                            return;
                        }
                        // `@(vif)` — see `vif_value_change_cond`.
                        if let Some(cond) = self.vif_value_change_cond(e) {
                            let pid = self.current_pid;
                            let wait = Self::vc_wait_stmt(cond.clone(), stmt, stmt.span);
                            self.park_condition_waiter(pid, vec![wait].into(), &cond);
                            self.break_flag = true;
                            return;
                        }
                        if let Some(cond) = self.class_prop_value_change_cond(e) {
                            let pid = self.current_pid;
                            let wait = Self::vc_wait_stmt(cond.clone(), stmt, stmt.span);
                            self.park_condition_waiter(pid, vec![wait].into(), &cond);
                            self.break_flag = true;
                            return;
                        }
                        // `@(posedge prop)` on a non-signal operand — see
                        // `class_prop_edge_cond`.
                        if let Some(cond) = self.class_prop_edge_cond(e) {
                            let pid = self.current_pid;
                            let wait = Self::vc_wait_stmt(cond.clone(), stmt, stmt.span);
                            self.park_condition_waiter(pid, vec![wait].into(), &cond);
                            self.break_flag = true;
                            return;
                        }
                        let sens = self.event_to_sens(e);
                        let is_clk_ev = self.is_clocking_event(e);
                        sim_dbg_eprintln!(
                            "[DEBUG] process {} waiting for event {:?} at time {}",
                            self.current_pid,
                            sens,
                            self.time
                        );
                        // Suspension is handled by run_process_stmts for top-level timing controls.
                        // If we are here, it's a nested timing control which we don't fully support yet.
                        let cont = vec![*stmt.clone()];
                        let pid = self.cg_this.unwrap_or(0); // placeholder
                        {
                            let w = self.make_event_waiter_kind(pid, sens, cont.into(), is_clk_ev);
                            self.park_event_waiter(w);
                        }
                        self.break_flag = true;
                        return;
                    }
                }
                self.exec_statement(stmt);
                // After body executes, check for edges (e.g., clk toggled)
                // and drain any cascade — see drain_edge_cascade.
                self.settle_combinatorial();
                self.check_edges();
                let _ = self.drain_edge_cascade(self.cascade_limit);
            }
            StatementKind::Break => {
                self.break_flag = true;
            }
            StatementKind::Continue => {
                self.continue_flag = true;
            }
            StatementKind::Return(expr) => {
                if let Some(rhs) = expr
                    && let Some(selected) = self.selected_aggregate_rhs(None, rhs)
                {
                    self.exec_statement(&Statement::new(
                        StatementKind::Return(Some(selected)),
                        stmt.span,
                    ));
                    return;
                }
                // §10.9, §13.4.1: a pattern returned as an array or queue of
                // unpacked structs is built in storage of the return type.
                if let Some(rhs) = expr
                    && self.return_pattern_in_storage(rhs, stmt.span)
                {
                    return;
                }
                // §13.4.1: `return {x, y}` returning a queue/array of
                // unpacked structs. The struct elements have no packed
                // transport, so the concatenation is assembled member-by-
                // member into the reserved return store (#1875). The return
                // is fully handled here (store + pending flag): `return_value`
                // marks it complete so `exec_function_call_body` does not
                // re-snapshot the (absent) return variable and zero the store.
                if let Some(rhs) = expr
                    && let ExprKind::Concatenation(parts) = &Self::unparen(rhs).kind
                    && self.return_struct_concat(parts.iter().collect())
                {
                    self.return_value = Some(Value::zero(32));
                    self.break_flag = true;
                    self.return_flag = true;
                    return;
                }

                if let Some(e) = expr {
                    // Parentheses do not change an unpacked return's shape.
                    // Recognize the collection before falling back to a
                    // scalar Value (which would turn an empty queue into {0}).
                    let e = Self::unparen(e);
                    // §13.4.1, §11.4.14.3: unpack a stream into the fixed
                    // return array in declaration order, just like f = stream.
                    if matches!(e.kind, ExprKind::StreamOp(_))
                        && let Some(ReturnPatternType::Func(dt)) = self.fn_ret_frames.last()
                        && self.named_type_unpacked_dims(dt).is_some_and(|dims| {
                            use crate::ast::types::UnpackedDimension as Dim;
                            !dims.is_empty() && dims.iter().all(|d| {
                                matches!(d, Dim::Range { .. } | Dim::Expression { .. })
                            })
                        })
                        && let Some(name) = self.func_call_stack.last()
                    {
                        let result = Self::bare_ident_expr(name.clone(), e.span);
                        self.exec_stmt_blocking_assign(stmt, &result, e);
                        self.return_flag = true;
                        return;
                    }
                    // §13.4.1: returning the function's own unpacked result
                    // uses the same member storage as falling off the end.
                    // The scalar slot still holds its initial value.
                    if let ExprKind::Ident(h) = &e.kind
                        && h.path.len() == 1 && h.path[0].selects.is_empty()
                        && self.func_call_stack.last() == Some(&h.path[0].name.name)
                        && let Some(ReturnPatternType::Func(dt)) = self.fn_ret_frames.last()
                        && self.unpacked_struct_of(dt).is_some()
                        && self.fn_ret_coll_dims(dt).is_none()
                        && self.typedef_fixed_nd_dims(dt).is_none()
                    {
                        self.break_flag = true;
                        self.return_flag = true;
                        return;
                    }
                    // §11.4.11/§13.4.1: `return c ? a : b` of unpacked structs
                    // returns the selected operand, dynamic members included.
                    let e = if xezim_core::vhdl::enabled() && Self::is_conditional(e) {
                        self.struct_cond_operand(e).unwrap_or(e)
                    } else {
                        e
                    };
                    // §10.9.2/§13.4.1: `return '{...}` of an unpacked struct
                    // with dynamic members returns the return variable the
                    // pattern was assigned to.
                    let ret_var = (xezim_core::vhdl::enabled() && matches!(e.kind, ExprKind::AssignmentPattern(_)))
                        .then(|| self.struct_pattern_return_var(e))
                        .flatten();
                    let e = ret_var.as_ref().unwrap_or(e);
                    // One call for a receiver call in the returned chain
                    // (`return me().o.x;`), shared by the probes below.
                    let pinned = Self::recv_chain_call(e)
                        .is_some()
                        .then(|| self.pin_stmt_recv_calls(&[e]))
                        .flatten();
                    // An operand no virtual-interface source can name: both
                    // vif lookups below come back empty for it.
                    let vif_free = !self.vif_rhs_possible(e);
                    // §25.9: `return val` where val carries a vif binding —
                    // record it so the caller's `x = f()` re-binds x
                    // (uvm_resource#(virtual if)::read; issue #113).
                    if let Some(nm) = (!vif_free)
                        .then(|| self.resolve_vif_rhs_name_strict(e))
                        .flatten()
                    {
                        self.pending_vif_return = Some(nm);
                    }
                    // §13.4: `return <collection>` — record the collection's
                    // storage name so the caller's assign can copy elements
                    // (a packed Value cannot carry them). Values a compiled
                    // callee left in `vm_ret_vals` belong to an earlier call.
                    self.pending_ret_collection = None;
                    self.vm_ret_vals = None;
                    // `instance_assoc_member` of a one-segment name, when
                    // computed below: it is also `expr_assoc_name`'s answer.
                    let mut bare_member: Option<Option<String>> = None;
                    if let ExprKind::Ident(h) = &e.kind {
                        let bare = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                        // A queue / dynamic-array member lives at `<handle>#member`,
                        // not under the bare name that `resolve_hier_name`
                        // returns (its per-node cache doesn't consult
                        // `instance_assoc_member`). Resolve the instance-scoped
                        // name explicitly so `pending_ret_collection` captures
                        // the real storage.
                        // A subroutine-LOCAL dyn array/queue lives under its
                        // process-unique rename (`declare_local_dyn`), so
                        // `return tmp;` must resolve through the frame's
                        // rename first — the bare name isn't in
                        // `dynamic_arrays` (ivtest sv_darray_function).
                        //
                        // §8.9/§10 scope: an unqualified name in a method
                        // body resolves to (1) a local of the CURRENT frame,
                        // (2) a member of THIS class, then (3) an enclosing
                        // frame's local (inlined blocking calls share the
                        // caller's scope). `dyn_name_lookup` walks every
                        // frame, so a caller's same-named local could steal
                        // the slot from the class member — e.g.
                        // `uvm_report_message::do_print`'s local
                        // `elements[$]` shadowing the container's `elements`
                        // member that `get_elements` returns, recording the
                        // wrong (empty) storage under `pending_ret_collection`
                        // and dropping every message element.
                        let mut from_bare = false;
                        let n = self
                            .dyn_name_lookup_innermost(bare)
                            .map(|s| std::borrow::Cow::Owned(s.to_string()))
                            .or_else(|| {
                                let m = self.instance_assoc_member(bare);
                                if h.path.len() == 1 {
                                    bare_member = Some(m.clone());
                                }
                                m.map(std::borrow::Cow::Owned)
                            })
                            .or_else(|| {
                                self.dyn_name_lookup_enclosing(bare)
                                    .map(|s| std::borrow::Cow::Owned(s.to_string()))
                            })
                            .unwrap_or_else(|| {
                                from_bare = true;
                                self.resolve_hier_name(h)
                            });
                        // §23.9 / §8.10: `return str;` of a scalar `string
                        // str` formal, local or property returns that scalar,
                        // not a same-named module-level `str[$]`.
                        if self.has_dynamic_array(&*n)
                            && !(from_bare
                                && h.path.len() == 1
                                && self.scalar_hides_module_coll(bare))
                        {
                            // Frame teardown wipes a subroutine-LOCAL
                            // collection before the caller's assignment
                            // consumes it (the recorded name read back size
                            // 0) — snapshot elements+size under a reserved
                            // name that survives the pop; unpacked-struct
                            // elements member by member under a store that
                            // records their type (`snapshot_ret_structs`).
                            if let Some(su) = self.queue_elem_struct(&n) {
                                let len = self.get_queue_size(&n) as i64;
                                let idx: Vec<i64> = (0..len).collect();
                                self.snapshot_ret_structs(&n, &idx, &su);
                            } else {
                                const RET_SNAP: &str = "__xz_ret_coll__";
                                self.copy_whole_queue(RET_SNAP, &n);
                                self.pending_ret_collection = Some(RET_SNAP.to_string());
                            }
                        } else if self
                            .fn_ret_collection_stack
                            .last()
                            .copied()
                            .unwrap_or(false)
                            && h.path.iter().all(|seg| seg.selects.is_empty())
                        {
                            // A scalar local can shadow a module's fixed
                            // array; only an unpacked return consumes it whole.
                            self.snapshot_ret_fixed(&n);
                        }
                    }
                    if self.pending_ret_collection.is_none() {
                        let an = match bare_member {
                            Some(m) => m,
                            None => self.expr_assoc_name(e),
                        };
                        if let Some(an) = an {
                            if !self.is_associative_array(&an) {
                                self.pending_ret_collection = Some(an);
                            }
                        }
                    }
                    // §13.4, §7.9.9: `return aa;` from a function whose return
                    // type is an associative array. The frame teardown wipes
                    // a local array before the caller's assignment reads it,
                    // so snapshot its entries under a reserved name.
                    if self.pending_ret_collection.is_none()
                        && self.fn_ret_assoc_stack.last().copied().unwrap_or(false)
                    {
                        if let Some(src) = self.ret_assoc_operand_name(e) {
                            self.snapshot_ret_assoc(&src);
                        }
                    }
                    // §13.4: `return '{}`/`return '{...}` — a whole-collECTION
                    // LITERAL returned directly (queue / unsized dynamic array).
                    // The Ident path above cannot fire (there is no storage
                    // name), and `eval_expr` alone collapses a queue to a
                    // single packed scalar, so the caller's `q = f()` lost
                    // elements — an empty `'{}` came back as size 1 (one
                    // phantom element), and `'{a,b}` kept only `a`. When the
                    // CURRENT function returns a collection, snapshot the
                    // literal's elements into the reserved ret name and hand
                    // it through `pending_ret_collection` exactly as the
                    // Ident-return path does.
                    if self.pending_ret_collection.is_none() {
                        self.return_fixed_array_pattern(e);
                    }
                    if self.pending_ret_collection.is_none()
                        && self
                            .fn_ret_collection_stack
                            .last()
                            .copied()
                            .unwrap_or(false)
                    {
                        if matches!(
                            self.unpacked_pattern(e).kind,
                            ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_)
                        ) {
                            const RET_SNAP: &str = "__xz_ret_coll__";
                            // The shared snapshot can still describe an earlier call.
                            // The literal takes the active function's declared return type.
                            let dt = self.return_frame_type();
                            let width = dt.as_ref().map_or(32, |dt| {
                                resolve_type_width(
                                    dt,
                                    Some(&self.module.parameters),
                                    Some(&self.module.typedefs),
                                )
                            });
                            let expand_rows = dt
                                .as_ref()
                                .and_then(|dt| self.fn_ret_coll_dims(dt))
                                .is_none_or(|dims| dims.len() == 1);
                            self.store_queue_literal(RET_SNAP, e, dt.as_ref(), width, expand_rows);
                            // §7.10.5: a bounded-queue return is truncated at
                            // the value boundary; the reserved store is a plain
                            // queue, so cap its size at the declared bound
                            // (#1875); a shorter return keeps its length.
                            if let Some(max) = dt
                                .as_ref()
                                .and_then(|dt| self.ret_queue_max_size(dt))
                            {
                                let len = self.get_queue_size(RET_SNAP).min(u64::from(max));
                                self.set_queue_size(RET_SNAP, len);
                            }
                            self.pending_ret_collection = Some(RET_SNAP.to_string());
                        }
                    }
                    if self.pending_ret_collection.is_none()
                        && self
                            .fn_ret_collection_stack
                            .last()
                            .copied()
                            .unwrap_or(false)
                        && matches!(Self::unparen(e).kind, ExprKind::RangeSelect(_))
                    {
                        if let Some((src, idx, width)) =
                            self.collection_slice_indices(Self::unparen(e))
                        {
                            if let Some(su) = self.queue_elem_struct(&src) {
                                self.snapshot_ret_structs(&src, &idx, &su);
                            } else {
                                const RET_SNAP: &str = "__xz_ret_coll__";
                                let vals = self.collection_values_at(&src, &idx, width);
                                for (i, v) in vals.into_iter().enumerate() {
                                    self.set_signal_value_by_name(
                                        &Self::name_with_index(RET_SNAP, i as i64),
                                        v,
                                    );
                                }
                                self.set_queue_size(RET_SNAP, idx.len() as u64);
                                self.pending_ret_collection = Some(RET_SNAP.to_string());
                            }
                        }
                    }
                    // §7.10.2.4, §7.10.2.5: `return q.pop_front()` on a queue
                    // of fixed-size rows hands back the removed row.
                    if self.pending_ret_collection.is_none()
                        && self
                            .fn_ret_collection_stack
                            .last()
                            .copied()
                            .unwrap_or(false)
                        && let Some(src) = self.pop_row_operand(e)
                    {
                        self.pending_ret_collection = Some(src);
                    }
                    // §13.4.1: an unpacked struct that is an ELEMENT of a
                    // class-property collection (`return q[i];`) or a
                    // subroutine local (`return r;`) has no container value;
                    // assemble it from its leaves.
                    let v = if self.return_frame_is_event() {
                        self.note_event_handle_live();
                        let canon = self
                            .event_handle_capture_key(e)
                            .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string());
                        Self::encode_event_handle_value(&canon)
                    } else if self.pending_ret_collection.is_some() {
                        // §13.4.1: an unpacked return has already been read
                        // into its collection snapshot. Evaluating its bare
                        // function-name variable as a scalar would call the
                        // function again, recursively, because it has no
                        // packed container value.
                        Value::zero(32)
                    } else {
                        match self
                            .struct_elem_type(e)
                            .or_else(|| self.class_nested_struct_read(e))
                        {
                            Some(su) => self.pack_struct_elem_ref(e, &su),
                            None => match self.frame_struct_local(e) {
                                Some((name, su)) => self
                                    .pack_unpacked_struct(&name, &su)
                                    .unwrap_or_else(|| self.eval_expr(e)),
                                // §13.4.1: in the return variable's context,
                                // like `f = e` (`return b + u` with a byte b
                                // and 8-bit u in an int function is 9 bits).
                                // §10.8: a pattern takes the return type.
                                None => match self
                                    .return_frame_type()
                                    .and_then(|dt| self.resolve_tagged_su(&dt))
                                    .and_then(|su| self.eval_tagged_rhs(&su, e).map(|(_, v, _)| v))
                                    .or_else(|| self.ret_struct_elem_value(e))
                                    .or_else(|| self.ret_pattern_value(e))
                                {
                                    Some(v) => v,
                                    None => {
                                        let storage = if xezim_core::vhdl::enabled() && matches!(
                                            e.kind,
                                            ExprKind::Ident(_)
                                                | ExprKind::MemberAccess { .. }
                                                | ExprKind::Index { .. }
                                        ) && self.root_may_hold_struct(e)
                                        {
                                            self.struct_storage_of(e)
                                        } else {
                                            None
                                        };
                                        match storage.and_then(|(name, su)| {
                                            self.pack_unpacked_struct(&name, &su)
                                        }) {
                                            Some(v) => v,
                                            None => match self.fn_ret_ctx_stack.last() {
                                                Some(&w) if w > 0 => self.eval_expr_ctx(e, w),
                                                _ => self.eval_expr(e),
                                            },
                                        }
                                    }
                                },
                            },
                        }
                    };
                    if self.struct_colls_possible()
                        && matches!(
                            e.kind,
                            ExprKind::Ident(_)
                                | ExprKind::MemberAccess(_)
                                | ExprKind::Index { .. }
                        )
                        && (self.root_may_hold_struct(e)
                            || (!self.no_class_objects()
                                && self.chain_may_name_struct_prop(e)
                                && Self::cond_expr_is_effect_free(e, false)))
                    {
                        self.stage_ret_struct_colls(e);
                    }
                    self.return_value = Some(v);
                    // §25.9: return the interface's handle token as well as
                    // its binding, so a memoized `getter().member` receiver
                    // can resolve the instance without repeating the call.
                    // The value of a member (`return bus.data;`) is no interface.
                    let vif_free = self.returns_packed_value() || !self.vif_rhs_possible(e);
                    if let Some(bound) =
                        (!vif_free).then(|| self.resolve_vif_rhs_name_strict(e)).flatten()
                    {
                        if self.is_interface_instance(&bound) {
                            self.return_value =
                                Some(Value::from_u64(Self::iface_handle_token(&bound), 32));
                            self.last_vif_return = Some(bound);
                        }
                    }
                    if let Some(base) = pinned {
                        self.recv_call_memo.truncate(base);
                    }
                }
                self.break_flag = true;
                self.return_flag = true;
            }
            StatementKind::Disable(target) => {
                let name = crate::ast::stmt::disable_name(target);
                if self.disable_deferred_assertion(target) {
                    return;
                }
                // §16.14.6.4: `disable <assertion-label>` clears that
                // procedural assertion's pending instances and nothing
                // else; it does not unwind the enclosing block.
                if self.disable_procedural_assertion(target) {
                    return;
                }
                let fork_target = self.named_fork_target(target);
                // §38.36.1 cbDisable, reported once the disable took effect.
                if self.vpi_cb_mask & vpi_cb::m(vpi_cb::CB_DISABLE) != 0 {
                    self.vpi_note_disable(name, fork_target.as_deref());
                }
                // IEEE 1800-2017 §9.6.2. `disable_target` was set but never
                // read: the only effect was `break_flag`, a GLOBAL flag. So a
                // `disable` broke the innermost loop instead of terminating the
                // named block, truncated the disabling process, and leaked into
                // unrelated processes.
                //
                // A named `fork : blk ... join*` block: terminate the processes
                // it spawned (and their descendants), and CONTINUE. A join_none
                // fork block has already returned, so trying to unwind to it
                // below would run off the end of the disabling process and drop
                // its continuation — which is exactly what used to happen.
                if let Some(children) = fork_target.as_ref().and_then(|key| self.fork_block_children.get_mut(key)).map(std::mem::take) {
                    let mut to_kill: HashSet<usize> = HashSet::default();
                    for &c in &children {
                        to_kill.insert(c);
                        to_kill.extend(self.collect_fork_descendants(c));
                    }
                    // The disabling process may itself be one of them (a child
                    // or deeper descendant disabling its own fork block): it
                    // is terminated with its siblings and unwinds to its end.
                    // §16.4.4: the terminated processes' pending deferred
                    // reports are flushed with them.
                    self.flush_deferred_pids(&to_kill);
                    let self_doomed = to_kill.contains(&self.current_pid);
                    if self.vpi_cb_mask & vpi_cb::m(vpi_cb::CB_END_OF_THREAD) != 0 {
                        self.vpi_threads_ended(to_kill.iter().copied());
                    }
                    {
                        for &pid in &to_kill {
                            self.killed_pids.insert(pid);
                            self.release_killed_process_state(pid);
                            self.vc_cancel_process(pid);
                            self.remove_process_parent(pid);
                            self.process_contexts.remove(&pid);
                            // §9.6.2: purge the killed pid's future-time
                            // #delay too, or the wheel keeps reporting
                            // activity and the idle break never fires
                            // (UVM's run-phase watchdog timer).
                            self.event_queue.remove_pid(pid);
                        }
                        self.event_waiters.remove_pids(&to_kill);
                        for pid in &to_kill { self.wait_order_remaining.remove(pid); }
                        self.instance_event_waiters.remove_pids(to_kill.iter());
                        self.mailbox_get_waiters
                            .retain_all(|w| !to_kill.contains(&w.pid));
                        self.semaphore_get_waiters
                            .retain_all(|w| !to_kill.contains(&w.pid));
                        self.await_waiters
                            .retain(|w| !to_kill.contains(&w.waiter_pid));
                        self.release_killed_from_join_waiters(&to_kill);
                        self.wake_await_waiters(&to_kill);
                        if self_doomed {
                            self.disable_target = Some(name.to_string());
                            self.break_flag = true;
                        }
                        return;
                    }
                }
                // A label naming ANOTHER process's top-level block terminates
                // that process and all of its fork descendants (§9.6.2, #1718);
                // the disabling process carries on. `disable_label_pid` only
                // resolves directly-registered top-level block labels (e.g.
                // `p1`, `top.blk`, `g1.blk`), NOT nested blocks inside another
                // process — so this path is safe. A nested path
                // (`p2.outer.inner`) resolves to None here and falls through
                // to `disable_remote_block_of` below (only unwinding the
                // nested block, leaving p2 alive).
                // §23.9: a plain name is the block this process is inside,
                // before another process's of that label.
                let own = target.root.is_none()
                    && target.path.len() == 1
                    && self.m_scope_stack.iter().any(|n| n == name);
                if let Some(pid) = self.disable_label_pid(target).filter(|_| !own) {
                    if pid != self.current_pid {
                        // §16.14.6.4: disabling another procedure's
                        // outermost scope flushes its pending
                        // procedural assertion queue (and its fork
                        // descendants', terminated with it). Matured
                        // instances are unaffected.
                        let mut pids: HashSet<usize> = HashSet::default();
                        pids.insert(pid);
                        pids.extend(self.collect_fork_descendants(pid));
                        self.flush_proc_pending_pids(&pids);
                        // §16.4.4: the same disable flushes the deferred
                        // assertion report queue.
                        self.flush_deferred_pids(&pids);
                        self.proc_kill(pid);
                        return;
                    }
                }
                // §9.6.2: `disable <task_name>` where OTHER processes are
                // currently executing an invocation of that task terminates
                // those invocations. (Approximation: the whole executing
                // process is terminated — exact for the common `fork
                // task_a; task_b; join` + `disable task_b` shape.)
                // A hierarchical target (`disable u.t`) names the task by
                // its instance path, under which its activations register.
                let task_key = self.disable_task_key(target);
                let task_name = task_key
                    .as_deref()
                    .or_else(|| (target.path.len() == 1).then_some(name));
                if let Some(name) = task_name
                    && let Some(pids) = self.active_task_pids.get(name).cloned()
                {
                    // The disabling process is itself an active activation of
                    // the task (§#19 self-disable): it must unwind its own
                    // call too, not just terminate the other activations.
                    let self_runs_task = pids.contains(&self.current_pid);
                    // If a child disables its ancestor's task, unwind that
                    // activation using its resolved name too. The child is
                    // among the task's descendants and may be killed.
                    let mut ancestors = Vec::new();
                    let mut to_kill = HashSet::default();
                    for pid in pids {
                        if pid == self.current_pid || self.killed_pids.contains(&pid) {
                            continue;
                        }
                        if self.is_fork_ancestor(pid, self.current_pid) {
                            ancestors.push(pid);
                        } else {
                            to_kill.insert(pid);
                        }
                    }
                    // §35.9: an EXPORTED task that is the target returns 0 to
                    // its C caller, and the process carries on in the C code.
                    let handled = !self.dpi_tasks.is_empty()
                        && self.dpi_disable_exported_task(name, &mut to_kill);
                    if handled || !to_kill.is_empty() || !ancestors.is_empty() || self_runs_task {
                        // §9.6.2: `disable <task>` terminates the task's
                        // activity, but the CALLING process RESUMES at the
                        // statement after the task-enabling statement -- it is
                        // not itself killed. So for each independent caller,
                        // kill the fork children it spawned inside the task
                        // (and their descendants), then unpark it and post a
                        // block-disable so its task frame's ScopePop unwinds
                        // and control resumes after the call.
                        for &pid in &to_kill {
                            self.disable_remote_unpark(pid, name);
                        }
                        ancestors.sort_unstable();
                        for pid in ancestors {
                            if !self.killed_pids.contains(&pid) {
                                self.disable_remote_unpark(pid, name);
                            }
                        }
                        // Unwind the calling process's OWN activation of the
                        // task so it resumes after the task-enabling statement
                        // (§9.6.2). Unambiguous: the disabler IS that
                        // activation, and the disable originates in its body,
                        // so the top task frame to unwind is its own — even
                        // for a qualified name `disable a.t`.
                        if self.killed_pids.contains(&self.current_pid) {
                            self.disable_target = Some(name.to_string());
                            self.break_flag = true;
                        } else if self_runs_task {
                            self.disable_target = Some(name.to_string());
                            self.break_flag = true;
                            self.disable_check_pending = true;
                        }
                        return;
                    }
                }
                // §9.6.2: a block this process cannot be executing is another
                // process's, found now. Posting the disable for the process
                // loop to resolve lost the rest of a nested `begin ... end`
                // around it (`#5 begin disable lab.sub; ... end`). A path
                // names the block's process by its head (`lab.sub`).
                if !self.disable_may_be_own(target) {
                    // §16.14.6.4: disabling another procedure's outermost
                    // scope flushes its pending procedural assertion
                    // queue, even when that procedure is not currently
                    // executing (its queue holds this time step's
                    // instances). A nested block or task name flushes
                    // nothing (`flush_proc_pending_outermost`).
                    self.flush_proc_pending_outermost(target);
                    // §16.4.4: disabling another procedure's outermost
                    // scope flushes its deferred assertion report queue,
                    // even when that procedure is not currently executing
                    // (its queue holds this time step's reports). A nested
                    // block or task name flushes nothing
                    // (`flush_deferred_outermost`).
                    self.flush_deferred_outermost(target);
                    let only = if target.path.len() > 1 {
                        let mut head = target.clone();
                        head.path.pop();
                        self.disable_label_head_pid(&head)
                    } else {
                        None
                    };
                    self.disable_remote_block_of(name, only);
                    return;
                }
                // §16.14.6.2/§16.14.6.4: disabling this procedure's own
                // outermost scope is a flush point for its pending
                // procedural instances; a nested block is not. The
                // outermost named block heads the `%m` chain, or is the
                // process's top-level label when that block was
                // flattened into the process frame.
                // §16.4.4: the same flush applies to the deferred
                // assertion report queue.
                if self.is_process_top_label(self.current_pid, name)
                    || (self.m_scope_stack.first().is_some_and(|n| n == name)
                        && self
                            .process_m_label
                            .get(&self.current_pid)
                            .is_none_or(|l| l == name))
                {
                    self.flush_proc_pending_outermost(target);
                    if !self.sva_proc_pending.is_empty() {
                        let pid = self.current_pid;
                        self.sva_proc_pending.retain(|p| p.1 != pid);
                    }
                    self.flush_deferred_outermost(target);
                    let pid = self.current_pid;
                    self.flush_deferred_reports(pid);
                }
                // Otherwise unwind this process to the end of the named block
                // (or the named task): the SeqBlock / task-call arm clears the
                // flags when it sees its own name, so execution resumes after
                // it. For a loop-body block that is `continue`; for a block
                // enclosing the loop it is `break`.
                self.disable_target = Some(name.to_string());
                self.break_flag = true;
                // Not yet known to be this process's own block: the process
                // loop checks, and hands it to `disable_remote_block` if not.
                self.disable_check_pending = true;
            }
            StatementKind::DisableFork => {
                // LRM §9.6.2: terminate all active descendant processes of the
                // calling process (children AND their descendants), then return.
                let cur = self.current_pid;
                let to_kill = self.collect_fork_descendants(cur);
                if self.vpi_cb_mask & vpi_cb::m(vpi_cb::CB_END_OF_THREAD) != 0 {
                    self.vpi_threads_ended(to_kill.iter().copied());
                }
                for &pid in &to_kill {
                    // Mark killed so any already-queued continuation is dropped
                    // at dispatch, and purge every place the process can be
                    // parked so it never resumes and never satisfies a join.
                    self.killed_pids.insert(pid);
                    self.release_killed_process_state(pid);
                    self.vc_cancel_process(pid);
                    self.remove_process_parent(pid);
                    self.process_contexts.remove(&pid);
                    // §9.6.2: incl. its future-time #delay (see above).
                    self.event_queue.remove_pid(pid);
                }
                self.event_waiters.remove_pids(&to_kill);
                for pid in &to_kill { self.wait_order_remaining.remove(pid); }
                self.instance_event_waiters.remove_pids(to_kill.iter());
                self.condition_waiters.retain(|(p, _)| !to_kill.contains(p));
                self.ready_condition_waiters
                    .retain(|(p, _)| !to_kill.contains(p));
                for p in &to_kill {
                    self.unindex_cond_waiter(*p);
                    self.cond_waiter_conditions.remove(p);
                }
                self.inactive_queue.retain(|(p, _)| !to_kill.contains(p));
                self.nba_region_waiters
                    .retain(|(p, _)| !to_kill.contains(p));
                self.deferred_clocking_conts
                    .retain(|(p, _)| !to_kill.contains(p));
                self.deferred_clocking_guarded
                    .retain(|(w, _)| !to_kill.contains(&w.pid));
                self.mailbox_get_waiters
                    .retain_all(|w| !to_kill.contains(&w.pid));
                self.semaphore_get_waiters
                    .retain_all(|w| !to_kill.contains(&w.pid));
                self.await_waiters
                    .retain(|w| !to_kill.contains(&w.waiter_pid));
                // A killed process must no longer hold back a join waiter: drop
                // it from every waiter's expected children, and wake any waiter
                // whose remaining children are now all accounted for.
                self.release_killed_from_join_waiters(&to_kill);
                self.wake_await_waiters(&to_kill);
            }
            StatementKind::WaitFork => {
                // §9.6.1 in a task entered from C (DPI export): the task cannot
                // park, so wait here until every child of this process is done
                // (#204). Elsewhere the suspend-aware runner handles it.
                if self.dpi_cur_task.is_some() {
                    self.dpi_wait_fork();
                } else if self.dpi_export_depth > 0 {
                    let me = self.current_pid;
                    self.run_nested_until(|sim| !sim.has_wait_fork_children(me));
                }
            }
            StatementKind::RsReturn => {
                self.rs_return_flag = true;
                self.break_flag = true;
            }
            StatementKind::RsAction { body } => {
                let prev = self.rs_return_flag;
                self.rs_return_flag = false;
                self.exec_statement(body);
                let triggered = self.rs_return_flag;
                self.rs_return_flag = prev;
                if triggered {
                    // Consume the break we raised for our RsReturn so the
                    // enclosing sequence continues with the next production.
                    self.break_flag = false;
                }
            }
            StatementKind::Wait { condition, stmt } => {
                if self.wait_condition_true(condition) {
                    self.exec_statement(stmt);
                } else if self.dpi_cur_task.is_some() {
                    // §35.5.2: inside an imported task running on its own
                    // stack, the calling process parks until the condition
                    // holds (dpi_task.rs).
                    self.dpi_wait_condition(condition);
                    if !self.finished {
                        self.exec_statement(stmt);
                    }
                } else if self.dpi_export_depth > 0 {
                    // A task entered from C (DPI export, §35.8) cannot park:
                    // wait here, running the scheduler until the condition
                    // holds (#204). §9.7.4: the condition is level-sensitive,
                    // so it is evaluated here, in the task's own frame, after
                    // every time slot the scheduler runs. It used to be parked
                    // as a condition waiter of a fresh process instead, which
                    // the nested loop never re-checked unless a recognised
                    // write named one of its operands: an event's triggered
                    // state or a pending clock left it parked until the run
                    // ended, and the fresh process could not see the task's
                    // automatic variables at all (#279).
                    self.run_nested_until(|sim| sim.wait_condition_true(condition));
                    if !self.finished {
                        self.exec_statement(stmt);
                    }
                } else {
                    // IEEE 1800-2023 §9.7.4: `wait(cond)` must block when the
                    // condition is false. `exec_statement` is the synchronous
                    // path (used for loop bodies), so it normally can't park.
                    // But `run_process_stmts` may have set `exec_park_cont` to
                    // the full continuation. If so, park the process and set
                    // return_flag to unwind all the way back to run_process_stmts.
                    if let Some(cont) = self.exec_park_cont.take() {
                        self.park_condition_waiter(self.current_pid, cont, condition);
                        self.parked_from_exec = true;
                        self.return_flag = true;
                        self.break_flag = true;
                    }
                }
            }
            StatementKind::Assertion(a) => {
                use crate::ast::stmt::AssertionKind;
                // The site's label: a module item's own (§16.5), or the name
                // of the block the parser wrapped a labelled procedural
                // statement in (§9.3.1).
                let wrap_label = self.assert_wrap_label.take();
                let site_label: Option<String> =
                    a.label.as_ref().map(|l| l.name.clone()).or(wrap_label);
                // LRM §16.5 — concurrent (`assert property (…)`) defers
                // evaluation to the observed region. We queue an
                // `ObservedProbe`; the drain in `drain_observed_region`
                // re-evaluates the predicate against the post-NBA settled
                // state and folds the outcome into assertion_stats. The
                // action / else_action are not run for concurrent variants
                // today — they'd need to fire in the reactive region,
                // which is its own follow-up.
                if a.is_property {
                    // §16.15 `default disable iff <guard>;` (a marker item
                    // the parser emits in the declaring scope).
                    if let ExprKind::SystemCall(bx_system_call) = &a.expr.kind
                        && bx_system_call.name == "$sva_default_disable"
                    {let (_name, args) = (&bx_system_call.name, &bx_system_call.args);
                        if let Some(g) = args.first() {
                            let mut g = g.clone();
                            self.sva_resolve_signals(&mut g);
                            // Keyed by the declaring scope's full path (a
                            // generate block included).
                            let scope = self.m_path();
                            self.sva_default_disable.insert(scope, g);
                            // It governs the whole scope, so assertions
                            // registered before it are covered too.
                            self.sva_sites_gen += 1;
                            for i in 0..self.sva_sites.len() {
                                if !self.sva_sites[i].explicit_disable {
                                    let key = self.sva_sites[i].disable_scope.clone();
                                    let disable = self.sva_default_disable_for(&key);
                                    let memo =
                                        disable.as_ref().and_then(|g| self.sva_guard_memo(g));
                                    let site = &mut self.sva_sites[i];
                                    site.quiet_disable =
                                        disable.as_ref().is_some_and(Self::sva_quiet_disable);
                                    // Not the result of the guard it had, an
                                    // outer scope's default (§16.15).
                                    site.guard_memo = memo;
                                    site.disable = disable;
                                }
                            }
                        }
                        return;
                    }
                    // LRM §16.6: `assert property (p_name);` —
                    // resolve a bare property-name reference to its
                    // stored body before dispatching to SVA. The
                    // property's body was captured at parse time
                    // (common `@(clk) <expr>` shape) and stored in
                    // `module.property_decls`.
                    let resolved_expr: Expression = match &a.expr.kind {
                        ExprKind::Ident(_) | ExprKind::MemberAccess(_)
                            if let Some(name) = self.sva_named_key(&a.expr) =>
                        {
                            if let Some(body) = self.sva_body_with_defaults(&name) {
                                body
                            } else {
                                a.expr.clone()
                            }
                        }
                        // §16.6: `assert property (p(actuals));` — an
                        // INSTANTIATION of a named property with a port
                        // list. Resolve the body and substitute each formal
                        // for its positional actual (the substitution walker
                        // descends into SvaClocked, so a formal used as the
                        // CLOCK — `p(clk, ...)` — binds too). Previously
                        // this shape fell through unresolved and the assert
                        // was silently dropped: it never passed, never
                        // failed, and read as always-true.
                        ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                            // §26.3: `pkg::p(...)` names that package's
                            // property; any other dotted name its leaf.
                            let pname: Option<String> =
                                self.sva_named_key(func).or_else(|| match &func.kind {
                                    ExprKind::Ident(h)
                                        if !h.path.is_empty()
                                            && h.path.iter().all(|s| s.selects.is_empty()) =>
                                    {
                                        Some(h.path.last().unwrap().name.name.clone())
                                    }
                                    _ => None,
                                });
                            let resolved = pname.and_then(|n| {
                                let body = self.module.property_decls.get(&n).cloned()?;
                                let map = self.sva_bind_actuals(&n, args);
                                Some(super::elaborate::rewrite_expr(
                                    &body,
                                    "",
                                    &map,
                                    &std::collections::HashSet::new(),
                                    &HashMap::default(),
                                ))
                            });
                            resolved.unwrap_or_else(|| a.expr.clone())
                        }
                        _ => a.expr.clone(),
                    };
                    // LRM §16.5: a `SvaClocked{events, body}` body
                    // registers a clocked site instead of going through
                    // the per-iteration observed-probe path. Dedup by
                    // span_key so re-execution (e.g. inside an always
                    // block) doesn't grow the site list unbounded.
                    // A clockless `assert property` samples on the default
                    // clocking (§14.12).
                    // §16.5 (#1717): when the top-level body is NOT itself
                    // `SvaClocked` but carries its clock inside a referenced
                    // sequence/property operand (`sa |-> pb` expands to
                    // `@(posedge clk) a |-> @(posedge clk) b`), recover the
                    // shared clock from the raw body and use it as the site's
                    // clock. Otherwise the operand's clock is invisible to
                    // the `SvaClocked` match below and the assertion falls
                    // into the unclocked (boolean observed-probe) path, which
                    // silently drops a temporal property.
                    let mut clocked: Option<(Vec<EventExpr>, Expression)> = None;
                    if !matches!(resolved_expr.kind, ExprKind::SvaClocked(_)) {
                        clocked = self.sva_lift_embedded_clock(&resolved_expr);
                        // §16.16.1: with no explicit, inferred or default
                        // leading clock, a multiclocked property attempts
                        // on its unique semantic leading clock
                        // (`(@(c) a) ##1 (@(d) b)`, `strong(...)`, an
                        // implication whose antecedent leads with `c`).
                        if clocked.is_none()
                            && self
                                .sva_assertion_clock(
                                    a.inferred_clock.as_deref(),
                                    a.span,
                                    self.running_instance_scope(),
                                )
                                .is_none()
                        {
                            clocked = self.sva_semantic_leading_clock(&resolved_expr);
                        }
                        if clocked.is_none() {
                            clocked = self.sva_leading_embedded_clock(&resolved_expr)
                                .map(|events| (events, resolved_expr.clone()));
                        }
                    }
                    if clocked.is_none() {
                        clocked = match &resolved_expr.kind {
                            ExprKind::SvaClocked(bx_sva_clocked) => {let (events, body) = (&bx_sva_clocked.events, &bx_sva_clocked.body);
                                // §16.13.3: juxtaposing two clocking events
                                // nullifies the first, so `@(d) @(c) x` is
                                // `@(c) x` — attempts start on `c` alone,
                                // through any parentheses around the inner
                                // clocked body.
                                let mut events = events.clone();
                                let mut body = (**body).clone();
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
                                self.sva_resolve_inferred_events(
                                    &mut events, a.inferred_clock.as_deref(), a.span,
                                );
                                Some((events, body))
                            }
                            _ => self
                                .sva_assertion_clock(
                                    a.inferred_clock.as_deref(),
                                    a.span,
                                    self.running_instance_scope(),
                                )
                                .map(|event| (vec![event], resolved_expr.clone())),
                        };
                    }
                    if let Some((events, body)) = clocked {
                        let span_key = a.span.start as usize;
                        let here = self.running_instance_scope();
                        let existing = self.sva_sites.iter().position(|s| {
                            s.span_key == span_key && s.dedup_scope == here
                        });
                        let idx = match existing {
                            Some(i) => i,
                            None => {
                                self.register_sva_site(a, events, body, site_label.as_deref(), &[]);
                                self.sva_sites.len() - 1
                            }
                        };
                        // §16.14.6.2: each execution of a procedural
                        // concurrent assertion queues one instance, with the
                        // automatic variables it reads captured now.
                        if self.sva_sites[idx].procedural {
                            let mut env = self.sva_sites[idx].lv_init.clone();
                            for (k, name) in &self.sva_sites[idx].captured {
                                // §16.14.6.1: an automatic variable is in
                                // the frame; a static block local captured
                                // under `const'` lives in its cell.
                                let v = self
                                    .local_stack
                                    .last()
                                    .and_then(|m| m.get(name.as_str()))
                                    .or_else(|| {
                                        self.static_block_decl_names
                                            .contains(name.as_str())
                                            .then(|| self.sig_get(name.as_str()))
                                            .flatten()
                                    });
                                if let Some(v) = v {
                                    env[*k] = v.clone();
                                }
                            }
                            let pid = if self.settling {
                                usize::MAX
                            } else {
                                self.current_pid
                            };
                            self.sva_proc_pending.push((idx, pid, env));
                        }
                        return;
                    }
                    // The unclocked property's outcomes land on the site's
                    // own entry (file, line, kind and label), not on a
                    // locationless one keyed by a synthetic name.
                    let src = self.current_src_file();
                    let stat_key = Self::assert_stat_key(a.span.start as usize, src);
                    self.note_assert_label(stat_key, site_label.as_deref());
                    let kind: u8 = match a.kind {
                        AssertionKind::Assert => 0,
                        AssertionKind::Assume => 1,
                        AssertionKind::Cover => 2,
                    };
                    let this_handle = self.this_stack.last().and_then(|t| *t);
                    self.pending_observed.push(ObservedProbe {
                        dedup_scope: self.running_instance_scope().to_owned(),
                        stat_key,
                        loc: (src, a.span.start as usize),
                        kind,
                        predicate: resolved_expr,
                        this_handle,
                    });
                    return;
                }
                // §20.12: an assertion that is off is not evaluated.
                let ctl = if self.assert_ctl_on {
                    let st = self
                        .assert_ctl_state(&self.imm_assert_ident(a, site_label.as_deref()));
                    if !st.enabled() {
                        return;
                    }
                    st
                } else {
                    Default::default()
                };
                let true_branch = self.eval_expr(&a.expr).is_true();
                if let Some(kind) = a.deferred {
                    self.queue_deferred_assert(a, kind, true_branch, site_label.as_deref());
                    return;
                }
                // Track per-site tallies for end-of-sim summary + JSON DB.
                let kind_tag: u8 = match a.kind {
                    AssertionKind::Assert => 0,
                    AssertionKind::Assume => 1,
                    AssertionKind::Cover => 2,
                };
                let src = self.current_src_file();
                let stat_key = Self::assert_stat_key(a.span.start as usize, src);
                self.note_assert_label(stat_key, site_label.as_deref());
                let cov_scope = self.running_instance_scope().to_owned();
                let entry = self
                    .assertion_stats
                    .entry(stat_key)
                    .or_insert(AssertionStat {
                        kind: kind_tag,
                        loc: Some((src, a.span.start as usize)),
                        pass_count: 0,
                        fail_count: 0,
                    });
                if true_branch {
                    if self.coverage_control.record(&cov_scope, stat_key, true) { entry.pass_count = entry.pass_count.saturating_add(1); }
                } else {
                    if self.coverage_control.record(&cov_scope, stat_key, false) { entry.fail_count = entry.fail_count.saturating_add(1); }
                }
                if !true_branch {
                    if !ctl.fail_action() {
                    } else if let Some(ea) = &a.else_action {
                        self.exec_statement(ea);
                    } else if kind_tag != 2 {
                        // §16.3: with no `else` clause a failure calls
                        // `$error` (a cover has no failure action).
                        self.emit_severity_text("Error", ASSERT_DEFAULT_ERROR);
                    }
                } else if let Some(ac) = &a.action {
                    if ctl.pass_action(false) {
                        self.exec_statement(ac);
                    }
                }
            }
            StatementKind::ProceduralContinuous(pc) => match pc {
                ProceduralContinuous::Assign { lvalue, rvalue }
                | ProceduralContinuous::Force { lvalue, rvalue } => {
                    // §4.4.2.2: this may end a loop that the late rounds
                    // stopped (`note_late_overrides`).
                    self.override_stmts += 1;
                    // §10.6.2: the target's indices are evaluated once, when
                    // the statement runs. An x or z index selects nothing
                    // (§11.5.1), so the statement does nothing.
                    let fixed = self.force_fixed_selects(lvalue);
                    // The hold form, `force b[k] = b[k];`, which UPF
                    // retention writes in a loop over an array: the
                    // right-hand side reads the element the force picked,
                    // with the same index values, so the force holds that
                    // element after `k` changes. §10.6.2 rules out a
                    // non-constant select in a force target, so this is
                    // xezim's reading of the form, not the LRM's. Any other
                    // right-hand side (`b[k] + 1`, `b[j]`, `{b[k]}`) follows
                    // its operands, `k` too.
                    let hold = fixed.as_ref().filter(|_| {
                        matches!(pc, ProceduralContinuous::Force { .. })
                            && Self::same_target_expr(lvalue, rvalue)
                    });
                    let rvalue = hold.unwrap_or(rvalue);
                    let lvalue = fixed.as_ref().unwrap_or(lvalue);
                    if !matches!(lvalue.kind, ExprKind::Concatenation(_))
                        && self.force_index_xz(lvalue)
                    {
                        return;
                    }
                    if self.try_force_unpacked_struct(
                        lvalue,
                        rvalue,
                        matches!(pc, ProceduralContinuous::Force { .. }),
                    ) {
                        // §10.6: as after any other force (below).
                        self.settle_after_proc_write();
                        return;
                    }
                    // §10.6.1/§10.6.2 concatenation LHS (#1873 item 2):
                    // decompose into per-member overrides (each member is a
                    // tracked slice of the concat RHS) rather than a one-time
                    // untracked plain write.
                    if matches!(lvalue.kind, ExprKind::Concatenation(_)) {
                        let is_force = matches!(pc, ProceduralContinuous::Force { .. });
                        self.apply_concat_override(lvalue, rvalue, is_force);
                        self.settle_after_proc_write();
                        return;
                    }
                    // LRM §10.6.2 `force` and §10.6.1 procedural continuous
                    // `assign` are TWO INDEPENDENT override layers: the
                    // force sits ABOVE the procedural assign. The central
                    // write guard (`forced_signals`) holds the EFFECTIVE
                    // value (force wins over assign); each layer keeps its
                    // own state so `release` re-establishes a surviving
                    // `assign`, `assign` can't clobber an active `force`,
                    // and `deassign` can't touch an active `force`.
                    let is_force = matches!(pc, ProceduralContinuous::Force { .. });
                    // §10.6/§10.7: evaluate the RHS with the target's width
                    // context so an unfitted operation (e.g. `x + y` into a
                    // wider target) keeps its carry/extension bits. Without
                    // this, `force/assign` would use the self-determined width.
                    // Scope the width-aware eval to RHS that actually take the
                    // target's context (binary/select ops); for literals and
                    // aggregate patterns this equals self-determined eval and a
                    // struct target must keep its own pattern path.
                    let v = self.eval_override(|sim| {
                        if Self::rhs_takes_context(rvalue) {
                            sim.eval_target_rhs(lvalue, rvalue)
                        } else {
                            sim.eval_expr(rvalue)
                        }
                    });
                    let partial_sel = if is_force
                        && matches!(
                            lvalue.kind,
                            ExprKind::Index { .. }
                                | ExprKind::RangeSelect(_)
                                | ExprKind::MemberAccess(_)
                                | ExprKind::Ident(_)
                        ) {
                        self.force_select_part(lvalue)
                    } else {
                        None
                    };
                    if let Some((sel, clip)) = partial_sel {
                        // A whole port that a collapsed connection shares with
                        // a variable is forced as a part force of all its
                        // bits (`force_port_whole`): it reports cbForce and
                        // settles as a whole force does (below).
                        let whole_id = self.whole_part_target(lvalue, &sel);
                        self.force_partial(sel, rvalue, clip, Some(v));
                        if whole_id.is_some() {
                            if self.vpi_cb_mask != 0 {
                                self.vpi_notify_override(vpi_cb::CB_FORCE, whole_id);
                            }
                            self.settle_after_proc_write();
                        }
                        return;
                    }
                    let target = self.force_target(lvalue);
                    let vpi_target = target.as_ref().map(|(_, id)| *id);
                    if let Some((_, Some(id))) = &target {
                        self.note_late_override_hit(*id);
                    }

                    if is_force {
                        // Force wins over any existing procedural assign:
                        // record it as the effective override. If a proc-
                        // assign is active underneath (same id), it stays
                        // tracked but stops driving until release. A force
                        // also REPLACES a prior force on the same target
                        // (§10.6.2), so lift the previous override first —
                        // the guarded write paths would drop this very write.
                        // (The proc-assign layer is NOT lifted here: a force
                        // merely supersedes a surviving procedural assign,
                        // which resumes on release — §10.6.1/§10.6.2.)
                        if let Some((_, Some(id))) = &target {
                            let id = *id;
                            self.unforce_cell(id);
                            self.force_active_ids.insert(id);
                        }
                        if let Some((name, _)) = &target {
                            self.forced_names.remove(name);
                        }
                        self.assign_value(lvalue, &v);
                        self.ctl_note_deposit(lvalue);
                        match &target {
                            Some((name, Some(id))) => {
                                self.force_cell(*id, v);
                                self.arm_force_expr(name.clone(), lvalue, rvalue);
                            }
                            Some((name, None)) => {
                                self.forced_names.insert(name.clone());
                                self.arm_force_expr(name.clone(), lvalue, rvalue);
                            }
                            None => self.untracked_override_write = true,
                        }
                    } else {
                        // Procedural continuous `assign`: record in the assign
                        // layer (below force). If a force holds this target,
                        // the force's value stays effective; the assign value
                        // is stashed and will drive once the force releases.
                        if let Some((_, Some(id))) = &target {
                            let id = *id;
                            self.proc_assign_signals.insert(id, v.clone());
                            if self.partial_forces.contains_key(&id)
                                && !self.force_active_ids.contains(&id)
                            {
                                // §10.6.1: the assign drives the bits a part
                                // force leaves free.
                                self.refresh_partial_force(id, lvalue, false);
                            } else if !self.force_active_ids.contains(&id)
                                && !self.partial_forces.contains_key(&id)
                            {
                                self.unforce_cell(id);
                                self.assign_value(lvalue, &v);
                                // A net's gate must see the override.
                                self.ctl_note_deposit(lvalue);
                                if is_packed_id(id) {
                                    self.packed.release_forced(id);
                                    self.forced_signals.insert(id, v);
                                } else {
                                    let stored =
                                        self.signal_table.get(id).cloned().unwrap_or(v);
                                    self.forced_signals.insert(id, stored);
                                }
                            }
                        } else if let Some((name, None)) = &target {
                            self.proc_assign_names.insert(name.clone());
                            if !self.forced_names.contains(name) {
                                self.forced_names.remove(name);
                                self.assign_value(lvalue, &v);
                                self.ctl_note_deposit(lvalue);
                                self.forced_names.insert(name.clone());
                            }
                        } else {
                            // Unsupported lvalue shape (part-select, concat,
                            // …): degrade to a plain write, as before.
                            self.assign_value(lvalue, &v);
                            self.untracked_override_write = true;
                        }
                        self.arm_proc_assign_expr(
                            target
                                .as_ref()
                                .map(|(n, _)| n.clone())
                                .unwrap_or_default(),
                            lvalue,
                            rvalue,
                        );
                    }
                    // §38.36.1 cbForce / cbAssign, after the override took hold.
                    if let Some(sig) = vpi_target {
                        if self.vpi_cb_mask != 0 {
                            let reason = if is_force {
                                vpi_cb::CB_FORCE
                            } else {
                                vpi_cb::CB_ASSIGN
                            };
                            self.vpi_notify_override(reason, sig);
                        }
                    }
                    // §10.6: a force/assign that changed the target must let
                    // downstream combinational logic re-settle so a read in
                    // the statement after it sees the propagated value (e.g.
                    // `force q=1; s1 = w;` with `wire w = q;`). Mirrors what a
                    // normal procedural write does.
                    self.settle_after_proc_write();
                }
                ProceduralContinuous::Release(lvalue) | ProceduralContinuous::Deassign(lvalue) => {
                    // §10.6.1, §10.6.2: with no override active anywhere there
                    // is nothing to lift, so the target is not even resolved:
                    // a testbench that releases its idle forces at every clock
                    // spent most of its run resolving those paths. Indices
                    // that only read pick no bits then, and are not evaluated
                    // (`[PROF] release_index_evals`). Compiled code takes the
                    // same test before handing such a statement over.
                    if self.skip_idle_release(stmt) {
                        return;
                    }
                    // §4.4.2.2: this may end a loop that the late rounds
                    // stopped (`note_late_overrides`).
                    self.override_stmts += 1;
                    let idle = self.overrides_idle();
                    // §10.6.2, §11.4.1: the release takes the bits its indices
                    // select when it runs, each index evaluated once and in
                    // order, as the force took them; with nothing to release
                    // too when one calls a function, or increments or assigns
                    // something.
                    let fixed = self.force_fixed_selects(lvalue);
                    self.release_index_evals += u64::from(fixed.is_some());
                    let lvalue = fixed.as_ref().unwrap_or(lvalue);
                    // An index may have forced or assigned something. A select
                    // with a side effect in a hierarchical name is left to the
                    // full path, which evaluates it.
                    if idle && self.overrides_idle() && Self::release_indices_pure(lvalue) {
                        self.release_noop_skips += 1;
                        return;
                    }
                    self.release_target_walks += 1;
                    if !matches!(lvalue.kind, ExprKind::Concatenation(_))
                        && self.force_index_xz(lvalue)
                    {
                        return;
                    }
                    if self.try_release_unpacked_struct(
                        lvalue,
                        matches!(pc, ProceduralContinuous::Release(_)),
                    ) {
                        return;
                    }
                    // §10.6.1/§10.6.2 concatenation LHS (#1873 item 2):
                    // release/deassign every member signal.
                    let is_release = matches!(pc, ProceduralContinuous::Release(_));
                    if matches!(lvalue.kind, ExprKind::Concatenation(_)) {
                        self.release_concat_override(lvalue, is_release);
                        return;
                    }
                    // §10.6.1 `deassign` removes a procedural continuous
                    // assign; §10.6.2 `release` removes a `force`. They act
                    // on INDEPENDENT layers (§10.6.1/§10.6.2): `deassign`
                    // never touches an active force, and `release` re-
                    // establishes a surviving procedural `assign`.
                    if is_release
                        && matches!(
                            lvalue.kind,
                            ExprKind::Index { .. }
                                | ExprKind::RangeSelect(_)
                                | ExprKind::MemberAccess(_)
                                | ExprKind::Ident(_)
                        )
                    {
                        if let Some((sel, _)) = self.force_select_part(lvalue) {
                            // cbRelease of a whole port, as below.
                            let whole_id = self.whole_part_target(lvalue, &sel);
                            self.release_partial(sel);
                            if whole_id.is_some() && self.vpi_cb_mask != 0 {
                                self.vpi_queue_release(vpi_cb::CB_RELEASE, whole_id);
                            }
                            return;
                        }
                    }
                    let target = self.force_target(lvalue);
                    let vpi_target = target.as_ref().map(|(_, id)| *id);

                    if is_release {
                        // Lift the FORCE layer. The proc-assign layer (if
                        // any) survives and resumes driving now.
                        let proc_assign_was_active = match &target {
                            Some((_, Some(id))) => self.proc_assign_signals.contains_key(id),
                            Some((name, None)) => self.proc_assign_names.contains(name),
                            None => false,
                        };
                        self.release_override(
                            target.as_ref().map(|(n, id)| (n.as_str(), *id)),
                        );
                        if proc_assign_was_active {
                            // Re-establish the procedural assign as the new
                            // effective override. Its value is current (the
                            // assign layer kept re-evaluating while forced),
                            // or re-derive it from the expression below.
                            self.reestablish_proc_assign(&target);
                        }
                    } else {
                        // Remove the PROC-ASSIGN layer. If a force still
                        // holds the target it is untouched (release is the
                        // only thing that lifts a force).
                        let force_still_active = match &target {
                            Some((_, Some(id))) => {
                                self.force_active_ids.contains(id)
                                    || self.partial_forces.contains_key(id)
                            }
                            Some((name, None)) => self.forced_names.contains(name),
                            None => false,
                        };
                        match &target {
                            Some((_, Some(id))) => {
                                let id = *id;
                                self.proc_assign_signals.remove(&id);
                            }
                            Some((name, None)) => {
                                self.proc_assign_names.remove(name);
                            }
                            None => {}
                        }
                        self.remove_active_proc_assign(
                            target.as_ref().map(|(n, _)| n.as_str()).unwrap_or(""),
                        );
                        if !force_still_active {
                            self.release_override(
                                target.as_ref().map(|(n, id)| (n.as_str(), *id)),
                            );
                        }
                    }
                    // §38.36.1 cbRelease / cbDeassign, reported once the
                    // released net has been re-driven.
                    if let Some(sig) = vpi_target {
                        if self.vpi_cb_mask != 0 {
                            let reason = if is_release {
                                vpi_cb::CB_RELEASE
                            } else {
                                vpi_cb::CB_DEASSIGN
                            };
                            self.vpi_queue_release(reason, sig);
                        }
                    }
                    // Release/deassign lets the natural deferred re-drive
                    // (`redrive_released_signal` -> `pending_release_ids`)
                    // return the net to its drivers' value; an eager settle
                    // here would bypass that and leave a released net at its
                    // forced value (e.g. a constant driver released inside an
                    // `always_comb`). No immediate settle.
                }
            },
            StatementKind::RandCase { items } => {
                if let Some(i) = self.randcase_pick(items) {
                    let stmt = items[i].1.clone();
                    self.exec_statement(&stmt);
                }
            }
            StatementKind::Typedef(td) => {
                // §6.18: a block-local typedef registers its width and
                // underlying type so later declarations in this process
                // resolve it — it was parsed and DISCARDED before, so a
                // local `typedef struct packed {...} t; t v;` lost the
                // member layout. Enum members become named constants.
                // §8.5: in a class method, by the class's own constants too.
                let spec = self.class_type_env(&td.data_type);
                let (w, data_type) = if let DataType::TypeReference {
                    name, dimensions, ..
                } = &td.data_type
                    && !name.has_scope()
                    && let Some(concrete) = self.resolve_type_param_binding(&name.name.name)
                {
                    self.resolve_bound_typedef_type(&concrete, dimensions)
                } else {
                    let params = self.spec_param_env(&spec);
                    let w = super::elaborate::resolve_type_width_env(
                        &td.data_type,
                        Some(&params),
                        Some(&self.module.typedefs),
                    );
                    // The table holds no class parameters: fold them in.
                    let data_type = match spec {
                        Some(_) => Self::fold_packed_dims_with_params(&td.data_type, &params),
                        None => td.data_type.clone(),
                    };
                    (w, data_type)
                };
                // §6.18: it hides a typedef of the class in this method.
                if matches!(self.class_context_stack.last(), Some(Some(_))) {
                    self.record_local_typedef_type(&td.name.name, &td.name.name);
                }
                // The same type again changes no table, so the caches built
                // from the tables still hold.
                if self.local_typedef_unchanged(td, w, &data_type) {
                    return;
                }
                self.type_tables_gen += 1;
                self.declaration_typedefs.get_or_insert_with(|| {
                    (
                        self.module.typedefs.clone(),
                        self.module.typedef_types.clone(),
                    )
                });
                let prev_w = self.module.typedefs.get(&td.name.name).copied();
                let prev_dt = self.module.typedef_types.get(&td.name.name).cloned();
                if prev_w.is_some() || prev_dt.is_some() {
                    self.local_typedef_undo.push((
                        td.name.name.clone(),
                        prev_w,
                        prev_dt,
                    ));
                }
                self.module.typedefs.insert(td.name.name.clone(), w);
                self.module
                    .typedef_types
                    .insert(td.name.name.clone(), data_type);
                self.typedef_layouts_by_width = None;
                if let Some(set) = self.plain_class_types.borrow_mut().as_mut() {
                    set.remove(&td.name.name);
                }
                *self.coll_member_names.borrow_mut() = None;
                if !td.dimensions.is_empty() {
                    self.module
                        .typedef_unpacked_dims
                        .insert(td.name.name.clone(), td.dimensions.clone());
                }
                if let Some(members) = self.register_local_enum_members(&td.data_type) {
                    self.module
                        .enum_members
                        .insert(td.name.name.clone(), members);
                    self.type_tables_gen += 1;
                }
            }
            StatementKind::VarDecl {
                data_type,
                lifetime,
                declarators,
            } => self.exec_stmt_var_decl(stmt, data_type, lifetime, declarators),
            StatementKind::ParamDecl {
                data_type,
                declarators,
                ..
            } => self.exec_stmt_param_decl(stmt, data_type, declarators),
            StatementKind::EventTrigger {
                name,
                nonblocking,
                target,
                ..
            } => {
                // §15.5: a procedural-local or by-value formal `event` handle
                // shadows module/class members (`local_stack` holds its encoded
                // canonical target key).
                let is_bare_target = target.as_deref().is_none_or(|t| {
                    matches!(&t.kind, ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty())
                });
                if is_bare_target && let Some(canon) = self.local_event_handle(&name.name) {
                    if *nonblocking {
                        self.pending_nba_triggers.push(format!("\x05{canon}"));
                    } else {
                        self.fire_canon_event(&canon);
                    }
                    return;
                }
                if is_bare_target
                    && !self.ref_binding_stack.is_empty()
                    && !self.is_shadowed_by_non_event_local(&name.name)
                    && let Some(canon) = self.ref_bound_event_key(&name.name)
                {
                    if *nonblocking {
                        self.pending_nba_triggers.push(format!("\x05{canon}"));
                    } else {
                        self.fire_canon_event(&canon);
                    }
                    return;
                }
                // §15.5: `-> h.evs[i]` — an element of a class event array.
                if let Some(key) = target
                    .as_deref()
                    .and_then(|t| self.expr_instance_event_elem(t))
                {
                    if *nonblocking {
                        self.pending_nba_instance_triggers.push(key);
                    } else {
                        self.fire_instance_event(key);
                    }
                    return;
                }
                if *nonblocking {
                    // §15.5.2: defer to the NBA region of the current slot.
                    // Resolve a class-field instance key NOW (while `this` is
                    // live); the NBA drain cannot reconstruct it later.
                    if let Some(key) = self.resolve_this_event_field(&name.name) {
                        self.pending_nba_instance_triggers.push(key);
                    } else if let Some(key) =
                        self.static_class_event_trigger_key(&name.name, target.as_deref())
                    {
                        self.pending_nba_instance_triggers.push(key);
                    } else if let Some(key) = target
                        .as_ref()
                        .and_then(|t| self.expr_instance_event_field_general(t))
                    {
                        self.pending_nba_instance_triggers.push(key);
                    } else {
                        let key = target
                            .as_ref()
                            .and_then(|t| self.event_ref_key(t))
                            .unwrap_or_else(|| self.lexical_event_name(&name.name));
                        self.pending_nba_triggers.push(key);
                    }
                    return;
                }
                if let Some(key) = self.resolve_this_event_field(&name.name) {
                    self.fire_instance_event(key);
                    return;
                }
                if let Some(key) =
                    self.static_class_event_trigger_key(&name.name, target.as_deref())
                {
                    self.fire_instance_event(key);
                    return;
                }
                // `-> h.ce` / `-> this.ce`: a class-property event reached
                // through a handle (the `->` parser flattens it to a dotted
                // name).
                if name.name.contains('.') {
                    if let Some(key) = self.resolve_handle_event_field(&name.name) {
                        self.fire_instance_event(key);
                        return;
                    }
                }
                // Receivers the flattened string cannot express — runtime
                // selects (`-> m_events[obj].all_dropped`, the UVM objection
                // drop path, #109) and chained handles — resolve from the
                // carried target EXPRESSION.
                if let Some(key) = target
                    .as_ref()
                    .and_then(|t| self.expr_instance_event_field_general(t))
                {
                    self.fire_instance_event(key);
                    return;
                }
                // An event bound to a `ref` formal fires the CALLER's event.
                // §15.5: the rewritten target retains an event-array select
                // and its instance scope when the flattened name does not.
                if let Some(key) = target.as_ref().and_then(|t| self.event_ref_key(t)) {
                    self.fire_named_event(&key);
                    return;
                }
                if !self.module.events.contains(name.name.as_str()) {
                    if let Some(k) = self.ref_bound_event_key(&name.name) {
                        self.fire_canon_event(&k);
                        return;
                    }
                }
                // §23.4 lexical home: a bare name fired from a cross-scope
                // call targets the callee's own event, not the caller's
                // same-named one.
                let lex = self.lexical_event_name(&name.name);
                self.fire_named_event(&lex);
            }
            StatementKind::Coverpoint { .. } | StatementKind::Cross { .. } => {}
            StatementKind::WaitOrder { .. } => {
                // The synchronous executor cannot suspend; wait_order is
                // handled on the process path (run_process_stmts). Reaching
                // here means the construct sat in a context that never
                // inlines — warn rather than silently drop.
                eprintln!(
                    "[xezim][warning] wait_order reached the non-suspending execution path and was skipped (IEEE 1800-2017 §15.5.3)"
                );
            }
        }
    }

    /// §11.4.14: decompose an NBA to a streaming-pattern LHS
    /// (`{<<slice {a,b,c}} <= v`) into one `(target, value)` leaf per target
    /// so each slice is scheduled as its own deferred NBA. Mirrors the bit
    /// distribution the blocking path performs in `exec_stmt_blocking_assign_body`
    /// but returns leaf pairs instead of writing immediately.
    /// Returns `None` when a target shape is not decomposable here.
    fn stream_nba_leaves(
        &mut self,
        packed_lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<Vec<(crate::ast::expr::Expression, Value)>> {
        let ExprKind::StreamOp(bx) = &packed_lvalue.kind else {
            return None;
        };
        let (left_to_right, slice_size, exprs) =
            (&bx.left_to_right, &bx.slice_size, &bx.exprs);
        if exprs.is_empty() {
            return None;
        }
        // The streamed bits, with per-slice reversal applied for `<<` (the
        // operator is its own inverse), exactly as the blocking path does.
        let rhs_val = self.eval_expr(rvalue);
        let total = rhs_val.width as usize;
        let ordered = if !*left_to_right {
            rhs_val
        } else {
            let slice = self.stream_slice_size_bits(slice_size.as_deref());
            // An unpack `<<` distributes the same slice permutation as the
            // packing direction (`reverse_slices`), even across a short final
            // partial chunk. (A naive "round-trip" design using
            // `inverse_slices` diverges from the reference simulators.)
            if slice > 0 {
                rhs_val.reverse_slices(slice)
            } else {
                rhs_val
            }
        };
        let mut leaves: Vec<(crate::ast::expr::Expression, Value)> = Vec::new();
        let mut msb = total; // bit position just above the MSB
        for (i, e) in exprs.iter().enumerate() {
            let is_last = i == exprs.len() - 1;
            // Unpacked-struct / dynamic-collection targets are not
            // decomposable into flat single-slice leaves here; refuse so the
            // caller falls back (struct NBAs go through their own routines).
            if self.stream_struct_operand(e).is_some()
                || (!is_last && self.dyn_stream_operand(e).is_some())
            {
                return None;
            }
            let w = self.stream_target_width_bits(e) as usize;
            if w == 0 {
                return None;
            }
            let hi = msb.saturating_sub(1);
            let lo = msb.saturating_sub(w);
            let slice_v = if hi >= lo {
                ordered.range_select(hi, lo)
            } else {
                Value::zero(w as u32)
            };
            leaves.push((e.clone(), slice_v));
            let _ = is_last;
            msb = lo;
        }
        if leaves.is_empty() {
            None
        } else {
            Some(leaves)
        }
    }

    /// Post a pre-evaluated scalar/packed value as an NBA after normalizing
    /// the target expression (used by decomposed aggregate/pattern NBAs and
    /// clocking selects).
    pub(in crate::compiler::simulator) fn exec_nba_leaf_direct(
        &mut self,
        lvalue: &Expression,
        val: Value,
        delay_ticks: u64,
    ) {
        let lvalue_vif;
        let lvalue: &Expression = match self
            .vif_rebase_expr(lvalue)
            .or_else(|| self.inst_array_member_canon(lvalue))
        {
            Some(r) => {
                lvalue_vif = r;
                &lvalue_vif
            }
            None => lvalue,
        };
        let packed_lvalue = lvalue;
        let lvalue_norm;
        let lvalue: &Expression = match Self::member_chain_as_flat_ident(lvalue) {
            Some(flat) => {
                lvalue_norm = flat;
                &lvalue_norm
            }
            None => lvalue,
        };
        self.exec_nba_value_assign(lvalue, packed_lvalue, val, Some(delay_ticks), None, false);
    }

    pub(in crate::compiler::simulator) fn exec_nonblocking_assign_parts(
        &mut self,
        stmt: &Statement,
        lvalue: &Expression,
        delay: Option<&Expression>,
        rvalue: &Expression,
        delay_override: Option<u64>,
    ) {
        // §25.8/§25.9: an lvalue whose receiver is a bound virtual
        // interface (`cfg.vif.data`, `d.a.cfg.vif.cb.data`) targets
        // the bound instance. Resolved NOW, while the owner handles
        // and `this` are live: the commit runs later in a context
        // where neither is. §23.6, §7.10.1: `$root.top.a[i][k]`
        // takes its select chain (`name_select_chain`).
        let lvalue_vif;
        let lvalue: &Expression = match self
            .vif_rebase_expr(lvalue)
            .or_else(|| self.inst_array_member_canon(lvalue))
            .or_else(|| self.name_select_chain(lvalue))
        {
            Some(r) => {
                lvalue_vif = r;
                &lvalue_vif
            }
            None => lvalue,
        };
        // §11.4.1: an lvalue index with a side effect
        // (`v[i++ +: 18] <= ...`) is evaluated once. Fold it to the
        // literal it evaluates to now, as the blocking path does, so
        // the target's width and the captured target below read the
        // same index. Before, `i` advanced more than once per
        // assignment and the value landed in the wrong slice. The
        // statement carries on with the folded target, so its
        // statement callbacks fire once.
        let lvalue_folded;
        let lvalue: &Expression = match Self::lvalue_has_incdec_index(lvalue)
            .then(|| self.rewrite_lvalue_index_side_effects(lvalue))
            .flatten()
        {
            Some(f) => {
                lvalue_folded = f;
                &lvalue_folded
            }
            None => lvalue,
        };
        // §14.4: normalize a plain dotted-chain lvalue (`vif.cb.data`
        // inside a method) to the flat Ident the clocking-drive check
        // below expects — the chain shape skipped the check and the
        // drive landed on a phantom name instead of the clocking
        // output net.
        // Keep the member tree for declaration-based packed geometry;
        // the flat spelling below is only needed by clocking drives.
        let packed_lvalue = lvalue;
        let lvalue_norm;
        let lvalue: &Expression = match Self::member_chain_as_flat_ident(lvalue) {
            Some(flat) => {
                lvalue_norm = flat;
                &lvalue_norm
            }
            None => lvalue,
        };
        // §9.4.5 intra-assignment delay on an NBA (`lhs <= #d rhs`,
        // canonicalized to `$__xz_intra_delay(d, rhs)`): the RHS is
        // evaluated now; the update is scheduled d ticks out.
        let mut intra_d: Option<u64> = delay_override;
        // §14.16 `cb.out <= ##N rhs`: strip the cycle marker and keep
        // N; the clocking-drive path below defers by N clock events.
        let mut intra_cycles: Option<u64> = None;
        let rvalue: &Expression = match Self::intra_cycle_marker(rvalue) {
            Some((n_expr, rhs)) => {
                intra_cycles = Some(self.eval_expr(n_expr).to_u64().unwrap_or(0));
                rhs
            }
            None => rvalue,
        };
        let rvalue: &Expression = match Self::intra_delay_marker(rvalue) {
            Some((d_expr, rhs)) => {
                intra_d = Some(self.eval_delay_ticks(d_expr));
                rhs
            }
            None => rvalue,
        };
        let frozen_rhs = self.freeze_array_rhs_selectors(rvalue);
        let rvalue = frozen_rhs.as_ref().unwrap_or(rvalue);
        // §9.4.5 intra-assignment EVENT control on an NBA
        // (`lhs <= [repeat(n)] @(edge sig) rhs`): capture RHS now into
        // `PendingIntraWrite` and park directly without virtual PIDs or AST
        // synthesis.
        if matches!(&rvalue.kind, ExprKind::SystemCall(_))
            && let Some((n, event, rhs)) = self.intra_event_parts(rvalue, stmt.span)
        {
            let frozen_lvalue = self.freeze_lvalue_indices(lvalue);
            let rhs_is_string = self.operand_has_string_type(rhs);
            let captured = self.capture_pending_intra_rhs(packed_lvalue, rhs, rvalue.span);
            let nba_ctx = if n > 0 {
                let this_handle = self.this_stack.last().copied().flatten();
                let class_context = self.class_context_stack.last().cloned().flatten();
                let scope_hint = self.process_scope_hint.get(&self.current_pid).cloned();
                let root_frame = self.nba_root_frame(&frozen_lvalue);
                let local_rename = self.nba_local_rename_for_lvalue(&frozen_lvalue);
                let static_key = self.nba_static_key_for_lvalue(&frozen_lvalue);
                (this_handle.is_some()
                    || class_context.is_some()
                    || scope_hint.is_some()
                    || root_frame.is_some()
                    || local_rename.is_some()
                    || static_key.is_some())
                .then(|| {
                    Box::new(PendingIntraNbaCtx {
                        this_handle,
                        class_context,
                        scope_hint,
                        root_frame,
                        local_rename,
                        static_key,
                    })
                })
            } else {
                None
            };
            let intra = PendingIntraWrite {
                target: frozen_lvalue,
                rhs: captured,
                is_nba: true,
                rhs_is_string,
                remaining_events: n.max(1),
                rearm_event: None,
                nba_ctx,
                span: stmt.span,
            };
            if n == 0 {
                self.exec_pending_intra_write(&intra);
                return;
            }
            let cont = ProcCont::from_pending_intra(intra);
            let null_body = Statement::new(StatementKind::Null, stmt.span);
            if let Err(unparked) = self.park_event_control_cont(
                INTRA_NBA_PID,
                &event,
                n,
                &null_body,
                stmt.span,
                cont,
            ) && let Some(done) = unparked.pending_intra.as_deref()
            {
                self.exec_pending_intra_write(done);
            }
            return;
        }
        // §25.9: a virtual interface is bound in the NBA region to the
        // instance that the right-hand side names now.
        let bound = match self.capture_vif_rhs(lvalue, rvalue) {
            Some(inst) => Some(vec![(lvalue.clone(), inst)]),
            None => self.capture_vif_array(lvalue, rvalue, 1),
        };
        if let Some(bound) = bound {
            let d = intra_d.unwrap_or_else(|| delay.map_or(0, |e| self.eval_delay_ticks(e)));
            for (target, inst) in bound {
                let entry = NbaEntry {
                    value: Value::zero(1),
                    resolved_id: None,
                    slow: Some(Box::new(NbaSlow {
                        specialization: self.current_spec.clone(),
                        elements: None,
                        struct_pattern: None,
                        lhs: Some(self.freeze_lvalue_indices(&target)),
                        static_key: None,
                        static_slice: None,
                        this_handle: self.this_stack.last().copied().flatten(),
                        class_context: self.class_context_stack.last().cloned().flatten(),
                        root_frame: self.nba_root_frame(lvalue),
                        local_rename: self.nba_local_rename_for_lvalue(lvalue),
                        virtual_iface: Some(inst),
                    })),
                };
                self.enqueue_context_nba(entry, d);
            }
            return;
        }
        // §10.9 / §10.4.2: read every value before posting the writes.
        // Use the ordinary NBA path so ordering and lvalue capture match
        // individual assignments.
        if let ExprKind::AssignmentPattern(items) = &lvalue.kind {
            let values = self.resolve_lhs_pattern_rhs_values(rvalue, items.len());
            let d = intra_d.unwrap_or_else(|| delay.map(|e| self.eval_delay_ticks(e)).unwrap_or(0));
            for (item, value) in items.iter().zip(values) {
                if let AssignmentPatternItem::Ordered(target) = item {
                    let folded = Self::lvalue_has_incdec_index(target)
                        .then(|| self.rewrite_lvalue_index_side_effects(target))
                        .flatten();
                    self.exec_nba_leaf_direct(folded.as_ref().unwrap_or(target), value, d);
                }
            }
            return;
        }
        // §7.2.1, §10.4.2: a struct with queue, dynamic or associative
        // members is read whole now and stored whole in the NBA region.
        if intra_cycles.is_none()
            && (self.struct_colls_possible() || !self.module.classes.is_empty())
            && let Some(captured) = self.capture_nba_struct(lvalue, rvalue)
        {
            let d = intra_d.unwrap_or_else(|| delay.map_or(0, |e| self.eval_delay_ticks(e)));
            let entry = NbaEntry {
                value: Value::zero(1),
                resolved_id: None,
                slow: Some(Box::new(NbaSlow {
                    specialization: self.current_spec.clone(),
                    elements: None,
                    struct_pattern: Some(Box::new(captured)),
                    lhs: Some(self.freeze_lvalue_indices(lvalue)),
                    static_key: None,
                    static_slice: None,
                    this_handle: self.this_stack.last().copied().flatten(),
                    class_context: self.class_context_stack.last().cloned().flatten(),
                    root_frame: self.nba_root_frame(lvalue),
                    local_rename: self.nba_local_rename_for_lvalue(lvalue),
                    virtual_iface: None,
                })),
            };
            self.enqueue_context_nba(entry, d);
            return;
        }
        // §10.10 / §10.4.2: capture all array operands now; replace
        // the collection only when this entry reaches the NBA region.
        if let Some(elements) = self.capture_array_rhs(lvalue, rvalue) {
            let d = intra_d.unwrap_or_else(|| {
                delay
                    .as_ref()
                    .map(|e| self.eval_delay_ticks(e))
                    .unwrap_or(0)
            });
            // Fixed storage shares NBA ordering with element writes.
            // Put its captured leaves through the ordinary scheduler
            // so a later `a[i] <= v` overrides this whole-array store.
            if let Some(dst) = self.array_operand_name(lvalue)
                && !self.has_dynamic_array(&dst)
                && !self.has_queue_var(&dst)
                && let Some((targets, _)) = self.stream_elem_order(&dst)
            {
                for (target, value) in targets.into_iter().zip(elements) {
                    let lhs = Self::append_leaf_path(lvalue, &target[dst.len()..]);
                    self.exec_nba_leaf_direct(&lhs, value, d);
                }
                return;
            }
            let frozen = self.freeze_lvalue_indices(lvalue);
            let root_frame = self.nba_root_frame(lvalue);
            let local_rename = self.nba_local_rename_for_lvalue(lvalue);
            self.enqueue_context_nba(
                NbaEntry {
                    value: Value::zero(1),
                    resolved_id: None,
                    slow: Some(Box::new(NbaSlow {
                        specialization: self.current_spec.clone(),
                        elements: Some(elements),
                        struct_pattern: None,
                        lhs: Some(frozen),
                        static_key: None,
                        static_slice: None,
                        this_handle: self.this_stack.last().copied().flatten(),
                        class_context: self.class_context_stack.last().cloned().flatten(),
                        root_frame,
                        local_rename,
                        virtual_iface: None,
                    })),
                },
                d,
            );
            return;
        }
        // §10.8, §10.9: a pattern driven onto a packed target takes
        // the target's declared type.
        let packed_pattern = self.eval_pattern_for_lvalue(packed_lvalue, rvalue);
        let rvalue = self.unpacked_pattern(rvalue);
        // §10.9.2/§10.10: a pattern written to an aggregate whose
        // leaves are separate signals (unpacked struct, unpacked array
        // of them, associative array) is spread member-wise.
        if let ExprKind::AssignmentPattern(items) = &rvalue.kind {
            if packed_pattern.is_none() {
                // Fixed arrays and records use stable leaf storage. Runtime-sized
                // collections retain their own size/default update path.
                let mut root = lvalue;
                loop {
                    match &root.kind {
                        ExprKind::Index { expr, .. } => root = expr,
                        ExprKind::MemberAccess(__z) => root = &__z.expr,
                        _ => break,
                    }
                }
                let capture = if let ExprKind::Ident(h) = &root.kind {
                    let name = self.resolve_hier_name(h);
                    !self.has_dynamic_array(name.as_ref())
                        && !self.has_queue_var(name.as_ref())
                        && !self.is_associative_array(name.as_ref())
                } else {
                    true
                };
                let previous_capture =
                    std::mem::replace(&mut self.pattern_nba_leaves, capture.then(Vec::new));
                let spread = if matches!(&lvalue.kind, ExprKind::Ident(_)) {
                    self.pattern_aggregate_names(lvalue)
                        .into_iter()
                        .any(|n| self.assign_pattern_aggregate(&n, items))
                } else {
                    self.assign_pattern_element(lvalue, rvalue)
                        || match self.flat_member_name(lvalue) {
                            Some(flat) => self.assign_pattern_flat(&flat, items),
                            None => false,
                        }
                };
                let leaves = self.pattern_nba_leaves.take().unwrap_or_default();
                self.pattern_nba_leaves = previous_capture;
                if spread {
                    // §10.4.2, §9.4.5: evaluate every item now, then
                    // route the captured leaves through normal NBA scheduling.
                    let d = intra_d.unwrap_or_else(|| {
                        delay
                            .as_ref()
                            .map(|e| self.eval_delay_ticks(e))
                            .unwrap_or(0)
                    });
                    for (name, value) in leaves {
                        let split = name.find(['.', '[']).unwrap_or(name.len());
                        let base = Self::flat_name_ident(name[..split].to_string(), stmt.span);
                        let target = Self::append_leaf_path(&base, &name[split..]);
                        self.exec_nba_leaf_direct(&target, value, d);
                    }
                    return;
                }
            }
        }
        // §10.4.2: a whole UNPACKED struct has no storage of its own —
        // its member leaves are the storage — so it is updated as one
        // nonblocking assignment per leaf, every source leaf read now.
        if let Some(leaf_nbas) = self
            .unpacked_array_nba_leaves(lvalue, rvalue)
            .or_else(|| self.unpacked_row_nba_leaves(lvalue, rvalue))
            .or_else(|| self.unpacked_struct_nba_leaves(lvalue, rvalue))
        {
            let d = match intra_d {
                Some(d) => d,
                None => delay
                    .as_ref()
                    .map(|de| self.eval_delay_ticks(de))
                    .unwrap_or(0),
            };
            for (leaf_lvalue, v) in leaf_nbas {
                self.exec_nba_leaf_direct(&leaf_lvalue, v, d);
            }
            return;
        }
        // §11.4.14: an NBA whose LHS is a streaming pattern (`{>>{a,b,c}}
        // <= v`, `{<<byte{result}} <= v`) distributes the streamed bits MSB-
        // first over its targets, exactly as the blocking path does, but
        // each target receives its slice as its OWN deferred update. The
        // generic target write below cannot unpack a StreamOp lvalue, so it
        // would silently drop the whole assignment; decompose it instead.
        if matches!(&lvalue.kind, ExprKind::StreamOp(_)) {
            let d = match intra_d {
                Some(d) => d,
                None => delay
                    .as_ref()
                    .map(|de| self.eval_delay_ticks(de))
                    .unwrap_or(0),
            };
            if let Some(leaves) = self.stream_nba_leaves(packed_lvalue, rvalue) {
                for (leaf_lvalue, v) in leaves {
                    self.exec_nba_leaf_direct(&leaf_lvalue, v, d);
                }
                return;
            }
        }
        // §10.4.2, §7.6: a subarray or slice of a multidimensional
        // array (a design variable's, a class property's) that the
        // element-wise paths above do not pair with the target
        // (`q <= src[1]` into a one-dimensional array) is read element
        // by element now and stored as the pattern of those values.
        // It was read as one scalar, so every element received 0.
        // Only a design with multidimensional storage has one.
        if packed_pattern.is_none()
            && intra_cycles.is_none()
            && self.has_any_arrays_2d_or_nd()
            && let Some((pattern, release)) = self.unpacked_array_snapshot(rvalue, rvalue.span)
        {
            let d = intra_d.unwrap_or_else(|| {
                delay
                    .as_ref()
                    .map(|e| self.eval_delay_ticks(e))
                    .unwrap_or(0)
            });
            self.exec_nonblocking_assign_parts(stmt, packed_lvalue, None, &pattern, Some(d));
            if let Some(release) = release {
                self.exec_statement(&release);
            }
            return;
        }
        let val = match (packed_pattern, &rvalue.kind) {
            (Some(v), _) => v,
            (None, ExprKind::AssignmentPattern(_)) => self.eval_expr(rvalue),
            (None, _) => self.eval_target_rhs(packed_lvalue, rvalue),
        };
        let rhs_is_string = self.operand_has_string_type(rvalue);
        let d = match intra_d {
            Some(d) => d,
            None => delay
                .as_ref()
                .map(|de| self.eval_delay_ticks(de))
                .unwrap_or(0),
        };
        self.exec_nba_value_assign(
            lvalue,
            packed_lvalue,
            val,
            Some(d),
            intra_cycles,
            rhs_is_string,
        );
    }

    pub(in crate::compiler::simulator) fn exec_nba_value_assign(
        &mut self,
        lvalue: &Expression,
        packed_lvalue: &Expression,
        val: Value,
        intra_d: Option<u64>,
        intra_cycles: Option<u64>,
        rhs_is_string: bool,
    ) {
        let string_target = !val.is_real && self.lvalue_is_string_target(packed_lvalue);
        let val = if string_target && !rhs_is_string {
            val.sv_string_strip_nul()
        } else {
            val
        };
        let val = self.fill_into_real_target(lvalue, val);
        // LRM §14.4: clocking-block output drive
        // `cb.<out_sig> <= val`. Defer to the cb's next clock
        // edge (output skew) instead of driving now.
        let mut cb_sels: Vec<&Expression> = Vec::new();
        let mut cb_base = lvalue;
        loop {
            match &cb_base.kind {
                ExprKind::Index { expr, .. } => {
                    cb_sels.push(cb_base);
                    cb_base = expr;
                }
                ExprKind::RangeSelect(__z) => {
                    cb_sels.push(cb_base);
                    cb_base = &__z.expr;
                }
                _ => break,
            }
        }
        let cb_base_flat;
        if let Some(chain) = self.clocking_member_chain(cb_base) {
            cb_base_flat = Expression::new(ExprKind::Ident(Box::new(chain)), cb_base.span);
            cb_base = &cb_base_flat;
        } else if let Some(f) = Self::member_chain_as_flat_ident(cb_base)
            .or_else(|| self.clocking_indexed_term_as_ident(cb_base))
        {
            cb_base_flat = f;
            cb_base = &cb_base_flat;
        }
        if let ExprKind::Ident(hier) = &cb_base.kind
            && hier.path.len() >= 2
        {
            let n = hier.path.len();
            let segs: Vec<&str> = hier
                .path
                .iter()
                .map(|s| s.name.name.as_str())
                .collect();
            // §14.16: a path can continue into members of the clockvar.
            let (cb, sig_at) = self
                .resolve_clocking_key(&segs[..n - 1])
                .map(|cb| (cb, n - 1))
                .or_else(|| self.clocking_member_split(&segs))
                .unwrap_or_else(|| (segs[..n - 1].join("."), n - 1));
            let members = &hier.path[sig_at + 1..];
            let raw_sig = segs[sig_at];
            let sig: &str = self
                .clocking_sig_alias
                .get(&cb)
                .and_then(|m| m.get(raw_sig))
                .map(|s| s.as_str())
                .unwrap_or(raw_sig);
            if let Some((_, sigs)) = self.clocking_meta.get(&cb) {
                let inouts = self.clocking_inouts.get(&cb);
                let out_net = sigs.iter().find(|(n, is_in)| {
                    (!*is_in || inouts.is_some_and(|s| s.contains(n)))
                        && (n == sig || n.rsplit('.').next() == Some(sig))
                });
                if let Some((net, _)) = out_net {
                    let net = net.clone();
                    let stage = self
                        .clocking_output_stages
                        .get(&(cb.to_string(), net.clone()))
                        .cloned();
                    let drive_net = stage.clone().unwrap_or_else(|| net.clone());
                    let last_sels = &hier.path[n - 1].selects;
                    let bound_sel = self
                        .clocking_sig_bound_sel
                        .get(&cb)
                        .and_then(|m| m.get(raw_sig))
                        .filter(|_| last_sels.is_empty() || !members.is_empty())
                        .cloned();
                    let net_ident = |selects| {
                        Expression::new(
                            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                                root: None,
                                module_scoped: false,
                                path: vec![crate::ast::expr::HierPathSegment {
                                    name: crate::ast::Identifier {
                                        name: drive_net.clone(),
                                        span: lvalue.span,
                                    },
                                    selects,
                                    scoped: false,
                                }],
                                span: lvalue.span,
                                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                cached_resolved_name: crate::ast::cache::NameCache::new(),
                                bound: crate::ast::binding::Bound::UNSET,
                            })),
                            lvalue.span,
                        )
                    };
                    let base = if !members.is_empty() {
                        let mut target = bound_sel.unwrap_or_else(|| net_ident(Vec::new()));
                        for (depth, seg) in hier.path[sig_at..].iter().enumerate() {
                            if depth != 0 {
                                target = Expression::new(
                                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                                        expr: Box::new(target),
                                        member: seg.name.clone(),
                                        scoped: false,
                                    })),
                                    lvalue.span,
                                );
                            }
                            for index in &seg.selects {
                                target = Expression::new(
                                    ExprKind::Index {
                                        expr: Box::new(target),
                                        index: Box::new(index.clone()),
                                    },
                                    lvalue.span,
                                );
                            }
                        }
                        Some(target)
                    } else if let Some(bound) = bound_sel {
                        Some(bound)
                    } else if cb_sels.is_empty() && last_sels.is_empty() {
                        None
                    } else {
                        Some(net_ident(last_sels.clone()))
                    };
                    let target = base.map(|mut t| {
                        for layer in cb_sels.iter().rev() {
                            let mut l = (*layer).clone();
                            match &mut l.kind {
                                ExprKind::Index { expr, .. } => *expr = Box::new(t),
                                ExprKind::RangeSelect(__z) => *__z.expr = t,
                                _ => {}
                            }
                            t = l;
                        }
                        self.freeze_lvalue_indices(&t)
                    });
                    if let Some(n) = intra_cycles
                        && n > 0
                    {
                        self.clocking_cycle_pending.entry(cb).or_default().push((
                            n,
                            raw_sig.to_string(),
                            drive_net.clone(),
                            val,
                            target,
                        ));
                        return;
                    }
                    let skew = self.clocking_drive_skew(&cb, raw_sig);
                    if self.clocking_last_edge.get(&cb).copied() == Some(self.time) {
                        if let Some((edge, d)) = self.clocking_drive_edge(&cb, raw_sig) {
                            self.clocking_edge_out_pending
                                .entry(cb)
                                .or_default()
                                .push((drive_net.clone(), val, edge, d, target));
                            return;
                        }
                        if let Some(t) = &target {
                            self.drive_clocking_select(t, val, skew);
                            return;
                        }
                        if let Some(&id) = self.signal_name_to_id.get(drive_net.as_str()) {
                            self.schedule_clocking_update(id, &val, skew);
                            return;
                        }
                    }
                    self.clocking_output_pending.entry(cb).or_default().push((
                        raw_sig.to_string(),
                        drive_net,
                        val,
                        target,
                    ));
                    return;
                }
            }
        }
        // SV-2023: NBA to a ref formal redirects to the caller's actual lvalue.
        let written = lvalue;
        let lvalue_owned;
        let lvalue: &Expression = if let ExprKind::Ident(hier) = &lvalue.kind {
            if hier.path.len() == 1 && hier.path[0].selects.is_empty() {
                let formal = &hier.path[0].name.name;
                if let Some(actual) = self
                    .ref_binding_stack
                    .last()
                    .and_then(|m| m.get(formal))
                    .cloned()
                {
                    lvalue_owned = actual;
                    &lvalue_owned
                } else {
                    lvalue
                }
            } else {
                lvalue
            }
        } else {
            lvalue
        };
        let rebound = !std::ptr::eq(lvalue, written);
        let mut w = self.infer_lhs_width(lvalue);
        if w == crate::compiler::simulator::string_members::STRING_CELL_WIDTH
            && val.width > w
            && !val.is_real
            && self.lvalue_member_is_string(lvalue)
        {
            w = val.width;
        } else if string_target || self.nba_member_text_kept(packed_lvalue, w, &val) {
            // §6.16: the target's present text does not bound the new one.
            w = val.width;
        }
        let d = intra_d.unwrap_or(0);
        if let Some(key) = self.nba_static_key_for_lvalue(lvalue) {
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
                        root_frame: self.nba_root_frame(lvalue),
                        local_rename: None,
                        virtual_iface: None,
                    })),
                },
                d,
            );
            return;
        }
        if !rebound && self.try_schedule_static_packed_nba(packed_lvalue, &val, d) {
            return;
        }
        if d == 0 {
            let id_opt = self.resolve_nba_target(lvalue);
            if let Some(id) = id_opt
                && self.nba_behind_queued_partial(id)
            {
                self.queue_slow_nba(NbaEntry {
                    value: val.resize_for_assign(w),
                    resolved_id: Some(id),
                    slow: None,
                });
            } else if let Some(id) = id_opt {
                self.nba_fast_index.insert(id, self.nba_fast.len());
                self.nba_fast.push(NbaFast {
                    block_index: 0,
                    signal_id: id,
                    value: val.resize_for_assign(w),
                    mask: None,
                });
            } else if self.try_schedule_packed_index_nba(lvalue, &val) {
            } else if matches!(&lvalue.kind, ExprKind::Ident(h)
                if h.path.len() == 1
                    && self.local_stack.last().is_some_and(|m| m.contains_key(&h.path[0].name.name)))
            {
                self.assign_value(lvalue, &val.resize_for_assign(w));
            } else {
                let frozen = self.freeze_lvalue_indices(lvalue);
                let qval = if self.nba_target_is_assoc_elem(lvalue) {
                    val.clone()
                } else {
                    val.resize_for_assign(w)
                };
                let static_key = self.nba_static_key_for_lvalue(lvalue);
                let this_handle = self.this_stack.last().copied().flatten();
                let class_context = self.class_context_stack.last().cloned().flatten();
                self.queue_slow_nba(NbaEntry {
                    value: qval,
                    resolved_id: None,
                    slow: Some(Box::new(NbaSlow {
                        specialization: self.current_spec.clone(),
                        elements: None,
                        struct_pattern: None,
                        lhs: Some(frozen),
                        static_key,
                        static_slice: None,
                        this_handle,
                        class_context,
                        root_frame: self.nba_root_frame(lvalue),
                        local_rename: self.nba_local_rename_for_lvalue(lvalue),
                        virtual_iface: None,
                    })),
                });
            }
        } else if let Some(id) = self.resolve_nba_target(lvalue)
            && !is_packed_id(id)
        {
            let v = self.fit_value_to_signal(id, &val);
            let seq = self.nba_seq_counter;
            self.nba_seq_counter += 1;
            self.delayed_nba_map.insert(
                (self.time + d, seq),
                DelayedNba::Whole { id, val: v },
            );
        } else {
            let frozen = self.freeze_lvalue_indices(lvalue);
            let qval = if self.nba_target_is_assoc_elem(lvalue) {
                val.clone()
            } else {
                val.resize_for_assign(w)
            };
            let static_key = self.nba_static_key_for_lvalue(lvalue);
            let this_handle = self.this_stack.last().copied().flatten();
            let class_context = self.class_context_stack.last().cloned().flatten();
            self.enqueue_context_nba(
                NbaEntry {
                    value: qval,
                    resolved_id: None,
                    slow: Some(Box::new(NbaSlow {
                        specialization: self.current_spec.clone(),
                        elements: None,
                        struct_pattern: None,
                        lhs: Some(frozen),
                        static_key,
                        static_slice: None,
                        this_handle,
                        class_context,
                        root_frame: self.nba_root_frame(lvalue),
                        local_rename: self.nba_local_rename_for_lvalue(lvalue),
                        virtual_iface: None,
                    })),
                },
                d,
            );
        }
    }
}

/// §12.7: a `for`, `while`, `do-while` or `forever` loop runs until its
/// condition ends (for `forever`, until a `break` or the end of the
/// simulation), however many passes that takes. `XEZIM_LOOP_LIMIT=<n>` opts
/// into a guard against a zero-delay loop that never ends; without it there
/// is no limit (the default is effectively unlimited, `u64::MAX`), and an
/// explicit `XEZIM_LOOP_LIMIT=0` likewise disables the guard. Ctrl-C still
/// stops a loop that never ends.
fn procedural_loop_limit() -> u64 {
    static LOOP_LIMIT_ENV: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *LOOP_LIMIT_ENV.get_or_init(|| {
        // Unset, unparseable, and an explicit 0 all mean "guard off" (no
        // limit); any other value is the pass cap.
        match std::env::var("XEZIM_LOOP_LIMIT")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
        {
            None | Some(0) => u64::MAX,
            Some(n) => n,
        }
    })
}

impl Simulator {
    /// The `XEZIM_LOOP_LIMIT` guard tripped. Cutting the loop short and
    /// running on would leave whatever state the unfinished loop had made,
    /// so end the run with an error that names the loop, as a timing-free
    /// `forever` that never yields (and never advances the simulation)
    /// does.
    #[cold]
    #[inline(never)]
    fn report_loop_limit(&mut self, kind: &str, stmt: &Statement, limit: u64) {
        let at = self
            .span_file_line_in(stmt.span, None)
            .map(|loc| format!(" at {loc}"))
            .unwrap_or_default();
        eprintln!(
            "[xezim][error] a `{kind}` loop{at} was still running after XEZIM_LOOP_LIMIT={limit} passes at time {}; stopping the simulation.",
            self.time
        );
        eprintln!(
            "               Unset XEZIM_LOOP_LIMIT, set it to 0, or raise it, to let the loop run to its end (§12.7)."
        );
        self.abort_run();
    }

    /// §12.4.2: share each condition evaluation between selection and
    /// diagnostics. Only unique/unique0 need to look past a successful arm.
    pub(crate) fn select_qualified_if<'a>(
        &mut self,
        unique_priority: Option<&UniquePriority>,
        condition: &'a Expression,
        then_stmt: &'a Statement,
        else_stmt: Option<&'a Statement>,
        span: crate::ast::Span,
    ) -> Option<&'a Statement> {
        let mut true_count = 0usize;
        let mut selected = None;
        let (mut cond, mut arm, mut tail) = (condition, then_stmt, else_stmt);
        loop {
            if self.eval_expr(cond).is_true() {
                true_count += 1;
                selected.get_or_insert(arm);
                if matches!(unique_priority, Some(UniquePriority::Priority)) {
                    return selected;
                }
            }
            let Some(Statement {
                kind: StatementKind::If {
                    unique_priority: None, condition: next, then_stmt, else_stmt,
                }, ..
            }) = tail else { break };
            // Let the regular statement handler install any pattern bindings.
            if Self::cond_uses_pattern_match(next) {
                break;
            }
            cond = next;
            arm = then_stmt;
            tail = else_stmt.as_deref();
        }
        let has_final_else = tail.is_some();
        // Only unique/unique0 flag overlapping conditions; a priority-if may
        // overlap (first true wins).
        if true_count > 1
            && !matches!(unique_priority, Some(UniquePriority::Priority))
        {
            let qual = match unique_priority {
                Some(UniquePriority::Unique) => "unique",
                Some(UniquePriority::Unique0) => "unique0",
                Some(UniquePriority::Priority) => "priority",
                None => "",
            };
            let atype = match unique_priority {
                Some(UniquePriority::Unique) => 32,
                Some(UniquePriority::Unique0) => 64,
                Some(UniquePriority::Priority) => 128,
                None => 0,
            };
            self.queue_unique_violation(span, format!(
                "Warning: {qual} if statement: multiple conditions are true ({qual} \
                 violation)",
                qual = qual
            ), atype);
        } else if true_count == 0
            && !has_final_else
            && matches!(
                unique_priority,
                Some(UniquePriority::Unique) | Some(UniquePriority::Priority)
            )
        {
            let qual = match unique_priority {
                Some(UniquePriority::Unique) => "unique",
                Some(UniquePriority::Unique0) => "unique0",
                Some(UniquePriority::Priority) => "priority",
                None => "",
            };
            let atype = match unique_priority {
                Some(UniquePriority::Unique) => 32,
                Some(UniquePriority::Unique0) => 64,
                Some(UniquePriority::Priority) => 128,
                None => 0,
            };
            self.queue_unique_violation(span, format!(
                "Warning: {qual} if statement: no condition matches ({qual} violation)",
                qual = qual
            ), atype);
        }
        selected.or(tail)
    }

    /// Restore `module.typedefs` / `module.typedef_types` entries modified by
    /// block-local `typedef` statements back to `mark`.
    pub(in crate::compiler::simulator) fn restore_local_typedefs(&mut self, mark: usize) {
        while self.local_typedef_undo.len() > mark {
            let (name, prev_w, prev_dt) = self.local_typedef_undo.pop().unwrap();
            match prev_w {
                Some(w) => {
                    self.module.typedefs.insert(name.clone(), w);
                }
                None => {
                    self.module.typedefs.remove(&name);
                }
            }
            match prev_dt {
                Some(dt) => {
                    self.module.typedef_types.insert(name, dt);
                }
                None => {
                    self.module.typedef_types.remove(&name);
                }
            }
        }
        self.type_tables_gen += 1;
        self.typedef_layouts_by_width = None;
    }

    /// Resolve a class type-parameter binding `concrete` (plus any extra
    /// packed `dimensions` on the `typedef T t;` declarator) to `(width, DataType)`.
    fn resolve_bound_typedef_type(
        &self,
        concrete: &str,
        dimensions: &[crate::ast::types::PackedDimension],
    ) -> (u32, DataType) {
        use crate::ast::Span;
        use crate::ast::expr::{NumberBase, NumberLiteral};
        use crate::ast::types::{IntegerAtomType, IntegerVectorType, PackedDimension, RealType, Signing, SimpleType};
        let s = concrete.trim();
        let dim_mult = || -> u32 {
            let mut m: u64 = 1;
            for d in dimensions {
                if let PackedDimension::Range { left, right, .. } = d
                    && let (Some(l), Some(r)) = (
                        super::elaborate::const_eval_i64_with_params(left, None),
                        super::elaborate::const_eval_i64_with_params(right, None),
                    )
                {
                    m = m.saturating_mul(l.abs_diff(r) + 1);
                }
            }
            u32::try_from(m).unwrap_or(1)
        };
        let (base_w, base_dt) = match s {
            "real" | "realtime" => (
                64,
                DataType::Real {
                    kind: RealType::Real,
                    span: Span::dummy(),
                },
            ),
            "shortreal" => (
                32,
                DataType::Real {
                    kind: RealType::ShortReal,
                    span: Span::dummy(),
                },
            ),
            "string" => (
                0,
                DataType::Simple {
                    kind: SimpleType::String,
                    span: Span::dummy(),
                },
            ),
            _ if atom_type_keyword_width(s).is_some() => {
                let w = atom_type_keyword_width(s).unwrap_or(32);
                let mut parts = s.split_whitespace();
                let kw = parts.next().unwrap_or("");
                let signing = match parts.next() {
                    Some("signed") => Some(Signing::Signed),
                    Some("unsigned") => Some(Signing::Unsigned),
                    _ => None,
                };
                let kind = match kw {
                    "byte" => IntegerAtomType::Byte,
                    "shortint" => IntegerAtomType::ShortInt,
                    "int" => IntegerAtomType::Int,
                    "longint" => IntegerAtomType::LongInt,
                    "integer" => IntegerAtomType::Integer,
                    "time" => IntegerAtomType::Time,
                    _ => IntegerAtomType::Int,
                };
                (
                    w,
                    DataType::IntegerAtom {
                        kind,
                        signing,
                        span: Span::dummy(),
                    },
                )
            }
            _ => {
                let vec_dt = ["bit", "logic", "reg"].into_iter().find_map(|kw| {
                    let rest = s.strip_prefix(kw)?;
                    if rest.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                        return None;
                    }
                    let kind = match kw {
                        "bit" => IntegerVectorType::Bit,
                        "logic" => IntegerVectorType::Logic,
                        _ => IntegerVectorType::Reg,
                    };
                    let rest = rest.trim_start();
                    let (signing, mut rest) = if let Some(r) = rest.strip_prefix("signed") {
                        (Some(Signing::Signed), r.trim_start())
                    } else if let Some(r) = rest.strip_prefix("unsigned") {
                        (Some(Signing::Unsigned), r.trim_start())
                    } else {
                        (None, rest)
                    };
                    let mut vec_dims = Vec::new();
                    let mut total: u64 = 1;
                    while let Some(body) = rest.strip_prefix('[') {
                        let close = body.find(']')?;
                        let (l, r) = body[..close].split_once(':')?;
                        let lv: i64 = l.trim().parse().ok()?;
                        let rv: i64 = r.trim().parse().ok()?;
                        total = total.saturating_mul(lv.abs_diff(rv) + 1);
                        let num = |v: i64| {
                            Box::new(Expression::new(
                                ExprKind::Number(Box::new(NumberLiteral::Integer {
                                    size: None,
                                    base: NumberBase::Decimal,
                                    value: v.unsigned_abs().to_string(),
                                    signed: v < 0,
                                    cached_val: Default::default(),
                                })),
                                Span::dummy(),
                            ))
                        };
                        vec_dims.push(PackedDimension::Range {
                            left: num(lv),
                            right: num(rv),
                            span: Span::dummy(),
                        });
                        rest = body[close + 1..].trim_start();
                    }
                    if !rest.is_empty() {
                        return None;
                    }
                    let w = u32::try_from(total).unwrap_or(1);
                    Some((
                        w,
                        DataType::IntegerVector {
                            kind,
                            signing,
                            dimensions: vec_dims,
                            span: Span::dummy(),
                        },
                    ))
                });
                if let Some((w, dt)) = vec_dt {
                    (w, dt)
                } else if let Some(dt) = self.module.typedef_types.get(s) {
                    let w = self
                        .module
                        .typedefs
                        .get(s)
                        .copied()
                        .or_else(|| self.concrete_type_width(s))
                        .unwrap_or(32);
                    (w, dt.clone())
                } else {
                    let w = self.concrete_type_width(s).unwrap_or(32);
                    (
                        w,
                        DataType::TypeReference {
                            name: Box::new(crate::ast::types::TypeName {
                                scopes: Vec::new(),
                                name: crate::ast::Identifier {
                                    name: s.to_string(),
                                    span: Span::dummy(),
                                },
                                span: Span::dummy(),
                                bound: Default::default(),
                            }),
                            dimensions: Vec::new(),
                            type_args: Vec::new(),
                            span: Span::dummy(),
                        },
                    )
                }
            }
        };
        if dimensions.is_empty() {
            (base_w, base_dt)
        } else {
            let mut dt = base_dt;
            match &mut dt {
                DataType::IntegerVector { dimensions: d, .. }
                | DataType::TypeReference { dimensions: d, .. } => {
                    d.splice(0..0, dimensions.iter().cloned());
                }
                _ => {}
            }
            (base_w.saturating_mul(dim_mult()), dt)
        }
    }
}
