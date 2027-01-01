//! Running scheduled processes and deferred comb blocks.

use super::*;

impl Simulator {
    /// The system task a statement fallback runs, looking through the named
    /// one-statement blocks that re-create its `%m` scope (§21.2.1.7: a
    /// severity task or `%m` lifted out of an inlined function or a named
    /// block is wrapped in those names). `None` for any other statement.
    pub(in crate::compiler::simulator) fn fallback_system_task(stmt: &Statement) -> Option<&str> {
        match &stmt.kind {
            StatementKind::Expr(e) => match &e.kind {
                ExprKind::SystemCall(bx_system_call) => { let name = &bx_system_call.name; Some(name.as_str()) },
                // `void'($value$plusargs(...))` parses with a Paren around
                // the call; the wrapper is semantically transparent, and the
                // fallback runs the same statement the AST path would.
                ExprKind::Paren(inner) => match &inner.kind {
                    ExprKind::SystemCall(bx_system_call1) => { let name = &bx_system_call1.name; Some(name.as_str()) },
                    _ => None,
                },
                _ => None,
            },
            StatementKind::SeqBlock {
                name: Some(_),
                stmts,
            } if stmts.len() == 1 => Self::fallback_system_task(&stmts[0]),
            _ => None,
        }
    }

    /// §21.3.1: `fd = $fopen(...)`, a blocking assignment of a file-open
    /// call to a plain name. It neither waits nor reads the process's
    /// frame, so a process FSM runs it as a statement fallback, as it runs
    /// a system task.
    pub(in crate::compiler::simulator) fn fallback_opens_file(stmt: &Statement) -> bool {
        matches!(&stmt.kind, StatementKind::BlockingAssign { lvalue, rvalue }
            if matches!(&lvalue.kind, ExprKind::Ident(_))
                && matches!(&rvalue.kind, ExprKind::SystemCall(c) if c.name == "$fopen"))
    }

    /// Remember that a procedural comb entry ran while a process was mid-flight,
    /// together with the outputs it produced. §4.5 puts such a block in the
    /// ACTIVE region — it should observe the process's FINAL state, not an
    /// intermediate one. xezim settles inline after every blocking assign (a
    /// deep, load-bearing behaviour: nets and primitives must propagate right
    /// away), so instead of reordering anything we simply detect the one case
    /// that inline evaluation gets wrong — the process later overwrote what the
    /// block computed — and re-run the block once the process suspends.
    /// Signal ids a compiled process body can write (sorted, deduped), or
    /// None when it holds array stores or AST fallbacks whose targets are
    /// not visible here. NBA targets are included: a superset only keeps a
    /// snapshot that was not needed.
    pub(in crate::compiler::simulator) fn compiled_block_write_ids(
        cb: &super::bytecode::CompiledBlock,
    ) -> Option<Vec<u32>> {
        use super::bytecode::Insn;
        let mut v: Vec<u32> = Vec::new();
        for i in &cb.instructions {
            match i {
                Insn::BlockingAssign(id, ..) => v.push(*id as u32), Insn::BlockingAssignString(id, _) => v.push(*id as u32), Insn::BlockingAssignRange(b_blocking_assign_range) => { let (id, _, _, _) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg); v.push(*id as u32) }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (id, _, _, _) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); v.push(*id as u32) }, Insn::BlockingAssignBitDyn(id, ..) => v.push(*id as u32), Insn::NbaAssign(id, ..) => v.push(*id as u32), Insn::NbaAssignConst(b_nba_assign_const) => { let (id, _, _) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width); v.push(*id as u32) }, Insn::NbaAssignRange(b_nba_assign_range) => { let (id, _, _, _) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); v.push(*id as u32) }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (id, _, _, _) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); v.push(*id as u32) }, Insn::NbaAssignBitDyn(id, ..) => v.push(*id as u32), Insn::NbaAssignArrayRead(b_nba_assign_array_read) => { let (id, _, _, _) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width); v.push(*id as u32) },
                Insn::StmtFallback(payload) => {
                    // Output-only system tasks (the fallbacks the FSM gate
                    // admits) write no signal; anything else is opaque.
                    let out_only = match Self::fallback_system_task(&payload.0) {
                        Some(name) => matches!(
                            name,
                            "$display"
                                | "$displayb"
                                | "$displayh"
                                | "$displayo"
                                | "$write"
                                | "$writeb"
                                | "$writeh"
                                | "$writeo"
                                | "$strobe"
                                | "$monitor"
                                | "$fdisplay"
                                | "$fwrite"
                                | "$fstrobe"
                                | "$finish"
                                | "$stop"
                                | "$info"
                                | "$warning"
                                | "$error"
                                | "$fatal"
                        ),
                        None => false,
                    };
                    if !out_only {
                        return None;
                    }
                }
                Insn::NbaAssignDelayedReg(d) => v.push(d.signal_id),
                Insn::NbaAssignArray(..)
                | Insn::BlockingAssignArray(..)
                | Insn::NbaAssignArrayRange(..)
                | Insn::BlockingAssignArrayRange(..) => return None,
                // A delegated function or queue pop runs on the interpreter and
                // may mutate runtime state outside fixed signal ids.
                Insn::CallFreeFunction(..) | Insn::QueuePop(..) | Insn::StoreDynElem(..) => {
                    return None;
                }
                _ => {}
            }
        }
        v.sort_unstable();
        v.dedup();
        Some(v)
    }

    pub(in crate::compiler::simulator) fn note_comb_ran_in_process(
        &mut self,
        eidx: usize,
        entry: &CombEntry,
    ) {
        if entry.cold.write_signal_ids.is_empty() {
            return;
        }
        // A process can only clobber what it writes: an FSM with a known
        // write set that misses every output of this entry needs no snapshot.
        if let Some(w) = &self.cur_fsm_writes {
            let key = w.as_ptr() as usize;
            if self.fsm_clobber_cache.len() <= eidx {
                self.fsm_clobber_cache.resize(eidx + 1, (0, true));
            }
            let can_clobber = if self.fsm_clobber_cache[eidx].0 == key {
                self.fsm_clobber_cache[eidx].1
            } else {
                let v = entry
                    .cold
                    .write_signal_ids
                    .iter()
                    .any(|id| w.binary_search(&(*id as u32)).is_ok());
                self.fsm_clobber_cache[eidx] = (key, v);
                v
            };
            if !can_clobber {
                return;
            }
        }
        // Last write wins: a block that runs several times in one process only
        // needs its most recent output compared. The snapshot vector is a
        // pooled one — a fresh allocation per comb entry per process run
        // was 2% of a small clocked testbench.
        let slot = match self.deferred_comb.iter().position(|(e, _)| *e == eidx) {
            Some(i) => i,
            None => {
                let v = self.deferred_comb_pool.pop().unwrap_or_default();
                self.deferred_comb.push((eidx, v));
                self.deferred_comb.len() - 1
            }
        };
        let snap = &mut self.deferred_comb[slot].1;
        snap.clear();
        for id in entry.cold.write_signal_ids.iter() {
            if (*id as usize) < self.signal_table.len() {
                snap.push((*id as usize, self.signal_table[*id as usize].clone()));
            }
        }
        if snap.is_empty() {
            let (_, v) = self.deferred_comb.swap_remove(slot);
            self.deferred_comb_pool.push(v);
        }
    }

    /// Re-run the comb entries whose outputs the just-finished process
    /// clobbered. Nothing is re-run when the values still stand, so blocks with
    /// side effects (`$display`) are not duplicated in the common case.
    pub(in crate::compiler::simulator) fn drain_deferred_comb(&mut self) {
        if self.deferred_comb.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.deferred_comb);
        for (eidx, snap) in pending.iter() {
            let eidx = *eidx;
            let clobbered = snap
                .iter()
                .any(|(id, v)| self.signal_table.get(*id).is_some_and(|cur| cur != v));
            if !clobbered {
                continue;
            }
            // Clone only the uncommon replayed entry. Keeping the canonical
            // table installed lets a blocking write settle recursively.
            let Some(entry) = self.comb_entries.get(eidx).cloned() else {
                continue;
            };
            match &entry.item {
                CombItem::AlwaysBlock { .. } => self.eval_ast_comb_entry(&entry),
                CombItem::CompiledAlwaysBlock { compiled, .. } => {                    if self.always_inactive_any
                        && entry
                            .cold
                            .always_pid
                            .is_some_and(|p| self.is_always_pid_inactive(p))
                    {
                        continue;
                    }
                    // §13.4: see `enter_private_regs`.
                    let caller_regs = (!self.settling).then(|| self.enter_private_regs());
                    if self.vm_regs.len() < compiled.num_regs as usize {
                        self.vm_regs
                            .resize(compiled.num_regs as usize, Value::zero(1));
                    }
                    let saved_ts = self.timescale_scope_override.take();
                    self.timescale_scope_override =
                        Some(entry.cold.scope_hint.clone().unwrap_or_default());
                    let saved_hint = if compiled.has_fallback {
                        let prev = self.name_resolve_hint.borrow().clone();
                        *self.name_resolve_hint.borrow_mut() = entry.cold.scope_hint.clone();
                        Some((prev, self.enter_comb_scope(&entry)))
                    } else {
                        None
                    };
                    if !self.deferred_asserts.is_empty()
                        || !self.pending_unique_violations.is_empty()
                    {
                        if let Some(pid) = entry.cold.always_pid {
                            self.flush_deferred_reports(pid);
                        }
                    }
                    let saved_pid = entry
                        .cold
                        .always_pid
                        .map(|p| std::mem::replace(&mut self.current_pid, p));
                    self.exec_insns(&compiled.instructions);
                    if let Some(p) = saved_pid {
                        self.current_pid = p;
                    }
                    if let Some((prev, prev_act)) = saved_hint {
                        *self.name_resolve_hint.borrow_mut() = prev;
                        *self.activation_scope.borrow_mut() = prev_act;
                    }
                    self.timescale_scope_override = saved_ts;
                    if let Some(caller_regs) = caller_regs {
                        self.leave_private_regs(caller_regs);
                    }
                }
                _ => {}
            }
        }
        for (_, v) in pending.iter_mut() {
            v.clear();
        }
        self.deferred_comb_pool
            .extend(pending.into_iter().map(|(_, v)| v));
    }

    /// §4.5 boundary: run the process, then let the ACTIVE-region work its
    /// blocking writes scheduled actually execute. Deferring the settle to
    /// here (rather than firing it inline after every blocking assign) is what
    /// keeps a triggered `always @(*)` from running in the middle of another
    /// process's statement sequence.
    pub(in crate::compiler::simulator) fn run_scheduled_process(
        &mut self,
        pid: usize,
        stmts: &ProcCont,
    ) {
        if is_intra_nba_pid(pid) && stmts.frame().is_empty() && stmts.next.is_none() {
            if let Some(intra) = stmts.pending_intra.as_deref() {
                let saved_hint = self.name_resolve_hint.borrow_mut().take();
                if intra.remaining_events > 1 && intra.rearm_event.is_some() {
                    self.rearm_pending_intra_waiter(pid, stmts);
                } else {
                    self.exec_pending_intra_write(intra);
                }
                Self::recycle_string(
                    &mut self.hint_string_pool,
                    self.name_resolve_hint.replace(saved_hint),
                );
            }
            return;
        }
        // §24.3 / §4.4: a program process woken outside the Reactive region
        // resumes there, after this slot's NBA updates and clocking events.
        if !self.program_pids.is_empty()
            && !self.in_reactive_drain
            && self.program_pids.contains(&pid)
        {
            self.reactive_conts.push((pid, stmts.clone()));
            self.late_resume_epoch += 1;
            return;
        }
        // §21.2.1.7: swap in THIS process's lexical `%m` chain for the run and
        // park it again on the way out. The single entry/exit here is why the
        // save/restore lives in the outer wrapper — `_inner` has several early
        // returns.
        // An empty table (no process parked mid-task) needs no hash probe.
        let parked_m_scope = if self.process_m_scope.is_empty() {
            Vec::new()
        } else {
            self.process_m_scope.remove(&pid).unwrap_or_default()
        };
        let outer_m_scope = std::mem::replace(&mut self.m_scope_stack, parked_m_scope);
        // §23.6: nested scheduled work must restore the caller's lexical
        // scope, including a task body currently suspended on this stack.
        let outer_scope = self.current_scope.clone();

        // A PROCESS is never "inside" an edge block, whatever stack frame it
        // happens to be serviced from. A fork child spawned by an edge block
        // and serviced while that block's frame was still live inherited
        // `in_edge_block=true` for the REST OF THE RUN once its `#delay`
        // trapped the event loop in run_events_until — every subsequent
        // signal write then took the edge-rescan path instead of ordinary
        // edge detection (dirty_edge never set again), so no always block
        // fired anymore: the design froze while the child spun, and $finish
        // (a dead always block) could never come. Clear both flags for the
        // process's execution and restore on the way out.
        // `in_edge_cont` must SURVIVE into the servicing: waiter/inline
        // continuations set it just before resuming so their writes join the
        // §9.2 rescan (see waiter_cont_anyedge_wake). Only the edge-BLOCK
        // flag is cleared here.
        let saved_in_edge_block = std::mem::replace(&mut self.in_edge_block, false);
        let nested = self.proc_depth > 0;
        let saved_pid = self.current_pid;

        self.proc_depth += 1;
        self.run_scheduled_process_inner(pid, stmts);
        self.proc_depth -= 1;
        if nested {
            self.current_pid = saved_pid;
        }
        self.in_edge_block = saved_in_edge_block;
        if self.proc_depth == 0 {
            self.drain_deferred_comb();
            self.drain_timing_pending();
        }

        self.current_scope = outer_scope;
        let mine = std::mem::replace(&mut self.m_scope_stack, outer_m_scope);
        // Non-empty ⇒ suspended mid-task; keep it for the resume. A process
        // that ran to completion unwound its own pushes and parks nothing.
        if !mine.is_empty() {
            self.process_m_scope.insert(pid, mine);
        }
    }

    pub(in crate::compiler::simulator) fn run_scheduled_process_inner(
        &mut self,
        pid: usize,
        stmts: &ProcCont,
    ) {
        // Flags from a prior process must not leak into this one.
        self.break_flag = false;
        self.return_flag = false;
        self.continue_flag = false;
        self.parked_from_exec = false;
        // Consumed by whichever path runs this entry (see the direct-run
        // branch below).
        let trampolined = !self.trampolined_pids.is_empty() && self.trampolined_pids.remove(&pid);
        // §16.4.2: a process resuming after a suspension reaches a flush
        // point and drops its pending deferred reports and procedural
        // assertion instances; a same-time entry of the running activation
        // (`requeue_running_process`, a finished `fork...join`) does not.
        if self.cont_pids.is_empty() || !self.cont_pids.remove(&pid) {
            let delay_resume = if self.delay_pids.is_empty() {
                None
            } else {
                self.delay_pids.remove(&pid)
            };
            if delay_resume.is_none() {
                self.flush_deferred_asserts(pid);
            } else if !self.sva_proc_pending.is_empty() {
                self.sva_proc_pending.retain(|p| p.1 != pid);
            }
            // A `#0` leaves the activation in its time step.
            match delay_resume {
                Some(true) => {
                    self.delay_resumed.insert(pid);
                }
                Some(false) => {}
                None if !self.delay_resumed.is_empty() => {
                    self.delay_resumed.remove(&pid);
                }
                None => {}
            }
        }
        // A process terminated by `disable fork` (LRM §9.6.2) must not run any
        // remaining queued continuation (e.g. the resume of a `#delay` it was
        // parked on when killed). Pids are monotonic and never reused, so it is
        // safe to leave the entry in `killed_pids` permanently. This is the one
        // chokepoint every dispatch site funnels through.
        if self.killed_pids.contains(&pid) {
            return;
        }
        // A stale `disable` target would keep later loops from consuming
        // their own `break`; a disable posted by another process (§9.6.2)
        // starts this activation's unwind instead.
        self.disable_target = None;
        self.disable_check_pending = false;
        // A freshly-activated scheduled process must resolve unqualified names
        // from a clean slate. `name_resolve_hint` is a transient sibling-scope
        // hint set while resolving DOTTED names (resolve_hier_name records the
        // parent scope); it is NOT part of the per-process ProcessContext. If a
        // prior process (e.g. a monitor touching `ivif.clk`) left it set to
        // `ivif`, this process's bare top-level names (e.g. the clock gen's
        // `clk`) would mis-resolve to `ivif.clk` — freezing the real `clk` net.
        // Save + clear it for the run, restore on EVERY exit path so the hint
        // never leaks across scheduled processes (or back to the caller).
        let saved_hint = self.name_resolve_hint.borrow_mut().take();
        // Fork-capture names (`auto_loop_vars`) are scoped to one process
        // activation. Structured statements pop their own pushes, but a
        // blocking `begin/end` gets FLATTENED into the process's statement
        // stream (see run_process_stmts), so an `automatic` local declared
        // there is pushed with no enclosing SeqBlock arm to pop it. Truncate
        // on both exits so nothing leaks into other processes — such a var
        // stays capturable for the rest of its (flattened) block, which is
        // exactly its scope.
        let saved_auto_len = self.auto_loop_vars.len();
        // Install the process's instance scope (from its initial block) as the
        // resolution hint so AST-evaluated bare names — e.g. a
        // `std::randomize(sig)` target — resolve to THIS instance's signals in
        // a multiply-instantiated module, not the first instance's.
        if let Some(scope) = self.process_scope_hint.get(&pid) {
            let hint = Self::pooled_string(&mut self.hint_string_pool, scope);
            *self.name_resolve_hint.borrow_mut() = Some(hint);
            self.current_scope.clone_from(scope);
        } else {
            self.current_scope.clear();
        }
        // A process is not a comb/edge block, so the scope the settle loop
        // last recorded must not leak into this process's `%m`.
        self.m_block_scope.clear();
        self.m_block_scope_id = u32::MAX;
        self.m_block_active = false;
        // This retained payload is one non-suspending blocking assignment.
        // Isolate it from a caller task's locals by moving that context aside;
        // the generic path clones the entire context because arbitrary
        // continuations may suspend, which is unnecessary for this shape.
        if stmts.is_empty()
            && !self.fast_delay_always.is_empty()
            && self.fast_delay_always.contains_key(&pid)
        {
            let saved = self.take_process_context();
            self.run_fast_delay_always(pid);
            self.restore_process_context(saved);
            self.auto_loop_vars.truncate(saved_auto_len);
            let mine = self.name_resolve_hint.replace(saved_hint);
            Self::recycle_string(&mut self.hint_string_pool, mine);
            return;
        }
        // A compiled process FSM carries its whole state in its frame — the
        // AST-context save/restore dance is unnecessary, same as fast-delay.
        if stmts.is_empty() && self.proc_fsm.contains_key(&pid) {
            // A top-level FSM wake-up starts from an empty context; taking
            // and restoring the 18 fields moved ~10% of this function's
            // time for nothing. Reset only if the run left something behind.
            if self.process_context_is_default() {
                self.run_proc_fsm(pid);
                if !self.process_context_is_default() {
                    self.restore_process_context(ProcessContext::default());
                }
            } else {
                let saved = self.take_process_context();
                self.run_proc_fsm(pid);
                self.restore_process_context(saved);
            }
            self.auto_loop_vars.truncate(saved_auto_len);
            let mine = self.name_resolve_hint.replace(saved_hint);
            Self::recycle_string(&mut self.hint_string_pool, mine);
            return;
        }
        // Fast path: if we have no saved process context for this pid AND
        // the caller's execution context is empty, skip the full snapshot /
        // restore dance. Forever-loop bodies like `jclk = ~jclk` that run
        // with no locals don't need context bookkeeping; each call paid
        // several `Vec<HashMap<String, Value>>`-level clones for nothing.
        let saved_ctx_needed = !self.this_stack.is_empty()
            || !self.local_stack.is_empty()
            || !self.class_context_stack.is_empty()
            || !self.block_scope_saves.is_empty()
            || self.current_spec.is_some()
            || !self.spec_scope_stack.is_empty();
        let has_pid_ctx = self.process_contexts.contains_key(&pid);
        if !saved_ctx_needed && !has_pid_ctx {
            // This path skips the context dance, so the per-method locals base
            // is moved aside by hand: a process parked inside an inlined
            // blocking method leaves its own base behind, and running another
            // process under it would bound that process's frame-local lookups
            // by an index into a `local_stack` it does not own.
            let saved_mlb = std::mem::take(&mut self.method_local_base);
            self.run_process_payload(pid, stmts);
            let susp = self.is_pid_suspended(pid);
            if susp {
                // Only take context if actually suspended and has state worth
                // saving. Taking (moving) instead of snapshotting avoids
                // deep-cloning all 27 fields and prevents leaking this pid's
                // frames into the next scheduled process (#1719).
                if !self.this_stack.is_empty()
                    || !self.local_stack.is_empty()
                    || !self.class_context_stack.is_empty()
                    || !self.method_local_base.is_empty()
                    || !self.block_scope_saves.is_empty()
                    || self.current_spec.is_some()
                    || !self.spec_scope_stack.is_empty()
                {
                    self.sync_parent_frames_to_fork_children();
                    let ctx = self.take_process_context();
                    self.process_contexts.insert(pid, ctx);
                }
            }
            self.method_local_base = saved_mlb;
            self.auto_loop_vars.truncate(saved_auto_len);
            let mine = self.name_resolve_hint.replace(saved_hint);
            Self::recycle_string(&mut self.hint_string_pool, mine);
            return;
        }
        // A continuation that `requeue_running_process` rescheduled (a long
        // loop that never waits) or that a finished `fork...join` woke,
        // with its working context still LIVE on the simulator and not parked
        // in `process_contexts`. Its `this`/frames must stay in place for the
        // body (e.g. a `foreach (m_fields[i])` on a UVM register that resolves
        // `this`). The fork-child dance below would `take_process_context()`
        // the live frames, restore an EMPTY table entry (this pid was never
        // parked there), run the body context-less, and only put `this` back
        // at the end: the reads already saw null, a null dereference. Run the
        // payload directly so the live context is preserved, parking a
        // snapshot only if the body suspends. Only for a pid marked when it
        // trampolined, with a method context live (`method_local_base`) and
        // no fork parent: nothing else is known to own the live context.
        if trampolined
            && saved_ctx_needed
            && !has_pid_ctx
            && !self.method_local_base.is_empty()
            && self.process_parents.get(&pid).is_none()
        {
            self.run_process_payload(pid, stmts);
            let susp = self.is_pid_suspended(pid);
            if susp
                && (!self.this_stack.is_empty()
                    || !self.local_stack.is_empty()
                    || !self.class_context_stack.is_empty()
                    || !self.method_local_base.is_empty()
                    || !self.block_scope_saves.is_empty())
            {
                self.process_contexts
                    .insert(pid, self.snapshot_process_context());
            } else {
                self.process_contexts.remove(&pid);
            }
            self.auto_loop_vars.truncate(saved_auto_len);
            let mine = self.name_resolve_hint.replace(saved_hint);
            Self::recycle_string(&mut self.hint_string_pool, mine);
            return;
        }
        // The caller's context is MOVED aside (the restore below overwrites
        // every field, so a clone bought nothing) and moved back at the end.
        self.sync_parent_frames_to_fork_children();
        let mut saved = self.take_process_context();
        let ctx = self.process_contexts.remove(&pid).unwrap_or_default();
        let sibling_baseline = self.fork_baselines.get(&pid).cloned();
        let fork_parent = self.process_parents.get(&pid).copied();
        self.restore_process_context(ctx);
        self.run_process_payload(pid, stmts);
        let suspended = self.is_pid_suspended(pid);
        if suspended {
            self.sync_parent_frames_to_fork_children();
        }
        // The process's own context is moved out once; its frames are read
        // for the fork merge below and the whole context is parked in the
        // table only if the process suspended.
        let child_ctx = self.take_process_context();
        // IEEE 1800-2023 §6.21/§9.3.2: automatic variables declared in the
        // parent scope are SHARED with fork children — a child's write must be
        // visible to the parent. xezim gives each fork child a COPY of the
        // parent's locals (inherit_fork_child_context), so the child's writes
        // live in its private copy and must be propagated back. Two storage
        // models must be bridged:
        //   (a) SUBROUTINE locals — live in a `local_stack` frame; merged into
        //       the parent's frame (in `process_contexts` if suspended, or in
        //       `saved` if the parent is the currently-active process whose
        //       context is on THIS Rust stack — e.g. the child ran inside the
        //       parent's own `#delay` via `run_events_until`).
        //   (b) PROCEDURAL block-locals (`initial`/`always`, no call frame) —
        //       live in the global `self.signals`; `inherit_fork_child_context`
        //       copied them into the child's frame and recorded the names in
        //       `fork_signal_captures`. Write the child's changed values back
        //       into `self.signals`, which is what the parent reads from.
        let child_frames: &[LocalFrame] = &child_ctx.local_stack;
        let child_frames_gen: &[u64] = &child_ctx.local_gen_stack;
        // §6.21, §9.3.2: a variable a block of the child declared is the
        // child's own, even when it has the name of a variable in a frame
        // the child shares with its parent (the block's declaration hides
        // it): its writes reach neither the parent nor the siblings, and the
        // value its block's exit puts back is no write either (#943).
        let child_private =
            |g: u64, k: &str| Self::block_declares(&child_ctx.block_scope_saves, g, k);
        let baseline = sibling_baseline.as_deref();
        let signal_caps = self.fork_signal_captures.get(&pid);
        // Parent-frame keys the child's writes reached, for the wake below.
        let mut written: Vec<String> = Vec::new();
        let has_nonempty_child_frames = child_frames.iter().any(|f| !f.is_empty());
        // #1778: compute the changed keys against `sibling_baseline` ONCE in a
        // single lockstep pass instead of scanning all inherited locals 3x plus
        // rescanning every sibling's entire baseline on every wakeup.
        let sparse_diff = baseline
            .filter(|_| has_nonempty_child_frames)
            .map(|base| Self::diff_fork_writes(child_frames, child_frames_gen, base, &child_private));
        if has_nonempty_child_frames {
            if let Some(parent_pid) = self.process_parents.get(&pid).copied() {
                // (a) subroutine-frame merge
                if let Some((ref parent_writes, _)) = sparse_diff {
                    if !parent_writes.is_empty() {
                        written = if let Some(parent_ctx) = self.process_contexts.get_mut(&parent_pid)
                        {
                            Self::apply_fork_writes_sparse(
                                &mut parent_ctx.local_stack,
                                &parent_ctx.local_gen_stack,
                                child_frames_gen,
                                parent_writes,
                            )
                        } else {
                            Self::apply_fork_writes_sparse(
                                &mut saved.local_stack,
                                &saved.local_gen_stack,
                                child_frames_gen,
                                parent_writes,
                            )
                        };
                    }
                } else {
                    written = if let Some(parent_ctx) = self.process_contexts.get_mut(&parent_pid) {
                        Self::merge_fork_writes(
                            &mut parent_ctx.local_stack,
                            &parent_ctx.local_gen_stack,
                            child_frames,
                            child_frames_gen,
                            baseline,
                            &child_private,
                        )
                    } else {
                        // Parent is the active process — its context is `saved`.
                        Self::merge_fork_writes(
                            &mut saved.local_stack,
                            &saved.local_gen_stack,
                            child_frames,
                            child_frames_gen,
                            baseline,
                            &child_private,
                        )
                    };
                }
            }
        }
        // (b) signal-capture write-back: procedural block-locals that live in
        // `self.signals`. Write only keys the child CHANGED (relative to the
        // fork-time baseline) so an inherited-unchanged value doesn't
        // clobber a sibling's or the parent's concurrent write.
        let mut stored: Vec<(String, Value)> = Vec::new();
        if let Some(caps) = signal_caps {
            let top = child_frames.last();
            let top_gen = child_frames_gen.last().copied().unwrap_or(0);
            for nm in caps {
                let Some(v) = top.and_then(|f| f.get(nm)) else {
                    continue;
                };
                if child_private(top_gen, nm) {
                    continue;
                }
                let inherited_unchanged = baseline
                    .and_then(|b| b.last())
                    .and_then(|f| f.get(nm))
                    .is_some_and(|old| old == v);
                if !inherited_unchanged {
                    self.signals.insert(nm.clone(), v.clone());
                    stored.push((nm.clone(), v.clone()));
                }
            }
        }
        // The other children of a fork share these block-locals too, but each
        // holds a copy in its own capture frame, under its own activation, so
        // the frame broadcast below never reaches them: hand them the value
        // and make it their baseline, so a later write of the fork-time value
        // by one of them is still a write.
        if !stored.is_empty() && self.fork_signal_captures.len() > 1 {
            let mut others: Vec<usize> = Vec::new();
            for (n, _) in &stored {
                if let Some(pids) = self.fork_signal_capture_pids.get(n) {
                    for &p in pids {
                        if p != pid {
                            others.push(p);
                        }
                    }
                }
            }
            if others.len() > 1 {
                others.sort_unstable();
                others.dedup();
            }
            for other_pid in others {
                let Some(other) = self.process_contexts.get_mut(&other_pid) else {
                    continue;
                };
                let top_gen = other.local_gen_stack.last().copied().unwrap_or(0);
                let top_idx = other.local_stack.len().saturating_sub(1);
                let Some(top) = other.local_stack.last() else {
                    continue;
                };
                let mut touched: Vec<&(String, Value)> = Vec::new();
                for pair in &stored {
                    let (n, _) = pair;
                    if Self::block_declares(&other.block_scope_saves, top_gen, n) {
                        continue;
                    }
                    if top.contains_key(n) {
                        touched.push(pair);
                    }
                }
                if !touched.is_empty() {
                    let aligned_with_base = self
                        .fork_baselines
                        .get(&other_pid)
                        .and_then(|b| b.get(top_idx))
                        .is_some_and(|bf| LocalFrame::ptr_eq(&other.local_stack[top_idx], bf));
                    let top_map = other.local_stack[top_idx].make_mut();
                    for &(n, v) in &touched {
                        if let Some(slot) = top_map.get_mut(n) {
                            *slot = v.clone();
                        }
                    }
                    if let Some(base) = self.fork_baselines.get_mut(&other_pid) {
                        if aligned_with_base {
                            Arc::make_mut(base)[top_idx] = other.local_stack[top_idx].clone();
                        } else if let Some(bf) = Arc::make_mut(base).get_mut(top_idx) {
                            let bf_map = bf.make_mut();
                            for (n, v) in touched {
                                if let Some(b) = bf_map.get_mut(n) {
                                    *b = v.clone();
                                }
                            }
                        }
                    }
                }
            }
        }
        // Match both task activation and lexical block activation. Repeated
        // loop-block declarations share a flattened frame but not storage.
        let sibling_changes = sparse_diff
            .as_ref()
            .map(|(_, s)| s.as_slice())
            .unwrap_or(&[]);
        if !sibling_changes.is_empty() {
            let my_base_scopes = self.fork_local_scopes.get(&pid);
            let mut candidates: Vec<usize> = Vec::new();
            let mut prev_i = usize::MAX;
            for &(i, _, _) in sibling_changes {
                if i == prev_i {
                    continue;
                }
                prev_i = i;
                if let Some(g) = child_frames_gen.get(i)
                    && let Some(pids) = self.fork_gen_pids.get(g)
                {
                    for &p in pids {
                        if p != pid && Some(p) != fork_parent {
                            candidates.push(p);
                        }
                    }
                }
            }
            if candidates.len() > 1 {
                candidates.sort_unstable();
                candidates.dedup();
            }
            for other_pid in candidates {
                let Some(other) = self.process_contexts.get_mut(&other_pid) else {
                    continue;
                };
                if !self.fork_baselines.contains_key(&other_pid) {
                    continue;
                }
                let other_base_scopes = self.fork_local_scopes.get(&other_pid);
                let has_other_blocks = !other.block_scope_saves.is_empty();
                let mut direct_updates: Vec<(usize, &str, &Value)> = Vec::new();
                let mut shadow_updates: Vec<(usize, &str, &Value)> = Vec::new();
                for (i, k, v) in sibling_changes {
                    let Some(&g) = child_frames_gen.get(*i) else {
                        continue;
                    };
                    if other.local_gen_stack.get(*i) != Some(&g) {
                        continue;
                    }
                    let my_scope = Self::lookup_fork_local_scope(
                        my_base_scopes,
                        &child_ctx.block_scope_saves,
                        g,
                        k,
                    );
                    let other_scope = Self::lookup_fork_local_scope(
                        other_base_scopes,
                        &other.block_scope_saves,
                        g,
                        k,
                    );
                    if my_scope == other_scope
                        && !Self::block_declares(&other.block_scope_saves, g, k)
                        && let Some(slot) = other.local_stack.get(*i).and_then(|f| f.get(k))
                        && slot != v
                    {
                        direct_updates.push((*i, k.as_str(), v));
                    }
                    // §6.21: where a block of the sibling hides the variable,
                    // deliver to the hidden variable's saved slot when fork-time
                    // scopes agree.
                    if has_other_blocks {
                        let other_fork_scope = other_base_scopes
                            .and_then(|sc| sc.get(&g))
                            .and_then(|m| m.get(k))
                            .copied();
                        if my_scope == other_fork_scope {
                            if let Some(slot) = other
                                .block_scope_saves
                                .iter_mut()
                                .filter(|b| b.frame_gen == g)
                                .find_map(|b| b.shadowed.iter_mut().find(|(n, _)| n == k))
                            {
                                slot.1 = v.clone();
                                shadow_updates.push((*i, k.as_str(), v));
                            }
                        }
                    }
                }
                if !direct_updates.is_empty() || !shadow_updates.is_empty() {
                    let aligned_frames: Vec<(usize, bool)> = direct_updates
                        .iter()
                        .map(|&(fi, _, _)| {
                            let aligned = !shadow_updates.iter().any(|&(si, _, _)| si == fi)
                                && self
                                    .fork_baselines
                                    .get(&other_pid)
                                    .and_then(|b| b.get(fi))
                                    .is_some_and(|bf| {
                                        LocalFrame::ptr_eq(&other.local_stack[fi], bf)
                                    });
                            (fi, aligned)
                        })
                        .collect();
                    for &(i, k, v) in &direct_updates {
                        if let Some(slot) =
                            other.local_stack.get_mut(i).and_then(|f| f.make_mut().get_mut(k))
                        {
                            *slot = v.clone();
                            note_store_write(name_key(k));
                            written.push(k.to_string());
                        }
                    }
                    if let Some(base) = self.fork_baselines.get_mut(&other_pid) {
                        let frames = Arc::make_mut(base);
                        for &(fi, aligned) in &aligned_frames {
                            if aligned {
                                frames[fi] = other.local_stack[fi].clone();
                            }
                        }
                        for (i, k, v) in direct_updates {
                            if aligned_frames.iter().any(|&(fi, al)| fi == i && al) {
                                continue;
                            }
                            if let Some(b) =
                                frames.get_mut(i).and_then(|f| f.make_mut().get_mut(k))
                            {
                                *b = v.clone();
                            }
                        }
                        for (i, k, v) in shadow_updates {
                            if let Some(b) =
                                frames.get_mut(i).and_then(|f| f.make_mut().get_mut(k))
                            {
                                *b = v.clone();
                            }
                        }
                    }
                }
            }
        }
        // §9.3.2: this child's writes are published (to the parent and its
        // siblings), so they become its baseline. Only the changed keys need
        // updating (#1778).
        drop(sibling_baseline);
        if !sibling_changes.is_empty()
            && let Some(base) = self.fork_baselines.get_mut(&pid)
        {
            let frames = Arc::make_mut(base);
            for (i, k, v) in sibling_changes {
                if let Some(b) = frames.get_mut(*i).and_then(|f| f.make_mut().get_mut(k)) {
                    *b = v.clone();
                }
            }
        }
        if !written.is_empty() {
            // A child wrote a key a parked `wait` of the parent reads —
            // promote it to ready so a long-running edge cascade (which
            // drains only READY waiters) unblocks the handshake instead
            // of starving it.
            self.promote_condition_waiters_for_names(&written);
        }
        if suspended {
            self.process_contexts.insert(pid, child_ctx);
        } else {
            self.process_contexts.remove(&pid);
            self.fork_baselines.remove(&pid);
            self.remove_fork_signal_captures(pid);
        }
        self.restore_process_context(saved);
        self.auto_loop_vars.truncate(saved_auto_len);
        *self.name_resolve_hint.borrow_mut() = saved_hint;
    }

    /// #35/#t0-comb-defer: the full settle that consumes
    /// `deferred_proc_entries` (the cont-assign updates a yielding process
    /// deferred). The drained entries must evaluate in a NEUTRAL scope: a
    /// process's name-resolve hint (its instance path) would anchor a
    /// same-named cont-assign LHS into the instance — the u_h.t
    /// self-assign hazard (see tests/hierarchy/same_name_port_hop.rs).
    pub(in crate::compiler::simulator) fn drain_deferred_proc_settle(&mut self) {
        if self.deferred_proc_entries.is_empty() || self.proc_settle_defer {
            return;
        }
        let saved_hint = self.name_resolve_hint.borrow_mut().take();
        self.settle_combinatorial();
        *self.name_resolve_hint.borrow_mut() = saved_hint;
    }

    /// Dispatch a scheduled payload, recognizing the empty marker used by a
    /// retained dynamic-delay always assignment.
    pub(in crate::compiler::simulator) fn run_process_payload(
        &mut self,
        pid: usize,
        stmts: &ProcCont,
    ) {
        // §9.6.2: a disable posted by another process (`disable_remote_block`)
        // starts this activation's unwind — after the process context (and
        // its saved flags) is back in place.
        if !self.pending_block_disable.is_empty() {
            if let Some(x) = self.pending_block_disable.remove(&pid) {
                self.disable_target = Some(x);
                self.break_flag = true;
            }
        }
        if stmts.is_empty()
            && !self.fast_delay_always.is_empty()
            && self.fast_delay_always.contains_key(&pid)
        {
            self.run_fast_delay_always(pid);
        } else if stmts.is_empty() && self.proc_fsm.contains_key(&pid) {
            self.run_proc_fsm(pid);
        } else if stmts.is_empty()
            && !self.lazy_initial.is_empty()
            && let Some(p) = self.lazy_initial.remove(&pid)
        {
            // An initial block queued by its pending form (see `compile`):
            // its body is materialized for this instance now, with the
            // block locals given storage of their own as an instance's
            // always block gets (`materialize_pending_always`), and is
            // dropped again when the process ends.
            let mut ib = p.materialize();
            Self::rename_instance_locals(&mut ib.stmt, &ib.scope);
            let stmts = match ib.stmt.kind {
                StatementKind::SeqBlock { stmts, .. } => stmts,
                other => vec![Statement::new(other, ib.stmt.span)].into(),
            };
            self.run_process_to_wait(pid, &ProcCont::from_vec(stmts.into_vec()));
        } else {
            self.run_process_to_wait(pid, stmts);
        }
        // #35: the process just YIELDED (parked or finished) — the
        // cont-assign update events its writes scheduled become runnable
        // now (§10.3), so the deferred entries drain before anything else
        // in the slot observes the nets — EXCEPT during the time-0 start
        // batch (#t0-comb-defer): a commercial simulator keeps those update
        // events behind the ENTIRE batch (active-region FIFO), so a
        // source-later blocking-body `always` is parked and armed before
        // the propagation fires. Draining per-process here would fire the
        // edge while later starts have not run yet and silently lose it.
        if !self.deferred_proc_entries.is_empty()
            && !self.proc_settle_defer
            && (self.time != 0 || self.t0_starts_remaining == 0)
        {
            self.drain_deferred_proc_settle();
        }
    }
}
