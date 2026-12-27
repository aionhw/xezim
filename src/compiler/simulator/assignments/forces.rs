//! `force` and `release` of whole and partial targets.

use super::*;

impl Simulator {
    pub(in crate::compiler::simulator) fn remove_active_force_expr(&mut self, key: &str) {
        self.active_force_exprs.retain(|entry| {
            if entry.key != key {
                return true;
            }
            self.unresolved_force_count -= usize::from(entry.has_unresolved_reads);
            false
        });
    }

    pub(in crate::compiler::simulator) fn remove_active_proc_assign(&mut self, key: &str) {
        self.proc_assign_exprs.retain(|entry| {
            if entry.key != key {
                return true;
            }
            self.unresolved_proc_assign_count -= usize::from(entry.has_unresolved_reads);
            false
        });
    }

    fn push_active_force_expr(&mut self, entry: ActiveForceExpr) {
        if self.active_force_signal_epochs.len() < self.signal_table.len() {
            self.active_force_signal_epochs
                .resize(self.signal_table.len(), 0);
        }
        self.unresolved_force_count += usize::from(entry.has_unresolved_reads);
        self.active_force_exprs.push(entry);
    }

    fn push_active_proc_assign(&mut self, entry: ActiveForceExpr) {
        if self.active_force_signal_epochs.len() < self.signal_table.len() {
            self.active_force_signal_epochs
                .resize(self.signal_table.len(), 0);
        }
        self.unresolved_proc_assign_count += usize::from(entry.has_unresolved_reads);
        self.proc_assign_exprs.push(entry);
    }

    /// Resolve the signal-read set of a force/assign RHS expression to
    /// compact ids (plus an unresolved flag), under the current resolution
    /// hint (shared by the force layer and the procedural-assign layer).
    fn resolve_override_reads(
        &mut self,
        rvalue: &Expression,
    ) -> (Vec<usize>, bool) {
        let mut reads: HashSet<String> = HashSet::default();
        Self::collect_expr_reads(rvalue, &self.module, &mut reads);
        if reads.is_empty() {
            return (Vec::new(), false);
        }
        let hint = self.name_resolve_hint.borrow().clone();
        let top_prefix = format!("{}.", self.module.name);
        let mut read_signal_ids = Vec::with_capacity(reads.len());
        let mut has_unresolved_reads = false;
        for read in reads {
            let mut id = self.resolve_read_name(&read, &top_prefix);
            if id.is_none()
                && let Some(scope_hint) = hint.as_deref()
            {
                let mut scope = scope_hint;
                loop {
                    let qualified = format!("{}.{}", scope, read);
                    id = self.resolve_read_name(&qualified, &top_prefix);
                    if id.is_some() {
                        break;
                    }
                    let Some((parent, _)) = scope.rsplit_once('.') else {
                        break;
                    };
                    scope = parent;
                }
            }
            if let Some(id) = id {
                read_signal_ids.push(id);
            } else {
                has_unresolved_reads = true;
            }
        }
        read_signal_ids.sort_unstable();
        read_signal_ids.dedup();
        (read_signal_ids, has_unresolved_reads)
    }

    fn force_read_epochs(&mut self, ids: &[usize]) -> Vec<u64> {
        ids.iter()
            .map(|&id| {
                self.active_force_signal_epochs
                    .get(id)
                    .copied()
                    .unwrap_or(0)
            })
            .collect()
    }

    /// Resolve a `force`/`release`/`assign`/`deassign` lvalue (LRM §10.6,
    /// §10.6.1) to its override-tracking key: the flattened signal name plus
    /// the compact-table id (`None` when the value lives only in the runtime
    /// `signals` map). Only whole-signal identifiers are tracked; §10.6 also
    /// allows bit/part-selects and concatenations on nets — those return
    /// `None` and degrade to an untracked plain write.
    /// Track an active force/procedural-assign whose RHS reads any signal,
    /// replacing a previous entry for the same target (§10.6.1/§10.6.2).
    pub(in crate::compiler::simulator) fn arm_force_expr(
        &mut self,
        key: String,
        lvalue: &Expression,
        rvalue: &Expression,
    ) {
        self.arm_force_expr_slice(key, lvalue, rvalue, None);
    }

    /// `arm_force_expr` with an optional concat-member bit slice (see
    /// `ActiveForceExpr::slice`).
    pub(in crate::compiler::simulator) fn arm_force_expr_slice(
        &mut self,
        key: String,
        lvalue: &Expression,
        rvalue: &Expression,
        slice: Option<(u32, u32, u32)>,
    ) {
        self.remove_active_force_expr(&key);
        // A constant RHS never changes — no need to track it.
        let mut reads: HashSet<String> = HashSet::default();
        Self::collect_expr_reads(rvalue, &self.module, &mut reads);
        if reads.is_empty() {
            return;
        }
        let hint = self.name_resolve_hint.borrow().clone();
        let (read_signal_ids, has_unresolved_reads) = self.resolve_override_reads(rvalue);
        let read_epochs = self.force_read_epochs(&read_signal_ids);
        self.push_active_force_expr(ActiveForceExpr {
            key,
            lvalue: lvalue.clone(),
            rvalue: rvalue.clone(),
            hint,
            read_signal_ids,
            read_epochs,
            has_unresolved_reads,
            partial: false,
            slice,
        });
    }

    /// Like `arm_force_expr`, but for the procedural continuous assign layer
    /// (§10.6.1) BELOW `force`. A proc-assign with a constant RHS only needs
    /// its value recorded once; an expression-RHS is tracked so it can re-
    /// evaluate (and re-drive) after any enclosing force is released.
    pub(in crate::compiler::simulator) fn arm_proc_assign_expr(
        &mut self,
        key: String,
        lvalue: &Expression,
        rvalue: &Expression,
    ) {
        self.arm_proc_assign_expr_slice(key, lvalue, rvalue, None);
    }

    /// `arm_proc_assign_expr` with an optional concat-member bit slice. A
    /// concat `assign {a, b} = src` arms one entry per member; each carries
    /// the whole `src` as its rvalue plus the member's `[msb:lsb]` slice, so
    /// refreshing re-fits `src` and re-slices on every operand change.
    pub(in crate::compiler::simulator) fn arm_proc_assign_expr_slice(
        &mut self,
        key: String,
        lvalue: &Expression,
        rvalue: &Expression,
        slice: Option<(u32, u32, u32)>,
    ) {
        self.remove_active_proc_assign(&key);
        // Unlike forces, a proc-assign entry is always kept (even with no
        // operand reads) because it carries the lvalue needed to re-drive
        // the assign when an enclosing force is later released (§10.6.1).
        let mut reads: HashSet<String> = HashSet::default();
        Self::collect_expr_reads(rvalue, &self.module, &mut reads);
        let hint = self.name_resolve_hint.borrow().clone();
        let (read_signal_ids, has_unresolved_reads) = self.resolve_override_reads(rvalue);
        let read_epochs = self.force_read_epochs(&read_signal_ids);
        self.push_active_proc_assign(ActiveForceExpr {
            key,
            lvalue: lvalue.clone(),
            rvalue: rvalue.clone(),
            hint,
            read_signal_ids,
            read_epochs,
            has_unresolved_reads,
            partial: false,
            slice,
        });
    }

    /// §10.6.2: re-evaluate expression-RHS overrides whose operands changed
    /// and write through when their value changed. Re-scan after each update
    /// so reverse-ordered dependency chains reach a fixpoint in one settle.
    /// Expressions containing non-signal reads retain the conservative prior
    /// behavior and run once per refresh.
    ///
    fn eval_override_rhs(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        slice: Option<(u32, u32, u32)>,
    ) -> Value {
        let value = self.eval_override(|sim| {
            if !Self::rhs_takes_context(rvalue) {
                sim.eval_expr(rvalue)
            } else if let Some((_, _, width)) = slice {
                sim.eval_expr_ctx(rvalue, width)
            } else {
                sim.eval_target_rhs(lvalue, rvalue)
            }
        });
        Self::apply_concat_slice(&value, slice)
    }

    /// `f`, which evaluates the right-hand side of a force or a procedural
    /// continuous assign (§10.6.1, §10.6.2), with the refresh of every such
    /// override held off until it returns. A function in the expression may
    /// store a variable, and the store settles; that settle evaluated the
    /// override again before its value was taken, and so on without end. The
    /// refresh that runs this evaluation, or the next settle, takes up what
    /// the function stored.
    pub(in crate::compiler::simulator) fn eval_override<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.override_rhs_depth += 1;
        let v = f(self);
        self.override_rhs_depth -= 1;
        v
    }

    /// §10.6.2 concat-member: fit `v` to the concat's total width and range-
    /// select the member's `[msb:lsb]` slice before applying it.
    #[inline]
    pub(super) fn apply_concat_slice(v: &Value, slice: Option<(u32, u32, u32)>) -> Value {
        match slice {
            None => v.clone(),
            Some((msb, lsb, total)) => {
                let fitted = if v.width == total {
                    v.clone()
                } else if v.is_real {
                    Value::from_real_wrapped(v.to_f64(), total.max(1))
                } else {
                    v.resize(total)
                };
                fitted.range_select(msb as usize, lsb as usize)
            }
        }
    }
    pub(in crate::compiler::simulator) fn refresh_active_forces(&mut self) {
        // Not while an override's right-hand side is evaluated
        // (`eval_override`).
        if self.active_force_exprs.is_empty() || self.override_rhs_depth > 0 {
            return;
        }
        // Nothing an armed force reads has changed since the last completed
        // pass, and no entry needs the conservative once-per-refresh re-eval
        // — skip the whole scan. Arming a new force (arm_force_expr) always
        // evaluates the expression at arm time, so a freshly armed override
        // is already current.
        if self.force_epoch_gen == self.force_refresh_done_gen && self.unresolved_force_count == 0
        {
            return;
        }
        let entry_count = self.active_force_exprs.len();
        // Reuse the scratch buffers (no fresh allocation per call — any entry
        // with an unresolved read defeats the epoch fast-exit above, so this
        // runs on every settle while such an entry is active). \"Take\" them
        // out so the loop can mutate `self` while holding the local vectors.
        let mut conservative_done = std::mem::take(&mut self.refresh_scratch_a);
        let mut evaluated = std::mem::take(&mut self.refresh_scratch_b);
        conservative_done.resize(entry_count, false);
        conservative_done.fill(false);
        evaluated.resize(entry_count, false);
        evaluated.fill(false);
        // Malformed cyclic overrides can keep changing forever. The normal
        // simulator settle loop also has a convergence limit; keep this local
        // work bounded and allow a later settle call to continue propagation.
        let budget = entry_count.saturating_mul(4).saturating_add(16);
        let mut work = 0usize;

        while work < budget {
            let mut next = None;
            for (idx, entry) in self.active_force_exprs.iter().enumerate() {
                let needs_eval = if entry.has_unresolved_reads {
                    !conservative_done[idx]
                } else {
                    entry
                        .read_signal_ids
                        .iter()
                        .zip(entry.read_epochs.iter())
                        .any(|(&id, &seen)| {
                            self.active_force_signal_epochs
                                .get(id)
                                .copied()
                                .unwrap_or(0)
                                != seen
                        })
                };
                if needs_eval {
                    next = Some(idx);
                    break;
                }
            }
            let Some(idx) = next else {
                break;
            };
            work += 1;
            self.active_force_evals += 1;
            evaluated[idx] = true;

            let (lvalue, rvalue, hint, slice, is_conservative) = {
                let entry = &self.active_force_exprs[idx];
                (
                    entry.lvalue.clone(),
                    entry.rvalue.clone(),
                    entry.hint.clone(),
                    entry.slice,
                    entry.has_unresolved_reads,
                )
            };
            if is_conservative {
                conservative_done[idx] = true;
            }
            if self.active_force_exprs[idx].partial {
                if let Some((_, Some(id))) = self.force_target(&lvalue) {
                    // The net's store in the force's scope, not that of a
                    // process the settle interrupts, whose locals may have
                    // the net's name.
                    self.refresh_partial_force_at(id, &lvalue, true, Some(hint));
                    if !is_conservative {
                        self.note_late_driver(id);
                    }
                }
                let ids = self.active_force_exprs[idx].read_signal_ids.clone();
                self.active_force_exprs[idx].read_epochs = ids
                    .iter()
                    .map(|&id| {
                        self.active_force_signal_epochs
                            .get(id)
                            .copied()
                            .unwrap_or(0)
                    })
                    .collect();
                continue;
            }
            let saved_hint = self.name_resolve_hint.borrow().clone();
            *self.name_resolve_hint.borrow_mut() = hint;
            // §10.7: re-evaluate with the target's width context so a wider
            // target keeps carry bits.
            let v = self.eval_override_rhs(&lvalue, &rvalue, slice);
            let target = self.force_target(&lvalue);
            match target {
                Some((_, Some(id))) if is_packed_id(id) => {
                    self.packed.release_forced(id);
                    self.assign_value(&lvalue, &v);
                    self.force_cell(id, v);
                }
                Some((_, Some(id))) => {
                    if self.forced_signals.get(&id) != Some(&v) {
                        self.forced_signals.remove(&id);
                        self.ctl_note_external_write(id);
                        self.assign_value(&lvalue, &v);
                        let stored = self.signal_table.get(id).cloned().unwrap_or(v);
                        self.forced_signals.insert(id, stored);
                    }
                    // §4.4.2.2: a new operand may end a loop that the late
                    // rounds stopped, though the value stays.
                    if !is_conservative {
                        self.note_late_driver(id);
                    }
                }
                Some((name, None)) => {
                    self.forced_names.remove(&name);
                    self.assign_value(&lvalue, &v);
                    self.forced_names.insert(name);
                }
                None => {}
            }
            *self.name_resolve_hint.borrow_mut() = saved_hint;

            // Snapshot after evaluation and target write. This prevents a
            // self-referential override from immediately waking itself while
            // still exposing a changed target to downstream entries.
            let ids = self.active_force_exprs[idx].read_signal_ids.clone();
            self.active_force_exprs[idx].read_epochs = ids
                .iter()
                .map(|&id| {
                    self.active_force_signal_epochs
                        .get(id)
                        .copied()
                        .unwrap_or(0)
                })
                .collect();
        }

        self.force_refresh_done_gen = self.force_epoch_gen;
        self.active_force_skips += self
            .active_force_exprs
            .iter()
            .enumerate()
            .filter(|(idx, entry)| !entry.has_unresolved_reads && !evaluated[*idx])
            .count() as u64;
        // Return the scratch buffers for reuse on the next pass.
        self.refresh_scratch_a = conservative_done;
        self.refresh_scratch_b = evaluated;
    }

    /// §10.6.1: re-evaluate expression-backed procedural continuous assigns
    /// whose operands changed. This is the layer BELOW `force`: a target
    /// that is currently forced keeps the force's value, so the re-evaluation
    /// records the fresh assign value in `proc_assign_signals` but does NOT
    /// write it through — it will drive once the force is released.
    pub(in crate::compiler::simulator) fn refresh_proc_assigns(&mut self) {
        // Not while an override's right-hand side is evaluated
        // (`eval_override`).
        if self.proc_assign_exprs.is_empty() || self.override_rhs_depth > 0 {
            return;
        }
        if self.force_epoch_gen == self.proc_assign_refresh_done_gen
            && self.unresolved_proc_assign_count == 0
        {
            return;
        }
        let entry_count = self.proc_assign_exprs.len();
        // Reuse a scratch buffer (no fresh allocation per call); a proc-assign
        // with unresolved reads defeats the fast-exit above, so this runs on
        // every settle while such an entry is active.
        let mut conservative_done = std::mem::take(&mut self.refresh_scratch_a);
        conservative_done.resize(entry_count, false);
        conservative_done.fill(false);
        let budget = entry_count.saturating_mul(4).saturating_add(16);
        let mut work = 0usize;

        while work < budget {
            let mut next = None;
            for (idx, entry) in self.proc_assign_exprs.iter().enumerate() {
                let needs_eval = if entry.has_unresolved_reads {
                    !conservative_done[idx]
                } else {
                    entry
                        .read_signal_ids
                        .iter()
                        .zip(entry.read_epochs.iter())
                        .any(|(&id, &seen)| {
                            self.active_force_signal_epochs
                                .get(id)
                                .copied()
                                .unwrap_or(0)
                                != seen
                        })
                };
                if needs_eval {
                    next = Some(idx);
                    break;
                }
            }
            let Some(idx) = next else {
                break;
            };
            work += 1;

            let conservative = self.proc_assign_exprs[idx].has_unresolved_reads;
            if conservative {
                conservative_done[idx] = true;
            }
            let (lvalue, rvalue, hint, slice) = {
                let entry = &self.proc_assign_exprs[idx];
                (
                    entry.lvalue.clone(),
                    entry.rvalue.clone(),
                    entry.hint.clone(),
                    entry.slice,
                )
            };
            let saved_hint = self.name_resolve_hint.borrow().clone();
            *self.name_resolve_hint.borrow_mut() = hint;
            // §10.7: re-evaluate with the target's width context (same rule
            // as the initial `assign`), so a wider target keeps carry bits.
            let v = self.eval_override_rhs(&lvalue, &rvalue, slice);
            let blocked = {
                // A force on this target owns the value while it is active;
                // the assign records its fresh value for when the force
                // releases. `force_active_ids` distinguishes a real force
                // from the assign's own effective override in
                // `forced_signals`.
                let target = self.force_target(&lvalue);
                target.as_ref().and_then(|(_, id)| *id).is_some_and(|id| {
                    self.force_active_ids.contains(&id)
                        || self.partial_forces.contains_key(&id)
                })
            };
            match self.force_target(&lvalue) {
                Some((_, Some(id))) => {
                    if blocked {
                        self.proc_assign_signals.insert(id, v);
                        // A force of part of the variable leaves the other
                        // bits to the assign.
                        if !self.force_active_ids.contains(&id) {
                            self.refresh_partial_force(id, &lvalue, false);
                        }
                    } else if is_packed_id(id) {
                        self.packed.release_forced(id);
                        self.proc_assign_signals.insert(id, v.clone());
                        self.assign_value(&lvalue, &v);
                        self.forced_signals.insert(id, v);
                    } else {
                        self.proc_assign_signals.insert(id, v.clone());
                        self.forced_signals.remove(&id);
                        self.ctl_note_external_write(id);
                        self.assign_value(&lvalue, &v);
                        let stored = self.signal_table.get(id).cloned().unwrap_or(v);
                        self.forced_signals.insert(id, stored);
                        // §4.4.2.2: as for a forced expression (above).
                        if !conservative {
                            self.note_late_driver(id);
                        }
                    }
                }
                Some((name, None)) => {
                    self.proc_assign_names.insert(name.clone());
                    self.forced_names.remove(&name);
                    self.assign_value(&lvalue, &v);
                    self.forced_names.insert(name);
                }
                None => {}
            }
            *self.name_resolve_hint.borrow_mut() = saved_hint;

            let ids = self.proc_assign_exprs[idx].read_signal_ids.clone();
            self.proc_assign_exprs[idx].read_epochs = self.force_read_epochs(&ids);
        }
        self.proc_assign_refresh_done_gen = self.force_epoch_gen;
        self.refresh_scratch_a = conservative_done;
    }

    /// After a `force` on a target is released, re-establish a surviving
    /// procedural continuous `assign` (the layer below the force) as the new
    /// effective override (§10.6.1/§10.6.2). `target` is the resolved key
    /// of the just-released force. If the assign has an expression RHS it is
    /// re-evaluated fresh (it kept tracking while forced but its value was
    /// not written through); a constant-RHS assign uses its stashed value.
    pub(in crate::compiler::simulator) fn reestablish_proc_assign(
        &mut self,
        target: &Option<(String, Option<usize>)>,
    ) {
        let Some((name, None)) = target else {
            // id-keyed target (below).
            return self.reestablish_proc_assign_id(target);
        };
        if self.proc_assign_names.contains(name) {
            self.forced_names.insert(name.clone());
            self.dirty_any = true;
        }
    }

    /// `reestablish_proc_assign` for signal `id`, after a release from C
    /// code; nothing when no procedural `assign` is active on it.
    pub(in crate::compiler::simulator) fn resume_proc_assign(&mut self, id: usize) {
        if self.proc_assign_signals.contains_key(&id) {
            let name = self.name_for_id(id).to_string();
            self.reestablish_proc_assign(&Some((name, Some(id))));
        }
    }

    fn reestablish_proc_assign_id(
        &mut self,
        target: &Option<(String, Option<usize>)>,
    ) {
        let Some((name, Some(id))) = target else {
            return;
        };
        let id = *id;
        // Every proc-assign is registered (even constant-RHS), carrying the
        // lvalue and rvalue needed to re-drive. For an expression-RHS the
        // assign kept tracking while forced but did not write through, so
        // re-evaluate it fresh; a constant-RHS entry resolves to the same
        // constant each time, so evaluating is equally cheap and correct.
        let entry = self.proc_assign_exprs.iter().find(|e| e.key == *name).cloned();
        if let Some(entry) = entry {
            let (lv, rv, hint, slice) = (entry.lvalue, entry.rvalue, entry.hint, entry.slice);
            let saved_hint = self.name_resolve_hint.borrow().clone();
            *self.name_resolve_hint.borrow_mut() = hint;
            // §10.7: re-evaluate with the target's width context so a wider
            // target keeps carry bits after a force releases.
            let v = self.eval_override_rhs(&lv, &rv, slice);
            *self.name_resolve_hint.borrow_mut() = saved_hint;
            self.proc_assign_signals.insert(id, v.clone());
            if is_packed_id(id) {
                self.packed.release_forced(id);
                self.assign_value(&lv, &v);
            } else {
                self.forced_signals.remove(&id);
                self.ctl_note_external_write(id);
                self.assign_value(&lv, &v);
            }
            let stored = self.signal_table.get(id).cloned().unwrap_or(v);
            self.forced_signals.insert(id, stored);
        }
        self.dirty_any = true;
    }

    /// §10.6.1, §10.6.2: no `force` and no procedural continuous `assign`
    /// is active on any signal, bit range, alias or name-keyed target, so a
    /// `release` or `deassign` has nothing to lift: a net already holds its
    /// drivers' value and a variable keeps its own. Nothing else can observe
    /// the statement either: no VPI library is loaded and no VPI callback is
    /// registered (a deposit, a cbRelease or a cbDeassign takes the full
    /// path). A `force` or `assign` that no table records was a plain write
    /// whose `release` re-arms every edge block (`untracked_override_write`),
    /// so it keeps the full path too; that changes only how many edge blocks
    /// run and are skipped, not a value. The VPI library list is read last:
    /// the flag beside it is one load, but it is the rarest reason.
    pub(in crate::compiler::simulator) fn overrides_idle(&self) -> bool {
        self.forced_signals.is_empty()
            && self.force_active_ids.is_empty()
            && self.partial_forces.is_empty()
            && self.forced_names.is_empty()
            && self.active_force_exprs.is_empty()
            && self.proc_assign_signals.is_empty()
            && self.proc_assign_names.is_empty()
            && self.proc_assign_exprs.is_empty()
            && !self.packed.any_forced()
            && self.sticky_net_deposits.is_empty()
            && !self.untracked_override_write
            && self.vpi_cb_mask == 0
            && !crate::compiler::simulator::run_options::vpi_libs_configured()
    }

    /// §10.6.1, §10.6.2: whether `stmt` is a `release` or `deassign` with
    /// nothing to do, lifting nothing and evaluating nothing: no override is
    /// active anywhere and its indices only read. `exec_statement`'s release
    /// arm returns at once when this holds, and compiled code asks it before
    /// handing such a statement to the interpreter (`StmtFallback`), whose
    /// set-up cost more than the test. Counted in `[PROF] release_noop_skips`,
    /// unless a flag that stops `exec_statement` before its release arm is
    /// set.
    #[inline]
    pub(in crate::compiler::simulator) fn skip_idle_release(&mut self, stmt: &Statement) -> bool {
        let StatementKind::ProceduralContinuous(pc) = &stmt.kind else {
            return false;
        };
        let (ProceduralContinuous::Release(lv) | ProceduralContinuous::Deassign(lv)) = pc else {
            return false;
        };
        if !self.overrides_idle() || !Self::release_indices_pure(lv) {
            return false;
        }
        if !(self.finished
            || self.time > self.max_time
            || self.break_flag
            || self.continue_flag
            || self.return_flag
            || self.self_suspend_pending)
        {
            self.release_noop_skips += 1;
        }
        true
    }

    /// §38.34, §10.6.2: a force from C of bits `lsb..lsb + width` of `id`
    /// (a handle to a select) holds those bits only, as a `force` of the
    /// select does, and replaces a force of those bits under the net's other
    /// names, leaving their other bits forced (§23.3.3.7). It records the
    /// part force and gives the value to publish: the signal as it is, with
    /// those bits set. `None` when `id` has no lvalue that leads back to it.
    pub(in crate::compiler::simulator) fn c_force_bits(
        &mut self,
        id: usize,
        (lsb, width): (u32, u32),
        value: &Value,
    ) -> Option<Value> {
        self.in_root_scope(|sim| {
            let base = sim.c_force_base(id)?;
            let v = value.resize(width);
            let lit = Self::bits_literal(&v, base.span);
            sim.add_part_force_piece((id, base.clone(), lsb, width), &lit, None, Some(v.clone()));
            sim.arm_partial_force(id, &base);
            // §10.6.2: an operand of a driver written and not settled yet,
            // or put off by the settle after a process's store (#35), makes
            // the force just armed due at the settle.
            let (written, put_off) = (&sim.dirty_signals, &sim.deferred_proc_seen);
            let unsettled = |r: &usize| {
                let held = put_off.get(r >> 6).map_or(0, |w| (w >> (r & 63)) & 1);
                held != 0 || written.get(*r) == Some(&true)
            };
            if let Some(e) = sim.active_force_exprs.last_mut()
                && e.read_signal_ids.iter().any(unsettled)
            {
                for n in e.read_epochs.iter_mut() {
                    *n = n.wrapping_sub(1);
                }
                sim.force_epoch_gen = sim.force_epoch_gen.wrapping_add(1);
            }
            sim.prune_partial_pieces(id);
            sim.release_peer_bits(id, lsb, width);
            let bits: Vec<_> = (0..sim.signal_widths[id] as u32)
                .map(|i| (lsb..lsb + width).contains(&i).then(|| (0, i - lsb)))
                .collect();
            let now = sim.signal_table[id].clone();
            let merged = sim.pin_forced_bits(&base, now, &bits, &[Some(v)]);
            // §6.11: a 2-state signal holds no x or z.
            Some(sim.fit_value_to_signal(id, &merged))
        })
    }

    /// §38.34, §10.6.2: the release from C of bits `lsb..lsb + width` of
    /// `id`, and of those bits under the net's other names (§23.3.3.7),
    /// leaving the other bits forced. `Some(true)` when the caller is to
    /// release `id` whole instead: no other bit of it stays forced, and
    /// either nothing forced it, so its drivers run again over a deposit, or
    /// nothing drives it, so it keeps its value, a deposit included
    /// (§38.34). `None` when `id` has no lvalue that leads back to it.
    pub(in crate::compiler::simulator) fn c_release_bits(
        &mut self,
        id: usize,
        (lsb, width): (u32, u32),
    ) -> Option<bool> {
        self.in_root_scope(|sim| {
            let base = sim.c_force_base(id)?;
            let outside = |i: usize| !(lsb..lsb + width).contains(&(i as u32));
            let held = match sim.partial_forces.get(&id) {
                Some(pf) => pf
                    .bits
                    .iter()
                    .enumerate()
                    .any(|(i, b)| b.is_some() && outside(i)),
                None => sim.force_active_ids.contains(&id) && width < sim.signal_widths[id] as u32,
            };
            let forced = sim.partial_forces.contains_key(&id) || sim.force_active_ids.contains(&id);
            let whole = !held && (!forced || sim.comb_writers_of(id).is_empty());
            if !whole {
                sim.release_partial((id, base, lsb, width));
            }
            sim.release_peer_bits(id, lsb, width);
            Some(whole)
        })
    }

    /// Release bits `lsb..lsb + width` of a force under each other name a
    /// port gives the net `id` (§23.3.3.7).
    fn release_peer_bits(&mut self, id: usize, lsb: u32, width: u32) {
        let peers = crate::compiler::simulator::vpi_api::port_net_peers(self, id);
        for &peer in peers.iter().flat_map(|p| p.iter()) {
            if peer != id
                && (self.partial_forces.contains_key(&peer)
                    || self.force_active_ids.contains(&peer))
                && let Some(pb) = self.c_force_base(peer)
            {
                self.release_partial((peer, pb, lsb, width));
            }
        }
    }

    /// Run `run` in the scope of the design's top, as a call from C names
    /// its objects (§38.3): without the caller's local and formal frames or
    /// its scope hint, so a name the caller also declares means the
    /// design's own.
    fn in_root_scope<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        let ctx = self.take_process_context();
        let hint = self.name_resolve_hint.replace(None);
        let scope = self.activation_scope.replace(None);
        let out = run(self);
        self.activation_scope.replace(scope);
        self.name_resolve_hint.replace(hint);
        self.restore_process_context(ctx);
        out
    }

    /// The lvalue of the whole of `id`, a signal or an element of a fixed
    /// unpacked array (`m[2]`, `m[1][2]`), if `force_target` takes it back
    /// to `id`.
    fn c_force_base(&mut self, id: usize) -> Option<Expression> {
        let name = self.name_for_id(id).to_string();
        let ident = crate::compiler::simulator::vpi_model::ident_expr;
        let span = crate::ast::Span::dummy();
        // An element of an array of one dimension or more (`m[1][2]`): the
        // array's name, then each index.
        let (mut array, mut indices) = (name.as_str(), Vec::new());
        while let Some((head, idx)) = array.strip_suffix(']').and_then(|n| n.rsplit_once('[')) {
            indices.push(idx.parse().ok()?);
            array = head;
        }
        let base = indices.into_iter().rev().fold(ident(array), |expr, i| {
            let index = Box::new(Self::int_lit_expr(i, span));
            Expression::new(
                ExprKind::Index {
                    expr: Box::new(expr),
                    index,
                },
                span,
            )
        });
        matches!(self.force_target(&base), Some((_, Some(t))) if t == id).then_some(base)
    }

    /// The lvalue of the whole of `id` under its own name, found in the
    /// design's scope (`c_force_base`).
    pub(in crate::compiler::simulator) fn rooted_base(&mut self, id: usize) -> Option<Expression> {
        self.in_root_scope(|sim| sim.c_force_base(id))
    }

    /// Run `f` in the design's scope under hint `at` when it is `Some`,
    /// else in the caller's.
    fn in_scope_of<T>(&mut self, at: Option<&Option<String>>, f: impl FnOnce(&mut Self) -> T) -> T {
        let Some(hint) = at else {
            return f(self);
        };
        let hint = hint.clone();
        self.in_root_scope(|sim| {
            *sim.name_resolve_hint.borrow_mut() = hint;
            f(sim)
        })
    }

    /// Whether a comb entry writes `id`, also in a settle.
    fn net_has_driver(&mut self, id: usize) -> bool {
        !self.comb_writers_in_view(id).is_empty()
    }

    /// The comb entries: a settle holds them in its own view
    /// (`settle_entries_view`), the table otherwise.
    fn comb_entries_view(&self) -> &[CombEntry] {
        let (p, n) = self.settle_entries_view;
        if p.is_null() || n == 0 {
            return &self.comb_entries;
        }
        // SAFETY: the settle published the taken vector's buffer, which is
        // heap-stable and outlives this call (restored before it returns).
        unsafe { std::slice::from_raw_parts(p, n) }
    }

    /// The comb entries that write `id`, in order, as indices into
    /// `comb_entries_view`. In a settle the writers index is built from its
    /// view once when it was not built for those entries.
    fn comb_writers_in_view(&mut self, id: usize) -> Vec<usize> {
        let n = self.settle_entries_view.1;
        if self.settle_entries_view.0.is_null() || n == 0 {
            return self.comb_writers_of(id);
        }
        if self
            .comb_writer_index
            .as_ref()
            .is_none_or(|(len, _)| *len != n)
        {
            let index = Self::comb_writer_index_of(self.comb_entries_view());
            self.comb_writer_index = Some((n, index));
        }
        self.comb_writer_index
            .as_ref()
            .and_then(|(_, index)| index.get(&id))
            .map(|writers| writers.iter().map(|&e| e as usize).collect())
            .unwrap_or_default()
    }

    /// §10.6.2 `release` / §10.6.1 `deassign` of `target` (the name and table
    /// slot `force_target` resolved, if any).
    pub(in crate::compiler::simulator) fn release_override(
        &mut self,
        target: Option<(&str, Option<usize>)>,
    ) {
        if let Some((name, id)) = target {
            // §10.6.2. Releasing a net without a force must leave any
            // deposit intact, even when a different signal is forced.
            let was_forced = self.forced_names.contains(name)
                || id.is_some_and(|id| self.forced_signals.contains_key(&id)
                    || self.force_active_ids.contains(&id) || self.partial_forces.contains_key(&id));
            if let Some(id) = id {
                self.partial_forces.remove(&id);
                self.force_active_ids.remove(&id);
            }
            self.forced_names.remove(name);
            self.remove_active_force_expr(name);
            if let Some(id) = id.filter(|&id| is_packed_id(id)) {
                // A packed-arena cell is always a variable: it keeps the
                // forced value and takes ordinary stores again (§10.6.2).
                self.packed.release_forced(id);
            } else if let Some(id) = id {
                self.forced_signals.remove(&id);
                self.ctl_note_external_write(id);
                // §10.6.2: a variable written only by procedural blocks
                // (`always_comb`, `always @*`) keeps the forced value until
                // the next procedural assignment to it; it is not
                // recomputed by the release itself.
                let writers = self.comb_writers_of(id);
                let procedural_only = !writers.is_empty()
                    && !self.cont_driven.contains(&id)
                    && writers
                        .iter()
                        .all(|&e| Self::comb_entry_is_procedural(&self.comb_entries[e]));
                if procedural_only {
                    self.invalidate_edge_blocks_for_release(Some(id));
                    self.dirty_any = true;
                    return;
                }
                // Re-evaluate continuous drivers (nets). For a variable no
                // comb entry writes it, so the scan finds nothing and the
                // value is retained. §10.6.2: the release re-evaluates the
                // signal's own drivers only (below); marking their inputs
                // changed also re-ran every other process reading them. A
                // release inside a settle or an edge block still marks them.
                let eager = !self.settling && !self.in_edge_block && !self.comb_entries.is_empty();
                if eager {
                    self.packed_array_copy_values
                        .retain(|&(dst, _), _| dst != id);
                } else {
                    self.redrive_released_signal(id);
                }
                // A NET with no continuous driver has nothing to re-drive it
                // after a release, so it falls back to its natural undriven
                // value (`z`, or the 0/1 pull of a tri0/tri1) — §6.6.1/§10.6.2.
                // What reads the net takes that value too.
                if was_forced && let Some(default) = self.net_undriven_value(id) {
                    if self.signal_table[id] != default {
                        self.mark_dirty_id(id);
                    }
                    write_sig!(self, id, default);
                }
                // The net takes its drivers' value at once: the reference
                // reads the driven value in the statement after `release`.
                if eager {
                    let drivers: Vec<CombEntry> = self
                        .comb_writers_of(id)
                        .into_iter()
                        .map(|eidx| self.comb_entries[eidx].clone())
                        .collect();
                    for entry in &drivers {
                        self.eval_released_comb_entry(entry);
                    }
                }
            }
        }
        // A released signal that is a gateable flop's output (`q` in
        // `always @(posedge clk) q<=d`) may no longer equal its data input —
        // the force broke the "Q provably unchanged" invariant the EVENT_EDGE
        // skip relies on. Re-arm the affected flop(s) so the next edge
        // actually re-fires and re-drives the released output, instead of
        // being skipped for "no data change" and leaving Q stuck at the forced
        // value. Normally only the blocks whose clock/data/output depends on
        // the released signal need it; when that dependency can't be bounded
        // precisely (settling, legacy mode, unresolved target) it falls back
        // to a one-shot re-fire of all flops.
        self.invalidate_edge_blocks_for_release(target.and_then(|(_, id)| id));
        self.dirty_any = true;
    }

    /// The names of the net `id` belongs to (§23.3.3.7) when a force holds
    /// it under one of them; empty for a variable or a net nothing forces.
    pub(in crate::compiler::simulator) fn forced_net_names(&mut self, id: usize) -> Rc<[usize]> {
        let names = crate::compiler::simulator::vpi_api::port_net_peers(self, id)
            .unwrap_or_else(|| {
                let net = self.module.nets.contains(self.name_for_id(id))
                    || self.net_undriven_value(id).is_some();
                net.then_some(id).into_iter().collect()
            });
        if names.iter().any(|n| self.forced_signals.contains_key(n)) {
            names
        } else {
            Rc::from([])
        }
    }

    /// §10.6.2, §38.34: after a release from C of a net that a force held,
    /// give each of its `names` (`forced_net_names`) the value of its
    /// drivers, or the undriven value when it has none (§6.6.1), at once. A name
    /// re-driven while another was still forced took the forced value, so
    /// the drivers of every name run, in order, until a pass changes
    /// nothing: one pass per name at most.
    pub(in crate::compiler::simulator) fn redrive_net_names(&mut self, names: &[usize]) {
        // A settle has the entry table taken out, so a driven net looks
        // undriven here; `pending_release_ids` re-drives it after the pass.
        if self.settling {
            return;
        }
        for &name in names {
            if !self.forced_signals.contains_key(&name)
                && let Some(value) = self.net_undriven_value(name)
            {
                write_sig!(self, name, value);
                self.mark_dirty_id(name);
                self.dirty_any = true;
            }
        }
        if self.in_edge_block || self.comb_entries.is_empty() {
            return;
        }
        for _ in 0..names.len() {
            let mut changed = false;
            for &name in names {
                if self.forced_signals.contains_key(&name) {
                    continue;
                }
                let before = self.signal_table[name].clone();
                let drivers: Vec<CombEntry> = self
                    .comb_writers_of(name)
                    .into_iter()
                    .map(|eidx| self.comb_entries[eidx].clone())
                    .collect();
                for entry in &drivers {
                    self.eval_released_comb_entry(entry);
                }
                changed |= self.signal_table[name] != before;
            }
            if !changed {
                break;
            }
        }
    }

    /// §6.6.1, §38.34. When the final selected force is lifted, restore
    /// only the released lanes. Other lanes may still hold deposits.
    pub(in crate::compiler::simulator) fn restore_undriven_bits(
        &mut self,
        names: &[usize],
        (lsb, width): (u32, u32),
    ) {
        for &id in names {
            if !self.forced_signals.contains_key(&id)
                && let Some(default) = self.net_undriven_value(id)
            {
                let mut value = self.signal_table[id].clone();
                value.copy_bits_from(lsb as usize, &default, lsb as usize, width as usize);
                if value != self.signal_table[id] {
                    write_sig!(self, id, value);
                    self.mark_dirty_id(id);
                    self.dirty_any = true;
                }
            }
        }
    }

    /// The value of net `id` when no continuous assignment drives it: `z`,
    /// or the 0 or 1 of a tri0 or tri1 (§6.6.1). `None` when something
    /// drives it, or when `id` is a variable.
    fn net_undriven_value(&mut self, id: usize) -> Option<Value> {
        if is_packed_id(id) || self.net_has_driver(id) {
            return None;
        }
        self.signal_default_values.get(id).cloned().flatten()
    }

    /// Re-arm edge-block snapshots that a §10.6.2 `release` may have
    /// invalidated. The released signal's value changed outside normal edge
    /// processing, breaking the "Q provably unchanged" EVENT_EDGE skip
    /// invariant for any flop whose clock, data-input, or output depends on it
    /// (directly or via combinational logic). Invalidate exactly those blocks
    /// (bounded comb-fanout BFS) instead of every block in the design;
    /// waterfall to a full flood whenever the dependency can't be bounded
    /// precisely (`target` unresolved, packed cell, settling, legacy
    /// non-armed-edge mode, or the fanout budget overflows).
    pub(in crate::compiler::simulator) fn invalidate_edge_blocks_for_release(
        &mut self,
        released_id: Option<usize>,
    ) {
        if self.edge_block_snap_valid.is_empty() && self.edge_block_armed.is_empty() {
            // No edge block to re-arm: an untracked override write has
            // nothing left to undo.
            self.untracked_override_write = false;
            return;
        }
        let must_flood = released_id.is_none()
            || released_id.is_some_and(is_packed_id)
            || !self.armed_edge
            || self.settling
            || (self.comb_dep_offsets.is_empty() && !self.comb_entries.is_empty());
        if must_flood {
            self.flood_edge_blocks();
            return;
        }
        let Some(id) = released_id else {
            self.flood_edge_blocks();
            return;
        };
        // Bounded combinational-fanout closure seeded with `id` plus any fused
        // region outputs that write it (region fusion drops internal links from
        // `comb_dep_offsets`).
        const MAX_FANOUT: usize = 4096;
        let mut visited: HashSet<usize> = HashSet::default();
        let mut queue: Vec<usize> = Vec::new();
        let push = |s: usize, visited: &mut HashSet<usize>, queue: &mut Vec<usize>| -> bool {
            if visited.insert(s) {
                if visited.len() > MAX_FANOUT {
                    return false;
                }
                queue.push(s);
            }
            true
        };
        if !push(id, &mut visited, &mut queue) {
            self.flood_edge_blocks();
            return;
        }
        for eidx in self.comb_writers_of(id) {
            let ws = self.comb_entries[eidx].cold.write_signal_ids.clone();
            for w in ws {
                if !push(w as usize, &mut visited, &mut queue) {
                    self.flood_edge_blocks();
                    return;
                }
            }
        }
        let mut head = 0usize;
        while head < queue.len() {
            let sid = queue[head];
            head += 1;
            if head >= MAX_FANOUT {
                self.flood_edge_blocks();
                return;
            }
            if sid + 1 < self.comb_dep_offsets.len() {
                let lo = self.comb_dep_offsets[sid] as usize;
                let hi = self.comb_dep_offsets[sid + 1] as usize;
                for k in lo..hi {
                    let eidx = self.comb_dep_entries[k] as usize;
                    let ws = self.comb_entries[eidx].cold.write_signal_ids.clone();
                    for w in ws {
                        if !push(w as usize, &mut visited, &mut queue) {
                            self.flood_edge_blocks();
                            return;
                        }
                    }
                }
            }
        }
        let mut to_invalidate: Vec<usize> = Vec::new();
        for sid in visited {
            // 1. Edge blocks SENSITIVE to this signal (clock/reset/event terms).
            if sid < self.sig_to_edge_pos.len() {
                let pos = self.sig_to_edge_pos[sid];
                if pos >= 0 {
                    if let Some(fanout) = self.edge_blocks_by_sig.get(pos as usize) {
                        for chunk in [
                            &fanout.posedge,
                            &fanout.negedge,
                            &fanout.anyedge,
                            &fanout.lsbedge,
                        ] {
                            to_invalidate.extend(chunk.iter().map(|&bi| bi as usize));
                        }
                    }
                }
            }
            // 2. Gateable blocks reading this signal as data / arm-only element.
            if (sid >> 6) < self.armed_input_bitmap.len()
                && (self.armed_input_bitmap[sid >> 6] >> (sid & 63)) & 1 != 0
            {
                let (lo, hi, _) = self.armed_input_ranges[sid];
                to_invalidate
                    .extend(self.armed_input_blocks[lo as usize..hi as usize].iter().map(|&b| b as usize));
            }
            // 3. Gateable blocks WRITING this signal (a flop output forced then
            //    released retains its forced value until the next edge re-drives it).
            if let Ok(sid32) = u32::try_from(sid) {
                let start = self.edge_block_write_pairs.partition_point(|&(w, _)| w < sid32);
                for idx in start..self.edge_block_write_pairs.len() {
                    let (w, bi) = self.edge_block_write_pairs[idx];
                    if w != sid32 {
                        break;
                    }
                    to_invalidate.push(bi as usize);
                }
            }
        }
        for bi in to_invalidate {
            self.invalidate_edge_block(bi);
        }
    }

    /// Re-arm every edge block. That also undoes what any untracked
    /// override write so far broke, so a later `release` of one has nothing
    /// more to re-arm (`untracked_override_write`).
    fn flood_edge_blocks(&mut self) {
        self.untracked_override_write = false;
        self.edge_block_snap_valid
            .iter_mut()
            .for_each(|v| *v = false);
        self.edge_block_armed
            .iter_mut()
            .for_each(|v| *v |= EDGE_ARMED);
    }

    #[inline]
    fn invalidate_edge_block(&mut self, bi: usize) {
        if bi < self.edge_block_snap_valid.len() {
            self.edge_block_snap_valid[bi] = false;
        }
        if bi < self.edge_block_armed.len() {
            self.edge_block_armed[bi] |= EDGE_ARMED;
        }
    }

    /// IEEE 1800-2023 §10.6.2: a constant bit- or part-select of a whole
    /// net or variable (`w[0]`, `w[7:6]`, `w[i +: 2]`), a member of a
    /// packed struct (`w.a`, `u.o.hdr.v`), a select of such a member
    /// (`w.a[1]`), or a select into more than one packed dimension
    /// (`m[1]`, `m[1][2:1]`): the storage's id, its base expression, and the
    /// physical (lo bit, width) selected.
    pub(in crate::compiler::simulator) fn force_select_range(
        &mut self,
        lv: &Expression,
    ) -> Option<(usize, Expression, u32, u32)> {
        // §10.6.2: the selects are taken when the force or release runs: an
        // index that calls a function is evaluated once, here, and the
        // select is looked up with its value.
        let fixed = self.force_fixed_selects(lv);
        let lv = fixed.as_ref().unwrap_or(lv);
        if let Some(sel) = self.force_indexed_member_select(lv) {
            return Some(sel);
        }
        if let Some(sel) = self.force_vector_select(lv) {
            return Some(sel);
        }
        if matches!(
            lv.kind,
            ExprKind::Index { .. } | ExprKind::RangeSelect { .. } | ExprKind::MemberAccess { .. }
        ) && let Some(sel) = self
            .force_member_dims_select(lv)
            .or_else(|| self.force_packed_select(lv))
        {
            return Some(sel);
        }
        self.force_port_whole(lv)
    }

    /// The id of `lv` when it names a whole signal and `sel`, its part
    /// force selection, holds all of its bits: a port that a collapsed
    /// connection shares with a variable (`force_port_whole`), which reports
    /// the callbacks of a whole force or release (§38.36.1).
    pub(in crate::compiler::simulator) fn whole_part_target(
        &mut self,
        lv: &Expression,
        sel: &(usize, Expression, u32, u32),
    ) -> Option<usize> {
        let (_, Some(id)) = self.force_target(lv)? else {
            return None;
        };
        (id == sel.0 && sel.2 == 0 && sel.3 == self.signal_widths[id]).then_some(id)
    }

    /// `force_select_range`, and for a part-select partly outside the
    /// declared range its part inside (`force_select_in_range`) with the
    /// offset of that part among the select's bits and the select's width.
    pub(in crate::compiler::simulator) fn force_select_part(
        &mut self,
        lv: &Expression,
    ) -> Option<((usize, Expression, u32, u32), Option<(u32, u32)>)> {
        let fixed = self.force_fixed_selects(lv);
        let lv = fixed.as_ref().unwrap_or(lv);
        if let Some(sel) = self.force_select_range(lv) {
            return Some((sel, None));
        }
        let (sel, skip, full) = self.force_select_in_range(lv)?;
        Some((sel, Some((skip, full))))
    }

    /// The bits of the value that the `width` bits a part force holds take
    /// (`force_partial_slice`'s `slice`): those of a concatenation member
    /// (`slice`), narrowed to the part of the select inside the range
    /// (`clip`, from `force_select_part`).
    pub(in crate::compiler::simulator) fn clip_force_slice(
        slice: Option<(u32, u32, u32)>,
        clip: Option<(u32, u32)>,
        width: u32,
    ) -> Option<(u32, u32, u32)> {
        let last = |lsb: u32| lsb + width.max(1) - 1;
        match (slice, clip) {
            (s, None) => s,
            (Some((_, lsb, total)), Some((skip, _))) => Some((last(lsb + skip), lsb + skip, total)),
            (None, Some((skip, full))) => Some((last(skip), skip, full)),
        }
    }

    /// §11.5.1: a part-select partly outside the declared range writes only
    /// its bits inside the range, and a force of it holds only those:
    /// `force v[9:6] = e` for a `logic [7:0] v` holds v[7:6] at bits [1:0]
    /// of `e`. The part inside the range (as `force_select_range` gives
    /// it), the offset of its first bit among the select's bits, and the
    /// select's width. Its elements are looked up one at a time; `None`
    /// when none is in the range or they are not one run of bits.
    fn force_select_in_range(
        &mut self,
        lv: &Expression,
    ) -> Option<((usize, Expression, u32, u32), u32, u32)> {
        let ExprKind::RangeSelect(sel) = &lv.kind else {
            return None;
        };
        let (expr, kind) = (&sel.expr, &sel.kind);
        let (l, r) = (self.force_index(&sel.left)?, self.force_index(&sel.right)?);
        let (first, last) = match kind {
            RangeKind::Constant => (l.min(r), l.max(r)),
            RangeKind::IndexedUp if r > 0 => (l, l.checked_add(r - 1)?),
            RangeKind::IndexedDown if r > 0 => (l.checked_sub(r - 1)?, l),
            _ => return None,
        };
        let count = u32::try_from(last.checked_sub(first)?.checked_add(1)?)
            .ok()
            .filter(|&n| n <= 1 << 12)?;
        let elem = |sim: &mut Self, lab: i64| {
            let index = Expression::new(
                ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                    size: Some(64),
                    signed: true,
                    base: crate::ast::expr::NumberBase::Decimal,
                    value: lab.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(Some((lab as u64, 0, 64))),
                })),
                lv.span,
            );
            let e = Expression::new(
                ExprKind::Index {
                    expr: expr.clone(),
                    index: Box::new(index),
                },
                lv.span,
            );
            sim.force_select_range(&e)
        };
        let mut found = Vec::new();
        for k in 0..count {
            if let Some(sel) = elem(self, first + i64::from(k)) {
                found.push((k, sel));
            }
        }
        let (k0, (id, base, lo0, ew)) = found.first().cloned()?;
        // Whether the stored bits rise with the label (a descending range).
        let up = match found.get(1) {
            Some((_, (_, _, lo1, _))) => *lo1 > lo0,
            None => {
                let lab = first + i64::from(k0);
                if let Some((_, _, lo, _)) = elem(self, lab - 1) {
                    lo0 > lo
                } else {
                    let (_, _, lo, _) = elem(self, lab + 1)?;
                    lo > lo0
                }
            }
        };
        let n = u32::try_from(found.len()).ok()?;
        for (j, (k, (i, _, lo, w))) in (0u32..).zip(&found) {
            let want = if up {
                lo0 + j * ew
            } else {
                lo0.checked_sub(j * ew)?
            };
            if *k != k0 + j || *i != id || *w != ew || *lo != want {
                return None;
            }
        }
        let lo = if up { lo0 } else { lo0 - (n - 1) * ew };
        let skip = if up { k0 * ew } else { (count - k0 - n) * ew };
        Some(((id, base, lo, n * ew), skip, count * ew))
    }

    /// `lv` with each index that is not a literal evaluated once, now, and
    /// replaced by its value (`freeze_select_indices`), or by an x when it
    /// is x or z, in each member of a concatenation too; `None` when every
    /// index is a literal. §10.6.2: the statement picks the bits it forces
    /// or releases when it runs; a later change of a variable in an index
    /// moves neither the force nor its release. An x or z index selects
    /// nothing (§11.5.1), which `force_index_xz` then tells.
    pub(in crate::compiler::simulator) fn force_fixed_selects(
        &mut self,
        lv: &Expression,
    ) -> Option<Expression> {
        if let ExprKind::Concatenation(parts) = &lv.kind {
            let mut fixed = false;
            let parts = parts
                .iter()
                .map(|p| match self.force_fixed_selects(p) {
                    Some(e) => {
                        fixed = true;
                        e
                    }
                    None => p.clone(),
                })
                .collect();
            return fixed.then(|| Expression::new(ExprKind::Concatenation(parts), lv.span));
        }
        let literal = |e: &Expression| matches!(e.kind, ExprKind::Number(_));
        if Self::select_indices_all(lv, literal) {
            return None;
        }
        let mut bad = false;
        Some(self.freeze_select_indices_but(lv, &mut bad, literal))
    }

    /// Whether evaluating each index of the `release` or `deassign` target
    /// `lv` only gives its value (`index_is_pure`), in each member of a
    /// concatenation and in the selects of a hierarchical name too.
    pub(in crate::compiler::simulator) fn release_indices_pure(lv: &Expression) -> bool {
        match &lv.kind {
            ExprKind::Concatenation(parts) => parts.iter().all(Self::release_indices_pure),
            ExprKind::Index { expr, index } => {
                Self::index_is_pure(index) && Self::release_indices_pure(expr)
            }
            ExprKind::RangeSelect(r) => {
                Self::index_is_pure(&r.left)
                    && Self::index_is_pure(&r.right)
                    && Self::release_indices_pure(&r.expr)
            }
            ExprKind::MemberAccess(m) => Self::release_indices_pure(&m.expr),
            ExprKind::Paren(expr) => Self::release_indices_pure(expr),
            _ => Self::index_is_pure(lv),
        }
    }

    /// Whether `rv`, the right-hand side of a force, is its target `lv`
    /// written again: the same path and the same selects, with parentheses
    /// ignored. A select with a call or an increment in it, or any operand
    /// but names, literals and operators, makes it another expression.
    pub(in crate::compiler::simulator) fn same_target_expr(
        lv: &Expression,
        rv: &Expression,
    ) -> bool {
        fn strip(mut e: &Expression) -> &Expression {
            while let ExprKind::Paren(inner) = &e.kind {
                e = inner;
            }
            e
        }
        let same = |x: &Expression, y: &Expression| Self::same_target_expr(x, y);
        match (&strip(lv).kind, &strip(rv).kind) {
            (ExprKind::Ident(x), ExprKind::Ident(y)) => {
                x.root == y.root
                    && x.module_scoped == y.module_scoped
                    && x.path.len() == y.path.len()
                    && x.path.iter().zip(&y.path).all(|(p, q)| {
                        p.name.name == q.name.name
                            && p.selects.len() == q.selects.len()
                            && p.selects.iter().zip(&q.selects).all(|(s, t)| same(s, t))
                    })
            }
            (ExprKind::Number(x), ExprKind::Number(y)) => {
                use crate::ast::expr::NumberLiteral as N;
                match (&**x, &**y) {
                    (
                        N::Integer {
                            size,
                            signed,
                            base,
                            value,
                            ..
                        },
                        N::Integer {
                            size: size2,
                            signed: signed2,
                            base: base2,
                            value: value2,
                            ..
                        },
                    ) => size == size2 && signed == signed2 && base == base2 && value == value2,
                    (N::UnbasedUnsized(c), N::UnbasedUnsized(d)) => c == d,
                    _ => false,
                }
            }
            (
                ExprKind::Index { expr, index },
                ExprKind::Index {
                    expr: e2,
                    index: i2,
                },
            ) => same(expr, e2) && same(index, i2),
            (ExprKind::RangeSelect(a), ExprKind::RangeSelect(b)) => {
                a.kind == b.kind
                    && same(&a.expr, &b.expr)
                    && same(&a.left, &b.left)
                    && same(&a.right, &b.right)
            }
            (ExprKind::MemberAccess(a), ExprKind::MemberAccess(b)) => {
                a.member.name == b.member.name && same(&a.expr, &b.expr)
            }
            (
                ExprKind::Unary { op, operand },
                ExprKind::Unary {
                    op: o2,
                    operand: e2,
                },
            ) => {
                use crate::ast::expr::UnaryOp as U;
                op == o2
                    && !matches!(
                        op,
                        U::PreIncr
                            | U::PreDecr
                            | U::PostIncr
                            | U::PostDecr
                            | U::HashHash
                            | U::SEventually
                            | U::SAlways
                    )
                    && same(operand, e2)
            }
            (
                ExprKind::Binary { op, left, right },
                ExprKind::Binary {
                    op: o2,
                    left: l2,
                    right: r2,
                },
            ) => op == o2 && same(left, l2) && same(right, r2),
            _ => false,
        }
    }

    /// Whether `keep` accepts every index of the select target `lv`.
    pub(in crate::compiler::simulator) fn select_indices_all(lv: &Expression, keep: fn(&Expression) -> bool) -> bool {
        match &lv.kind {
            ExprKind::Index { expr, index } => keep(index) && Self::select_indices_all(expr, keep),
            ExprKind::RangeSelect(r) => {
                keep(&r.left) && keep(&r.right) && Self::select_indices_all(&r.expr, keep)
            }
            ExprKind::MemberAccess(m) => Self::select_indices_all(&m.expr, keep),
            ExprKind::Paren(expr) => Self::select_indices_all(expr, keep),
            _ => true,
        }
    }

    /// §11.5.1, §7.4.6: whether an index of the select `lv` is x or z: the
    /// select is then of nothing, and a force or a release of it does
    /// nothing. The indices are plain (`force_fixed_selects` has run), so
    /// they are evaluated again without effect.
    pub(in crate::compiler::simulator) fn force_index_xz(&mut self, lv: &Expression) -> bool {
        let mut cur = lv;
        loop {
            cur = match &cur.kind {
                ExprKind::Index { expr, index } => {
                    if self.eval_expr(index).has_xz() {
                        return true;
                    }
                    expr
                }
                ExprKind::RangeSelect(r) => {
                    if self.eval_expr(&r.left).has_xz() || self.eval_expr(&r.right).has_xz() {
                        return true;
                    }
                    &r.expr
                }
                ExprKind::MemberAccess(m) => &m.expr,
                ExprKind::Paren(expr) => expr,
                _ => return false,
            };
        }
    }

    /// The value of the select index `e`, or `None` when it is x or z: such
    /// an index selects nothing (§11.5.1), where `to_i64` reads it as 0.
    fn force_index(&mut self, e: &Expression) -> Option<i64> {
        let v = self.eval_expr(e);
        if v.has_xz() {
            return None;
        }
        v.to_i64()
    }

    /// §10.6.2, §23.3.3: a whole net that a collapsed port connection shares
    /// with a variable (`port_net_over_variable`) is forced as a part force
    /// of all its bits, so the variable's stores are kept for its release.
    fn force_port_whole(&mut self, lv: &Expression) -> Option<(usize, Expression, u32, u32)> {
        if !matches!(lv.kind, ExprKind::Ident(_) | ExprKind::MemberAccess { .. }) {
            return None;
        }
        let (name, Some(id)) = self.force_target(lv)? else {
            return None;
        };
        if is_packed_id(id)
            || id >= self.signal_widths.len()
            || !self.force_net_like(&name)
            || !self.part_forceable(&name, id)
            || !self.port_net_over_variable(id)
        {
            return None;
        }
        Some((id, lv.clone(), 0, self.signal_widths[id]))
    }

    /// §23.2.2.3, §23.3.3: whether `name` is driven as a net is: a net, or
    /// an input or inout port, which its connection drives. That holds for
    /// a port declared with a typedef, a struct, an enum or a type
    /// parameter, which the net table leaves out, and for an `input var`
    /// port, a variable its connection drives continuously, which a
    /// release gives the driver's value back (§10.6.2).
    fn force_net_like(&self, name: &str) -> bool {
        self.module.nets.contains(name)
            || matches!(
                self.vpi_port_directions.get(name),
                Some(PortDirection::Input | PortDirection::Inout)
            )
    }

    /// §6.5: whether the net `name` a force names reaches a variable's
    /// storage: another pass aliased the net onto the variable (the buffer
    /// pass folds `assign i.u.d = i.s` into `i.s`), so `id` is the
    /// variable's. A part force of it then holds against the variable's
    /// stores, and the variable's procedural writers are not the net's
    /// drivers: a refresh that ran one would store into the forced id.
    fn net_on_variable_storage(&self, id: usize, name: Option<&str>) -> bool {
        let Some(name) = name else {
            return false;
        };
        self.force_net_like(name)
            && self
                .name_opt(id)
                .is_some_and(|n| n != name && !n.contains('[') && !self.force_net_like(n))
    }

    /// §23.3.3: whether `id` is the storage a collapsed port connection
    /// shares between a net and a variable (`leaf u(.d(v))` for a variable
    /// `v` and an input port `d`, see `force_net_like`) that no continuous
    /// assignment drives: the variable's stores drive the net, and a
    /// release of a force of the net gives it their value back.
    fn port_net_over_variable(&mut self, id: usize) -> bool {
        if self.port_variable_nets.is_none() {
            let mut ids: HashSet<usize> = HashSet::default();
            for (formal, actual) in &self.module.port_aliases {
                let (Some(&f), Some(&a)) = (
                    self.signal_name_to_id.get(formal.as_str()),
                    self.signal_name_to_id.get(actual.as_str()),
                ) else {
                    continue;
                };
                if f == a && self.force_net_like(formal) != self.force_net_like(actual) {
                    ids.insert(f);
                }
            }
            self.port_variable_nets = Some(ids);
        }
        if !self
            .port_variable_nets
            .as_ref()
            .is_some_and(|s| s.contains(&id))
        {
            return false;
        }
        self.part_force_drivers(id, true).is_empty()
    }

    /// §10.6.2, §7.2.1, §7.4.5: a select into a packed struct member with
    /// more than one packed dimension (`force s.p[1][2:1] = e`): the
    /// storage's id, its base expression, and the (lo bit, width) selected,
    /// from the member's declared dimensions.
    fn force_member_dims_select(
        &mut self,
        lv: &Expression,
    ) -> Option<(usize, Expression, u32, u32)> {
        // The selects, from the member outwards.
        let mut sels: Vec<&Expression> = Vec::new();
        let mut cur = lv;
        loop {
            let expr = match &cur.kind {
                ExprKind::Index { expr, .. } => expr,
                ExprKind::RangeSelect(r) => &r.expr,
                _ => break,
            };
            sels.push(cur);
            cur = expr;
        }
        sels.reverse();
        if !matches!(cur.kind, ExprKind::MemberAccess { .. } | ExprKind::Ident(_)) {
            return None;
        }
        let (id, base, mlo, mw) = self.force_member_range(cur)?;
        let key = self.flat_member_name(cur)?;
        let dims = self.module.packed_full_dims.get(&key)?.clone();
        if dims.len() < 2 || sels.is_empty() || sels.len() > dims.len() {
            return None;
        }
        // Label `lab` of dimension `dim` within `w` bits: its (lo bit, width).
        let slot = |dim: (i64, i64), w: u32, lab: i64| -> Option<(u32, u32)> {
            let (l, r) = dim;
            let count = u32::try_from(l.abs_diff(r) + 1).ok()?;
            if w % count != 0 {
                return None;
            }
            let ew = w / count;
            let off = u32::try_from(lab - l.min(r)).ok()?;
            if off >= count {
                return None;
            }
            let k = if l >= r { off } else { count - 1 - off };
            Some((k * ew, ew))
        };
        let (mut lo, mut w) = (0u32, mw);
        for (k, sel) in sels.iter().enumerate() {
            let (a, b) = match &sel.kind {
                ExprKind::Index { index, .. } => {
                    let i = self.force_index(index)?;
                    (i, i)
                }
                ExprKind::RangeSelect(sel) if k + 1 == sels.len() => {
                    let l = self.force_index(&sel.left)?;
                    let r = self.force_index(&sel.right)?;
                    match sel.kind {
                        RangeKind::Constant => (l, r),
                        RangeKind::IndexedUp if r > 0 => (l + r - 1, l),
                        RangeKind::IndexedDown if r > 0 => (l, l - r + 1),
                        _ => return None,
                    }
                }
                _ => return None,
            };
            let (oa, ew) = slot(dims[k], w, a)?;
            let (ob, _) = slot(dims[k], w, b)?;
            lo += oa.min(ob);
            w = oa.max(ob) - oa.min(ob) + ew;
        }
        Some((id, base, mlo + lo, w))
    }

    /// §10.6.2, §7.4.5: an element, a slice or a bit of a vector with more
    /// than one packed dimension (`force m[1][2:1] = e`), of a packed struct
    /// member that has them, or of an element of an unpacked array of such
    /// vectors, on a net or a variable: the storage's id, the expression
    /// that names the storage, and the (lo bit, width) the select covers, as
    /// the declaration lays the dimensions out (ascending and offset ranges
    /// included).
    fn force_packed_select(&mut self, lv: &Expression) -> Option<(usize, Expression, u32, u32)> {
        let access = self.declared_packed_access(lv)?;
        if access.invalid
            || access.unpacked != 0
            || access.width == 0
            || access.static_target.is_some()
            || access.assoc_target.is_some()
        {
            return None;
        }
        let id = *self.signal_name_to_id.get(access.storage.as_str())?;
        if is_packed_id(id)
            || id >= self.signal_widths.len()
            || !self.part_forceable(&access.storage, id)
            || access.offset.checked_add(access.width)? > self.signal_widths[id]
        {
            return None;
        }
        // The storage's own expression: the select chain without the selects
        // and members inside the storage.
        let mut cur = lv;
        loop {
            cur = Self::select_operand(cur)?;
            if matches!(self.force_target(cur), Some((_, Some(t))) if t == id) {
                return Some((id, cur.clone(), access.offset, access.width));
            }
        }
    }

    /// The physical bit of the vector `name` that its index `lab` names.
    fn vector_phys(&self, name: &str, lab: i64) -> i64 {
        if let Some(&(_, hi_l)) = self.module.ascending_packed.get(name) {
            hi_l - lab
        } else {
            let off = self
                .module
                .packed_full_dims
                .get(name)
                .and_then(|d| d.first())
                .map(|&(dl, dr)| dl.min(dr))
                .unwrap_or(0);
            lab - off
        }
    }

    /// `force_select_range` for a vector with one packed dimension, a packed
    /// struct member, and a select of either.
    fn force_vector_select(&mut self, lv: &Expression) -> Option<(usize, Expression, u32, u32)> {
        if matches!(lv.kind, ExprKind::MemberAccess { .. } | ExprKind::Ident(_)) {
            return self.force_member_range(lv);
        }
        let (base, a, b) = match &lv.kind {
            ExprKind::Index { expr, index } => {
                let l = self.force_index(index)?;
                (expr, l, l)
            }
            ExprKind::RangeSelect(bx) => {
                let (expr, kind, left, right) = (&bx.expr, &bx.kind, &bx.left, &bx.right);
                let l = self.force_index(left)?;
                let r = self.force_index(right)?;
                match kind {
                    RangeKind::Constant => (expr, l, r),
                    RangeKind::IndexedUp if r > 0 => (expr, l + r - 1, l),
                    RangeKind::IndexedDown if r > 0 => (expr, l, l - r + 1),
                    _ => return None,
                }
            }
            _ => return None,
        };
        if let Some(sel) = self.force_member_select(base, a, b) {
            return Some(sel);
        }
        if let Some(sel) = self.force_element_select(base, a, b) {
            return Some(sel);
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if !h.path.iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        let name = self.resolve_hier_name(h).to_string();
        if self.has_array_entry(&name)
            || self
                .module
                .packed_signal_elem_widths
                .get(&name)
                .copied()
                .unwrap_or(0)
                > 1
        {
            return None;
        }
        let id = *self.signal_name_to_id.get(name.as_str())?;
        if is_packed_id(id) || id >= self.signal_widths.len() || !self.part_forceable(&name, id) {
            return None;
        }
        let (pa, pb) = (self.vector_phys(&name, a), self.vector_phys(&name, b));
        let lo = pa.min(pb);
        let hi = pa.max(pb);
        let w = self.signal_widths[id] as i64;
        if lo < 0 || hi >= w {
            return None;
        }
        Some((id, (**base).clone(), lo as u32, (hi - lo + 1) as u32))
    }

    /// IEEE 1800-2023 §10.6.2: a member of a packed struct net or variable
    /// (`force w.a = 1`, `force u.o.hdr.v = 0`, nested members included).
    /// The member is a contiguous run of the storage's bits (§7.2.1), so it
    /// is forced like a constant part-select: those bits take the forcing
    /// expression, and the others keep following a net's drivers or taking
    /// a variable's stores. `None` for a whole signal or a non-struct
    /// member chain.
    fn force_member_range(&mut self, lv: &Expression) -> Option<(usize, Expression, u32, u32)> {
        if let ExprKind::Ident(h) = &lv.kind
            && h.path.len() < 2
        {
            return None;
        }
        // §23.6: `top.s.x` names a member of `s`, which the top module's own
        // storage spells without `top`; the base keeps the name as written.
        let (name, spelled, lo, width) = match self.packed_struct_member_slice(lv) {
            Some((name, lo, width)) => (name.clone(), name, lo, width),
            None => {
                let flat = self.flat_member_name(lv).or_else(|| self.constant_path_spelling(lv).map(|p| p.0))?;
                let flat = flat.strip_prefix("$root.").unwrap_or(&flat);
                let member = flat.strip_prefix(&*self.module.name)?.strip_prefix('.')?;
                let (name, lo, width) = self.packed_struct_member_named(member)?;
                let spelled = format!("{}.{name}", self.module.name);
                (name, spelled, lo, width)
            }
        };
        if width == 0 || self.has_array_entry(&name) {
            return None;
        }
        let id = *self.signal_name_to_id.get(name.as_str())?;
        if is_packed_id(id) || id >= self.signal_widths.len() || !self.part_forceable(&name, id) {
            return None;
        }
        if lo.checked_add(width)? > self.signal_widths[id] {
            return None;
        }
        let base = self.member_chain_base(lv, &spelled)
            .or_else(|| Self::member_chain_indexed(lv).then(|| Self::flat_name_ident(name, lv.span)))?;
        Some((id, base, lo, width))
    }

    /// IEEE 1800-2023 §10.6.2, §7.4.5: a constant select of a member below an
    /// element of a packed array member (`force v.m[1].nx[0] = 1`,
    /// `v.m[1].nx[1][0]`, `v.m[1].s.nx[5-:2]`): the storage's id and base
    /// expression, as `force_member_range` finds them for the member, and
    /// the bits the select names in the member's declared type (§7.4.1), as
    /// a store into it places them. The elaborator records no dimensions for
    /// such a member, so its labels cannot be read as bits. `None` for any
    /// other target, and for a select outside the member.
    fn force_indexed_member_select(
        &mut self,
        lv: &Expression,
    ) -> Option<(usize, Expression, u32, u32)> {
        let mut member = lv;
        while let ExprKind::Index { expr, .. } = &member.kind {
            member = expr;
        }
        if let ExprKind::RangeSelect(r) = &member.kind {
            member = &r.expr;
            while let ExprKind::Index { expr, .. } = &member.kind {
                member = expr;
            }
        }
        if std::ptr::eq(member, lv)
            || !matches!(member.kind, ExprKind::MemberAccess { .. })
            || !Self::member_chain_indexed(member)
        {
            return None;
        }
        let key = self.flat_member_name(member)?;
        if self.module.packed_full_dims.contains_key(&key) {
            return None;
        }
        let (id, base, mlo, mw) = self.force_member_range(member)?;
        let access = self.declared_packed_access(lv)?;
        if access.invalid
            || access.unpacked != 0
            || access.width == 0
            || access.static_target.is_some()
            || access.assoc_target.is_some()
            || self.signal_name_to_id.get(access.storage.as_str()) != Some(&id)
            || access.offset < mlo
            || access.offset.checked_add(access.width)? > mlo + mw
        {
            return None;
        }
        Some((id, base, access.offset, access.width))
    }

    /// Whether the member chain `e` passes through an index (`v.m[1].nx`).
    pub(in crate::compiler::simulator) fn member_chain_indexed(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(m) => match &m.expr.kind {
                ExprKind::Index { .. } | ExprKind::RangeSelect(_) => true,
                _ => Self::member_chain_indexed(&m.expr),
            },
            ExprKind::Paren(x) => Self::member_chain_indexed(x),
            ExprKind::Ident(h) => h.path.iter().any(|seg| !seg.selects.is_empty()),
            _ => false,
        }
    }

    /// IEEE 1800-2023 §10.6.2: a constant bit- or part-select, labels `a`
    /// and `b`, of a packed-struct member (`force st.x[1] = 1`): the
    /// storage's id, its base expression, and the physical (lo bit, width)
    /// selected. The labels follow the member's declared range (§7.4.1).
    /// `None` for anything but a member, or a member that is itself an
    /// array of packed elements.
    fn force_member_select(
        &mut self,
        member: &Expression,
        a: i64,
        b: i64,
    ) -> Option<(usize, Expression, u32, u32)> {
        if !matches!(
            member.kind,
            ExprKind::MemberAccess { .. } | ExprKind::Ident(_)
        ) {
            return None;
        }
        let (id, base, mlo, mw) = self.force_member_range(member)?;
        let key = self.flat_member_name(member)?;
        // §7.4.5: a member below an element of a packed array member
        // (`v.m[1].nx`) has no recorded dimensions, and its labels are not
        // its bits (`force_indexed_member_select` places its selects).
        if Self::member_chain_indexed(member) && !self.module.packed_full_dims.contains_key(&key) {
            return None;
        }
        if self
            .module
            .packed_signal_elem_widths
            .get(&key)
            .copied()
            .unwrap_or(0)
            > 1
        {
            return None;
        }
        let phys = |lab: i64| -> i64 {
            match self
                .module
                .packed_full_dims
                .get(&key)
                .and_then(|d| d.first())
            {
                Some(&(l, r)) if l < r => r - lab,
                Some(&(_, r)) => lab - r,
                None => lab,
            }
        };
        let (pa, pb) = (phys(a), phys(b));
        let (lo, hi) = (pa.min(pb), pa.max(pb));
        if lo < 0 || hi >= i64::from(mw) {
            return None;
        }
        Some((id, base, mlo + lo as u32, (hi - lo + 1) as u32))
    }

    /// IEEE 1800-2023 §10.6.2: a constant bit- or part-select, labels `a`
    /// and `b`, of an element of an unpacked array of vectors
    /// (`force a[1][3] = 0`): the element's id, its expression, and the
    /// physical (lo bit, width) selected. `None` for an element kept in the
    /// packed memory (with a warning: the force is not held), of an array of
    /// packed arrays or structs, or of an element whose range does not end
    /// at 0.
    fn force_element_select(
        &mut self,
        elem: &Expression,
        a: i64,
        b: i64,
    ) -> Option<(usize, Expression, u32, u32)> {
        let ExprKind::Index { expr: arr, .. } = &elem.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &arr.kind else {
            return None;
        };
        if !h.path.iter().all(|s| s.selects.is_empty()) {
            return None;
        }
        let arr_name = self.resolve_hier_name(h).to_string();
        if self.module.packed_struct_fields.contains_key(&arr_name)
            || self
                .module
                .packed_signal_elem_widths
                .get(&arr_name)
                .copied()
                .unwrap_or(0)
                > 1
            || self
                .module
                .packed_full_dims
                .get(&arr_name)
                .and_then(|d| d.first())
                .is_some_and(|&(l, r)| l < r || r != 0)
        {
            return None;
        }
        let (_, Some(id)) = self.force_target(elem)? else {
            return None;
        };
        if is_packed_id(id) {
            // The packed memory holds a force on a whole cell only.
            self.warn_system_task_once(
                &format!("force-part-packed:{arr_name}"),
                &format!(
                    "Warning: a force of part of an element of '{arr_name}' is not held: \
                     the array is in the packed memory, which forces whole elements only \
                     (raise XEZIM_PACKED_MEM_MIN_CELLS above its size to keep it out)"
                ),
            );
            return None;
        }
        if id >= self.signal_widths.len() || self.signal_real[id] {
            return None;
        }
        let (lo, hi) = (a.min(b), a.max(b));
        if lo < 0 || hi >= i64::from(self.signal_widths[id]) {
            return None;
        }
        Some((id, elem.clone(), lo as u32, (hi - lo + 1) as u32))
    }

    /// §10.6.2: whether a force can hold part of `name` (signal `id`) while
    /// its other bits keep changing: a net, whose other bits follow its
    /// drivers, or an integral variable, whose other bits take its stores.
    /// A real or a string is forced whole.
    fn part_forceable(&self, name: &str, id: usize) -> bool {
        self.module.nets.contains(name)
            || (!self.signal_real.get(id).copied().unwrap_or(true)
                && !self.signal_is_string.get(id).copied().unwrap_or(false)
                && self.signal_widths.get(id).is_some_and(|&w| w > 0))
    }

    /// §10.6.2: whether `id` is a variable a force holds only in part, so a
    /// store lands on its other bits (`write_sig!` keeps the forced ones).
    /// A whole force or a procedural `assign` on it drops the store.
    pub(in crate::compiler::simulator) fn partly_forced_variable(&self, id: usize) -> bool {
        self.partial_forces.get(&id).is_some_and(|pf| pf.variable)
            && !self.force_active_ids.contains(&id)
            && !self.proc_assign_signals.contains_key(&id)
    }

    /// §10.6.2, §23.3.3: a store into a variable that a collapsed port
    /// connection shares with a net a force holds in part (`stored`). A
    /// store to part of it lands at the bits a part force of `lhs` would
    /// hold, in `stored` and on the bits no force holds, and gives
    /// `Some(changed)`; a store to all of it reaches `stored` here and the
    /// table through the usual path (`None`). A store that compares with
    /// the table first would miss a bit it sets to the forced value.
    /// `None` for any other store, before any index is evaluated. A member
    /// of a packed struct (`s.y`, `n.a.y`, `s.x[1:0]`) is a dotted name the
    /// table does not hold: its storage is the longest prefix that names a
    /// signal (§7.2.1), so every member store reaches the variable here.
    pub(in crate::compiler::simulator) fn store_into_port_forced(
        &mut self,
        lhs: &Expression,
        val: &Value,
    ) -> Option<bool> {
        if self.port_shadow_none
            || !matches!(
                lhs.kind,
                ExprKind::Ident(_)
                    | ExprKind::Index { .. }
                    | ExprKind::RangeSelect { .. }
                    | ExprKind::MemberAccess { .. }
            )
        {
            return None;
        }
        if !self.partial_forces.values().any(|pf| pf.stored.is_some()) {
            self.port_shadow_none = true;
            return None;
        }
        let mut root = lhs;
        while let Some(expr) = Self::select_operand(root) {
            root = expr;
        }
        if let ExprKind::Ident(h) = &root.kind
            && h.root.is_none()
            && self.frame_owns_name(&h.path[0].name.name)
        {
            return None;
        }
        let (name, root_id) = self.force_target(root)?;
        let id = match root_id {
            Some(id) => id,
            None => {
                let mut n = name.as_str();
                loop {
                    let (head, _) = n.rsplit_once('.')?;
                    if let Some(&id) = self.signal_name_to_id.get(head) {
                        break id;
                    }
                    n = head;
                }
            }
        };
        if !self.partly_forced_variable(id)
            || !self.forced_signals.contains_key(&id)
            || !self
                .partial_forces
                .get(&id)
                .is_some_and(|pf| pf.stored.is_some())
        {
            return None;
        }
        let two_state = self.signal_two_state.get(id).copied().unwrap_or(false);
        let fit = |v: Value| {
            if two_state && v.has_xz() {
                v.to_two_state()
            } else {
                v
            }
        };
        if std::ptr::eq(root, lhs) && root_id.is_some() {
            let whole = fit(val.resize(self.signal_widths[id]));
            self.note_port_store(id, 0, &whole, None);
            return None;
        }
        let ((sid, _, lo, width), clip) = self.force_select_part(lhs)?;
        if sid != id {
            return None;
        }
        let piece = match clip {
            None => fit(val.resize(width)),
            Some((skip, full)) => {
                let all = fit(val.resize(full));
                let mut piece = all.resize(width);
                piece.copy_bits_from(0, &all, skip as usize, width as usize);
                piece
            }
        };
        self.store_partly_forced(id, lo as usize, &piece);
        Some(true)
    }

    /// §13.3, §23.9: the first name of a store's target is the running
    /// frame's own when a local or formal of the frame, a local collection
    /// or a property of `this` has that name, as the store itself resolves
    /// it: a variable outside with the same name is hidden.
    fn frame_owns_name(&self, name: &str) -> bool {
        self.local_stack
            .last()
            .is_some_and(|f| f.contains_key(name))
            || self.dyn_entry(name).is_some()
            || self.this_prop_hides(name)
    }

    /// Store `piece` at bit `lo` of `id`, a variable a force holds in part
    /// (`partly_forced_variable`): its other bits take the store and the
    /// forced ones keep their value. Bits past the signal's width are
    /// dropped. For the stores that write the table directly.
    pub(in crate::compiler::simulator) fn store_partly_forced(
        &mut self,
        id: usize,
        lo: usize,
        piece: &Value,
    ) {
        let mut v = self.signal_table[id].clone();
        let w = v.width as usize;
        let n = (piece.width as usize).min(w.saturating_sub(lo));
        for k in 0..n {
            v.set_bit_code(lo + k, piece.get_bit_code(k));
        }
        self.note_port_store(id, lo, piece, None);
        if let (Some(pf), Some(fv)) = (self.partial_forces.get(&id), self.forced_signals.get(&id)) {
            pf.pin(&mut v, fv);
        }
        if v != self.signal_table[id] {
            self.mark_dirty_id(id);
            write_sig!(self, id, v);
            self.table_modified = true;
        }
    }

    /// §23.3.3: a store of `piece` at bit `lo` of `id` (only the bits set in
    /// `mask`, when given) reaches `stored`, the value of the variable a
    /// collapsed port connection shares with a net a force holds. Called
    /// where the store is made, before any compare with the table, which
    /// holds the forced value. Nothing for any other id.
    pub(in crate::compiler::simulator) fn note_port_store(
        &mut self,
        id: usize,
        lo: usize,
        piece: &Value,
        mask: Option<&Value>,
    ) {
        let Some(s) = self
            .partial_forces
            .get_mut(&id)
            .and_then(|pf| pf.stored.as_mut())
        else {
            return;
        };
        let n = (piece.width as usize).min((s.width as usize).saturating_sub(lo));
        for k in 0..n {
            if mask.is_none_or(|m| m.get_bit_code(k) == 1) {
                s.set_bit_code(lo + k, piece.get_bit_code(k));
            }
        }
    }

    /// The prefix of the member chain `lv` (a `MemberAccess` chain or a
    /// dotted identifier) that names the storage `base_name`.
    fn member_chain_base(&mut self, lv: &Expression, base_name: &str) -> Option<Expression> {
        match &lv.kind {
            ExprKind::MemberAccess(bx_member_access) => {let expr = &bx_member_access.expr;
                if self.flat_member_name(expr).as_deref() == Some(base_name) {
                    Some((**expr).clone())
                } else {
                    self.member_chain_base(expr, base_name)
                }
            }
            // §7.4.5: an element of a packed array member (`v.m[1]` of
            // `v.m[1].nx`) lies inside the storage; the storage is a prefix
            // of the array member.
            ExprKind::Index { expr, .. } => self.member_chain_base(expr, base_name),
            ExprKind::Ident(h) => {
                for k in (1..h.path.len()).rev() {
                    // Fresh caches: a cloned name cache would keep the
                    // whole chain's resolution.
                    let ph = crate::ast::expr::HierarchicalIdentifier {
                        root: h.root.clone(),
                        module_scoped: h.module_scoped,
                        path: h.path[..k].to_vec(),
                        span: h.span,
                        cached_signal_id: crate::ast::cache::SignalCache::new(None),
                        cached_resolved_name: crate::ast::cache::NameCache::new(),
                        bound: crate::ast::binding::Bound::UNSET,
                    };
                    let prefix = Expression::new(ExprKind::Ident(Box::new(ph)), lv.span);
                    if self.flat_member_name(&prefix).as_deref() == Some(base_name) {
                        return Some(prefix);
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// §10.6.2 `force` of a bit/part-select or packed member of a net or
    /// variable: those bits take `rvalue` (tracked like a whole-net force
    /// expression); the others keep following the net's drivers, or taking
    /// the variable's stores.
    /// With `clip` (from `force_select_part`), the select is partly outside
    /// the declared range and `sel` is its part inside. `now` is the value
    /// the statement took for `rvalue`, in the select's width.
    pub(in crate::compiler::simulator) fn force_partial(
        &mut self,
        sel: (usize, Expression, u32, u32),
        rvalue: &Expression,
        clip: Option<(u32, u32)>,
        now: Option<Value>,
    ) {
        let slice = Self::clip_force_slice(None, clip, sel.3);
        self.force_partial_slice(sel, rvalue, slice, now);
    }

    /// `force_partial` for a member of a concatenation target (`force
    /// {v[7:4], w} = e`). With `slice` `(msb, lsb, total)`, the forced bits
    /// take bits `lsb..=msb` of `rvalue` in the concatenation's width
    /// `total`, as `apply_concat_slice` gives a whole member (§10.6.2).
    /// `now` is the value the statement took for `rvalue` (in `total` bits
    /// for a member): §10.6.2, the expression is evaluated once when the
    /// statement runs, and again only when what it reads changes.
    pub(in crate::compiler::simulator) fn force_partial_slice(
        &mut self,
        sel: (usize, Expression, u32, u32),
        rvalue: &Expression,
        slice: Option<(u32, u32, u32)>,
        now: Option<Value>,
    ) {
        let (id, base) = (sel.0, sel.1.clone());
        self.add_part_force_piece(sel, rvalue, slice, now);
        self.arm_partial_force(id, &base);
        self.refresh_partial_force(id, &base, false);
        // Merging overlapping force ranges can leave prior pieces dead (every
        // bit they covered is now driven by a later force). Drop them so
        // `pieces` stays bounded across many force/release cycles on a net.
        self.prune_partial_pieces(id);
    }

    /// The records of `force_partial_slice`: the piece `rvalue` on the
    /// selected bits, over a whole force split onto every bit.
    fn add_part_force_piece(
        &mut self,
        sel: (usize, Expression, u32, u32),
        rvalue: &Expression,
        slice: Option<(u32, u32, u32)>,
        now: Option<Value>,
    ) {
        let (id, base, lo, width) = sel;
        let w = self.signal_widths[id] as usize;
        let hint = self.name_resolve_hint.borrow().clone();
        // §10.6.2: a force of part of a signal that a force holds whole
        // replaces that force on those bits only.
        self.split_whole_force(id, &base);
        let target = self.force_target(&base);
        let variable = target
            .as_ref()
            .is_some_and(|(name, _)| !self.force_net_like(name));
        let stored = (!variable
            && !self.partial_forces.contains_key(&id)
            && self.port_net_over_variable(id))
        .then(|| self.signal_table[id].clone());
        self.port_shadow_none &= stored.is_none();
        let net = target.as_ref().map(|(n, _)| n.as_str());
        let variable = variable || stored.is_some() || self.net_on_variable_storage(id, net);
        let pf = self
            .partial_forces
            .entry(id)
            .or_insert_with(|| PartialForce {
                bits: vec![None; w],
                pieces: Vec::new(),
                variable,
                stored,
                values: Vec::new(),
            });
        let (piece_width, first) = match slice {
            Some((_, lsb, total)) => (total, lsb),
            None => (width, 0),
        };
        let p = pf.pieces.len();
        pf.pieces.push(PartialForcePiece {
            rvalue: rvalue.clone(),
            width: piece_width,
            hint,
        });
        for k in 0..width {
            if let Some(slot) = pf.bits.get_mut((lo + k) as usize) {
                *slot = Some((p, first + k));
            }
        }
        if let Some(v) = now {
            let pv = self.piece_value_now(rvalue, v.resize(piece_width));
            if let Some(pf) = self.partial_forces.get_mut(&id) {
                pf.values.resize(p, None);
                pf.values.push(Some(pv));
            }
        }
    }

    /// §10.6.2: carry the force that holds `id` whole over as a part force
    /// on every bit, so a force of part of the signal replaces it on those
    /// bits only and leaves the others forced. A no-op unless a whole force
    /// holds `id`.
    fn split_whole_force(&mut self, id: usize, base: &Expression) {
        if !self.force_active_ids.contains(&id) || self.partial_forces.contains_key(&id) {
            return;
        }
        self.force_active_ids.remove(&id);
        let target = self.force_target(base);
        let variable = target
            .as_ref()
            .is_some_and(|(name, _)| !self.force_net_like(name));
        let (piece, first, value) =
            self.whole_force_piece(target.as_ref().map(|(n, _)| n.as_str()), id, base);
        let w = self.signal_widths[id];
        let stored =
            (!variable && self.port_net_over_variable(id)).then(|| self.signal_table[id].clone());
        self.port_shadow_none &= stored.is_none();
        self.partial_forces.insert(
            id,
            PartialForce {
                bits: (0..w).map(|k| Some((0, first + k))).collect(),
                pieces: vec![piece],
                variable: variable
                    || stored.is_some()
                    || self.net_on_variable_storage(id, target.as_ref().map(|(n, _)| n.as_str())),
                stored,
                values: vec![Some(value)],
            },
        );
    }

    /// The forcing expression of the whole force that holds `id` (named
    /// `name`), as a part-force piece over all of its bits, and the piece's
    /// bit that bit 0 of `id` takes: the tracked expression (in the
    /// concatenation's width, at the member's offset, for a member of a
    /// concatenation target), or the forced value as a literal for a
    /// constant one.
    fn whole_force_piece(
        &mut self,
        name: Option<&str>,
        id: usize,
        base: &Expression,
    ) -> (PartialForcePiece, u32, PieceValue) {
        let w = self.signal_widths[id];
        let cur = self
            .forced_signals
            .get(&id)
            .cloned()
            .unwrap_or_else(|| self.signal_table[id].clone())
            .resize(w);
        if let Some(name) = name
            && let Some(pos) = self
                .active_force_exprs
                .iter()
                .position(|e| e.key == name && !e.partial)
        {
            let e = &self.active_force_exprs[pos];
            let (first, width) = match e.slice {
                Some((_, lsb, total)) => (lsb, total),
                None => (0, w),
            };
            let piece = PartialForcePiece {
                rvalue: e.rvalue.clone(),
                width,
                hint: e.hint.clone(),
            };
            // The forced value, which the force took when its expression
            // last read what it reads, at the piece's bits.
            let mut value = Value::new(piece.width);
            for k in 0..w {
                value.set_bit_code((first + k) as usize, cur.get_bit_code(k as usize));
            }
            let value = PieceValue {
                value,
                reads: (!e.has_unresolved_reads).then(|| e.read_signal_ids.clone()),
                epochs: e.read_epochs.clone(),
                own: None,
            };
            self.remove_active_force_expr(name);
            return (piece, first, value);
        }
        let lit = Self::bits_literal(&cur, base.span);
        let value = PieceValue {
            value: cur,
            reads: Some(Vec::new()),
            epochs: Vec::new(),
            own: None,
        };
        let piece = PartialForcePiece {
            rvalue: lit,
            width: w,
            hint: None,
        };
        (piece, 0, value)
    }

    /// `v` as a sized binary literal.
    fn bits_literal(v: &Value, span: crate::ast::Span) -> Expression {
        Expression::new(
            ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                size: Some(v.width),
                signed: false,
                base: crate::ast::expr::NumberBase::Binary,
                value: v.to_bin(),
                cached_val: Default::default(),
            })),
            span,
        )
    }

    /// `value`, just taken for the piece expression `rv` under the current
    /// resolution hint, with what `rv` reads (see `PieceValue`).
    fn piece_value_now(&mut self, rv: &Expression, value: Value) -> PieceValue {
        let (ids, unresolved) = self.resolve_override_reads(rv);
        let reads =
            (!unresolved && ids.iter().all(|&r| r < self.signal_table.len())).then_some(ids);
        let epochs = match &reads {
            Some(r) => self.force_read_epochs(r),
            None => Vec::new(),
        };
        PieceValue {
            value,
            reads,
            epochs,
            own: None,
        }
    }

    /// Whether `c` is still the value of its piece of the part force of
    /// `id`: nothing it reads changed. Of `id` itself, only the bits it
    /// reads count (`PieceValue::own`). A piece that reads more than
    /// signals is also taken as changed on a refresh for a change of the
    /// force's inputs (`inputs`).
    fn piece_current(&self, id: usize, c: &PieceValue, inputs: bool) -> bool {
        c.own.as_ref().is_none_or(|o| self.own_bits_same(id, o))
            && match &c.reads {
                None => !inputs,
                Some(ids) => ids.iter().zip(&c.epochs).all(|(&r, &e)| {
                    (r == id && c.own.is_some())
                        || self.active_force_signal_epochs.get(r).copied().unwrap_or(0) == e
                }),
            }
    }

    /// Whether each index that picked the bits `o` reads still has the
    /// value it had then (`OwnRead::picks`), under the piece's `hint`. The
    /// indices are pure, so they are evaluated again without effect.
    fn own_picks_same(&mut self, o: &OwnRead, hint: &Option<String>) -> bool {
        if o.picks.is_empty() {
            return true;
        }
        let saved = self.name_resolve_hint.borrow().clone();
        *self.name_resolve_hint.borrow_mut() = hint.clone();
        let same = o.picks.iter().all(|(x, v)| self.eval_expr(x) == *v);
        *self.name_resolve_hint.borrow_mut() = saved;
        same
    }

    /// The codes of the bits `ranges` of signal `id` (see `OwnRead`).
    fn own_bits_now(&self, id: usize, ranges: &[(u32, u32)]) -> Vec<u8> {
        let v = &self.signal_table[id];
        Self::own_bit_indices(ranges, v.width)
            .map(|b| v.get_bit_code(b))
            .collect()
    }

    /// Whether the bits `o` reads of signal `id` are those it last read.
    fn own_bits_same(&self, id: usize, o: &OwnRead) -> bool {
        let v = &self.signal_table[id];
        let mut seen = o.seen.iter();
        Self::own_bit_indices(&o.ranges, v.width).all(|b| seen.next() == Some(&v.get_bit_code(b)))
            && seen.next().is_none()
    }

    /// The bit positions of `ranges` below `width`.
    fn own_bit_indices(ranges: &[(u32, u32)], width: u32) -> impl Iterator<Item = usize> + '_ {
        ranges
            .iter()
            .flat_map(move |&(lo, n)| lo.min(width) as usize..(lo + n).min(width) as usize)
    }

    /// §10.6.2 `release` of a net bit/part-select: those bits return to the
    /// net's drivers at once; the net is fully released with its last bit.
    pub(in crate::compiler::simulator) fn release_partial(
        &mut self,
        sel: (usize, Expression, u32, u32),
    ) {
        let (id, base, lo, width) = sel;
        // §10.6.2: a release of part of a signal that a force holds whole
        // releases those bits only; the others stay forced.
        let split = self.force_active_ids.contains(&id) && !self.partial_forces.contains_key(&id);
        self.split_whole_force(id, &base);
        let Some(pf) = self.partial_forces.get_mut(&id) else {
            return;
        };
        // A deposit on an unrelated lane survives both partial force and
        // release. Only previously forced lanes revert to the net default.
        let undriven = !pf.variable && pf.stored.is_none();
        let mut released = false;
        let mut released_bits = Vec::new();
        for k in 0..width {
            if let Some(slot) = pf.bits.get_mut((lo + k) as usize)
                && slot.take().is_some()
            {
                released = true;
                if undriven { released_bits.push((lo + k) as usize); }
            }
        }
        let keep = if !released_bits.is_empty() {
            Some(self.signal_table[id].clone())
        } else { None };
        let last = pf.bits.iter().all(|b| b.is_none());
        let restore = if last { pf.stored.take() } else { None };
        let released_value = keep.and_then(|mut value| {
            let default = self.net_undriven_value(id)?;
            for bit in released_bits { value.copy_bits_from(bit, &default, bit, 1); }
            Some(value)
        });
        if last {
            let target = self.force_target(&base);
            // §10.6.1: a procedural `assign` the force held drives the
            // variable again, as after the release of a whole force.
            let proc_assign_was_active = self.proc_assign_signals.contains_key(&id);
            self.release_override(target.as_ref().map(|(n, id)| (n.as_str(), *id)));
            // §23.3.3: a net a collapsed port shares with a variable takes
            // the variable's stores back.
            if let Some(v) = restore.or(released_value)
                && !proc_assign_was_active
                && !self.forced_signals.contains_key(&id)
                && v != self.signal_table[id]
            {
                self.assign_value(&base, &v);
            }
            if proc_assign_was_active {
                self.reestablish_proc_assign(&target);
            }
            return;
        }
        if let Some(v) = released_value {
            // The remaining pieces are immediately re-pinned below.
            self.forced_signals.remove(&id);
            write_sig!(self, id, v);
            self.mark_dirty_id(id);
        }
        if split {
            // The bits still forced follow the whole force's expression.
            self.arm_partial_force(id, &base);
        }
        self.refresh_partial_force(id, &base, false);
        // In a settle or a clocked block the drivers run after it
        // (`pending_repin_ids`).
        if released && (self.settling || self.in_edge_block) {
            if !self.pending_repin_ids.contains(&id) {
                self.pending_repin_ids.push(id);
            }
            self.dirty_any = true;
        }
        self.prune_partial_pieces(id);
        // A variable keeps the released bits' forced value until its next
        // store: the flop that writes it must run at its next edge, as on
        // the release of the whole variable.
        self.invalidate_edge_blocks_for_release(Some(id));
    }

    /// §10.6.2: drop forcing-expression pieces that no bit of the net still
    /// references. `bits[i] == Some((piece, k))`; a piece referenced by no
    /// slot is dead (fully overwritten by a later overlapping force, or
    /// released). Also remaps surviving pieces so the vec stays compact —
    /// without this, repeated overlapping force/release cycles grow `pieces`
    /// without bound. Called after `force_partial`/`release_partial` mutate
    /// `bits`; O(width) on the affected net.
    fn prune_partial_pieces(&mut self, id: usize) {
        let Some(pf) = self.partial_forces.get_mut(&id) else {
            return;
        };
        let old_len = pf.pieces.len();
        if old_len <= 1 {
            return; // a single piece can never be dead
        }
        let mut remap = vec![usize::MAX; old_len];
        let mut live_pieces: Vec<PartialForcePiece> = Vec::new();
        let mut live_values: Vec<Option<PieceValue>> = Vec::new();
        for b in pf.bits.iter().flatten() {
            if remap[b.0] == usize::MAX {
                remap[b.0] = live_pieces.len();
                live_pieces.push(pf.pieces[b.0].clone());
                live_values.push(pf.values.get(b.0).cloned().flatten());
            }
        }
        if live_pieces.len() == old_len {
            return; // nothing to prune
        }
        pf.pieces = live_pieces;
        pf.values = live_values;
        for b in pf.bits.iter_mut().flatten() {
            b.0 = remap[b.0];
        }
    }

    /// Track the reads a partial force depends on: the net's drivers and its
    /// forcing expressions (see `refresh_active_forces`).
    pub(in crate::compiler::simulator) fn arm_partial_force(
        &mut self,
        id: usize,
        base: &Expression,
    ) {
        let Some((key, _)) = self.force_target(base) else {
            return;
        };
        let earlier = self
            .active_force_exprs
            .iter()
            .find(|e| e.partial && e.key == key)
            .map(|e| (e.read_signal_ids.clone(), e.read_epochs.clone()));
        self.remove_active_force_expr(&key);
        // §10.6.2: the net's drivers from the writers index, as the release
        // paths find them, in a settle from its own view of the entries; a
        // scan of every entry here ran on each force of part of the net. A
        // variable's procedural writers are left out: they run on their own,
        // and their stores keep the forced bits.
        let variable = self.partial_forces.get(&id).is_some_and(|pf| pf.variable);
        let drivers = self.part_force_drivers(id, variable);
        let entries = self.comb_entries_view();
        let mut ids: Vec<usize> = Vec::new();
        for eidx in drivers {
            let driver_reads = &entries[eidx].cold.read_signal_ids;
            ids.extend(driver_reads.iter().map(|&x| x as usize));
        }
        let hint = self.name_resolve_hint.borrow().clone();
        let mut has_unresolved_reads = false;
        if let Some(pf) = self.partial_forces.get(&id) {
            for piece in pf.pieces.clone() {
                *self.name_resolve_hint.borrow_mut() = piece.hint;
                let (reads, unresolved) = self.resolve_override_reads(&piece.rvalue);
                ids.extend(reads);
                has_unresolved_reads |= unresolved;
            }
            *self.name_resolve_hint.borrow_mut() = hint.clone();
        }
        ids.sort_unstable();
        ids.dedup();
        // A force armed again with the same reads (its block runs again)
        // keeps the epochs it had: a read written since its last refresh
        // still makes it due.
        let again = earlier
            .filter(|(reads, _)| *reads == ids)
            .map(|(_, epochs)| epochs);
        let rearmed = again.is_some();
        let read_epochs = again.unwrap_or_else(|| {
            ids.iter()
                .map(|&r| self.active_force_signal_epochs.get(r).copied().unwrap_or(0))
                .collect()
        });
        self.push_active_force_expr(ActiveForceExpr {
            key,
            lvalue: base.clone(),
            rvalue: Expression::new(ExprKind::Empty, base.span),
            hint,
            read_signal_ids: ids,
            read_epochs,
            has_unresolved_reads,
            partial: true,
            slice: None,
        });
        // In a settle or a clocked block the refresh of the force runs no
        // driver, and the force drops the drivers' stores: the drain after
        // it (`pending_repin_ids`) runs them and pins the forced bits, under
        // the net's own name.
        if !rearmed
            && (self.settling || self.in_edge_block)
            && !self.pending_repin_ids.contains(&id)
            && self.rooted_base(id).is_some()
        {
            self.pending_repin_ids.push(id);
            self.dirty_any = true;
        }
    }

    /// The comb entries that drive `id` under a part force, as indices into
    /// `comb_entries_view`: all of a net's, and only the continuous ones of
    /// a variable (`variable`). A variable's procedural writer
    /// (`always_comb`, `always @*`) runs on its own, and its stores keep the
    /// forced bits (§10.6.2).
    fn part_force_drivers(&mut self, id: usize, variable: bool) -> Vec<usize> {
        let mut writers = self.comb_writers_in_view(id);
        if variable {
            let entries = self.comb_entries_view();
            writers.retain(|&e| !Self::comb_entry_is_procedural(&entries[e]));
        }
        writers
    }

    /// Whether comb entry `entry` is a procedural block (`always_comb`,
    /// `always @*`) rather than a continuous driver.
    fn comb_entry_is_procedural(entry: &CombEntry) -> bool {
        entry.cold.always_pid.is_some()
            || matches!(
                entry.item,
                CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. }
            )
    }

    /// Recompute a partially forced net or variable: lift the override,
    /// re-evaluate the net's drivers (a variable's continuous ones), or take
    /// the value of the procedural `assign` that holds the variable, then
    /// pin the forced bits over that value. A forcing expression is
    /// evaluated again only when what it reads changed (`piece_current`;
    /// `inputs`: the refresh is for a change of the force's inputs).
    pub(in crate::compiler::simulator) fn refresh_partial_force(
        &mut self,
        id: usize,
        base: &Expression,
        inputs: bool,
    ) {
        self.refresh_partial_force_at(id, base, inputs, None);
    }

    /// `refresh_partial_force`, with the stores to the net through `base`
    /// made in the design's scope under hint `at` when it is `Some`: a
    /// local of the task or function that runs, with the net's name, does
    /// not take them. The forcing expression keeps the caller's scope.
    pub(in crate::compiler::simulator) fn refresh_partial_force_at(
        &mut self,
        id: usize,
        base: &Expression,
        inputs: bool,
        at: Option<Option<String>>,
    ) {
        // A driver the refresh runs settles, and the settle refreshes the
        // forces whose inputs changed: when the driver writes `id` itself
        // (a procedural writer of a variable taken for a net's driver), that
        // would recompute the same force again, without end. The outer
        // refresh pins the forced bits over what the driver wrote.
        if !self.partial_force_refreshing.insert(id) {
            return;
        }
        self.refresh_partial_force_once(id, base, inputs, at.as_ref());
        self.partial_force_refreshing.remove(&id);
    }

    fn refresh_partial_force_once(
        &mut self,
        id: usize,
        base: &Expression,
        inputs: bool,
        at: Option<&Option<String>>,
    ) {
        let Some(pf) = self.partial_forces.get(&id) else {
            return;
        };
        let pieces = pf.pieces.clone();
        let bits = pf.bits.clone();
        let variable = pf.variable;
        // §23.3.3: a net a collapsed port shares with a variable takes the
        // variable's stores on its unforced bits, released ones included.
        let stored = pf.stored.clone();
        let before = self.signal_table[id].clone();
        let mut vals: Vec<Option<Value>> = vec![None; pieces.len()];
        let mut own: Vec<Option<OwnRead>> = vec![None; pieces.len()];
        let mut fresh: Vec<usize> = Vec::new();
        for &(pi, _) in bits.iter().flatten() {
            if vals[pi].is_some() {
                continue;
            }
            let kept = self
                .partial_forces
                .get(&id)
                .and_then(|pf| pf.values.get(pi))
                .and_then(Option::as_ref);
            let mut current = kept
                .filter(|c| self.piece_current(id, c, inputs))
                .map(|c| c.value.clone());
            // `keep_piece_values` puts it back.
            let kept_own = self
                .partial_forces
                .get_mut(&id)
                .and_then(|pf| pf.values.get_mut(pi))
                .and_then(Option::as_mut)
                .and_then(|c| c.own.take());
            // A piece the statement took (`force_partial_slice`'s `now`)
            // or one split off a whole force has no `own` yet: it read the
            // bits as they are now, unless it is evaluated again below. One
            // whose indices changed value runs again, at its new bits.
            let found = match kept_own {
                Some(o) if self.own_picks_same(&o, &pieces[pi].hint) => Some(o),
                Some(_) => {
                    current = None;
                    None
                }
                None => None,
            };
            own[pi] = Some(match found {
                Some(o) => o,
                None => self.piece_own_read(id, &pieces[pi]),
            });
            if let Some(v) = current {
                vals[pi] = Some(v);
                continue;
            }
            if let Some(o) = own[pi].as_mut() {
                o.seen = self.own_bits_now(id, &o.ranges);
            }
            vals[pi] = Some(self.eval_force_piece(&pieces[pi]));
            fresh.push(pi);
        }
        self.forced_signals.remove(&id);
        self.ctl_note_external_write(id);
        // §10.6.1: a procedural `assign` on the variable drives the bits the
        // force does not hold.
        let assigned = self
            .proc_assign_signals
            .get(&id)
            .map(|v| self.fit_value_to_signal(id, v));
        if assigned.is_none() && !self.settling && !self.in_edge_block {
            let writers = self.part_force_drivers(id, variable);
            let entries = self.comb_entries_view();
            let drivers: Vec<CombEntry> = writers.iter().map(|&e| entries[e].clone()).collect();
            for entry in &drivers {
                self.eval_comb_entry_full(entry);
            }
        }
        let merged = assigned.or(stored).unwrap_or_else(|| self.signal_table[id].clone());
        let merged = self.pin_forced_bits(base, merged, &bits, &vals);
        if merged != self.signal_table[id] {
            self.in_scope_of(at, |sim| sim.assign_value(base, &merged));
        }
        if merged != before {
            self.settle_self_reading_pieces(id, (base, at), &pieces, &bits, &mut vals, &mut own);
        }
        // A gate driving the net must see the override (see the whole-net
        // force path).
        self.in_scope_of(at, |sim| sim.ctl_note_deposit(base));
        let stored = self.signal_table[id].clone();
        self.forced_signals.insert(id, stored);
        self.keep_piece_values(id, &pieces, vals, own, &fresh);
    }

    /// The value of the forcing-expression piece `(rv, w, hint)`, resolved
    /// under the force's hint. §10.7, §11.6.1: the forced bits are the
    /// context of the forcing expression, as for a whole force.
    fn eval_force_piece(&mut self, piece: &PartialForcePiece) -> Value {
        let (rv, w) = (&piece.rvalue, piece.width);
        let saved = self.name_resolve_hint.borrow().clone();
        *self.name_resolve_hint.borrow_mut() = piece.hint.clone();
        let v = self
            .eval_override(|sim| {
                if Self::rhs_takes_context(rv) {
                    sim.eval_expr_ctx(rv, w)
                } else {
                    sim.eval_expr(rv)
                }
            })
            .resize(w);
        *self.name_resolve_hint.borrow_mut() = saved;
        v
    }

    /// `merged` with each forced bit (`bits`) set from its piece's value
    /// (`vals`).
    fn pin_forced_bits(
        &mut self,
        base: &Expression,
        mut merged: Value,
        bits: &[Option<(usize, u32)>],
        vals: &[Option<Value>],
    ) -> Value {
        for (i, b) in bits.iter().enumerate() {
            if let Some((pi, k)) = b {
                if let Some(v) = &vals[*pi] {
                    merged.set_bit(i, v.get_bit(*k as usize));
                }
            }
        }
        // §7.2.1: a 2-state member of a 4-state packed struct holds no x or
        // z, also when it is forced.
        if !self.mixed_packed_vars.is_empty()
            && let Some((name, _)) = self.force_target(base)
            && let Some(mask) = self
                .packed_struct_layouts
                .get(name.as_str())
                .and_then(|l| l.two_state_mask.as_ref())
        {
            merged.clear_xz_with_mask(mask);
        }
        merged
    }

    /// §10.6.2: a forcing expression is evaluated again whenever one of its
    /// operands changes, also when that operand is another bit of the signal
    /// it forces (`force w[0] = w[1];`), which the refresh's own store just
    /// changed. A piece runs again after the store when the bits it reads of
    /// `id` (`own`) differ from those it last read, and the forced bits are
    /// stored again, until no piece changes: at most once per forced bit and
    /// once more, which settles any chain of such pieces; a loop (`force
    /// w[0] = ~w[0];`) stops there. The other pieces keep their value.
    fn settle_self_reading_pieces(
        &mut self,
        id: usize,
        (base, at): (&Expression, Option<&Option<String>>),
        pieces: &[PartialForcePiece],
        bits: &[Option<(usize, u32)>],
        vals: &mut [Option<Value>],
        own: &mut [Option<OwnRead>],
    ) {
        let reading: Vec<usize> = (0..pieces.len())
            .filter(|&pi| {
                vals[pi].is_some() && own[pi].as_ref().is_some_and(|o| !o.ranges.is_empty())
            })
            .collect();
        if reading.is_empty() {
            return;
        }
        for _ in 0..=bits.iter().flatten().count() {
            let mut changed = false;
            for &pi in &reading {
                let Some(o) = own[pi].as_mut() else {
                    continue;
                };
                if self.own_bits_same(id, o) {
                    continue;
                }
                o.seen = self.own_bits_now(id, &o.ranges);
                let v = self.eval_force_piece(&pieces[pi]);
                if vals[pi].as_ref() != Some(&v) {
                    vals[pi] = Some(v);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            let merged = self.signal_table[id].clone();
            let merged = self.pin_forced_bits(base, merged, bits, vals);
            if merged == self.signal_table[id] {
                return;
            }
            self.in_scope_of(at, |sim| sim.assign_value(base, &merged));
        }
    }

    /// The bits piece `piece` of the part force of `id` reads of `id` (see
    /// `OwnRead`; no ranges when it reads none): a select of it whose
    /// indices have no side effect reads the bits the indices select now,
    /// none when one is x or z or the select is outside it, a method call
    /// (`s.e.next()`, `e.name()`) what its receiver reads; a bare name, an
    /// index with a side effect or that reads `id`, a function that reads
    /// `id` in its body, or a read of `id` placed otherwise reads all of it;
    /// the indices it found are kept, so that once they have other values
    /// its bits are found again. What reads all of `id` reads its forced
    /// bits too, so such a function runs again as the force's own store
    /// settles, at most once per forced bit and once more
    /// (`settle_self_reading_pieces`); one with a side effect shows those
    /// calls.
    fn piece_own_read(&mut self, id: usize, piece: &PartialForcePiece) -> OwnRead {
        let saved = self.name_resolve_hint.borrow().clone();
        *self.name_resolve_hint.borrow_mut() = piece.hint.clone();
        let mut ranges = Vec::new();
        let mut picks = Vec::new();
        if !self.own_read_ranges(id, &piece.rvalue, &mut ranges, &mut picks) {
            ranges = vec![(0, self.signal_table[id].width)];
        }
        *self.name_resolve_hint.borrow_mut() = saved;
        let seen = self.own_bits_now(id, &ranges);
        OwnRead {
            ranges,
            seen,
            picks,
        }
    }

    /// Add to `ranges` the bits of `id` that `e` reads, and to `picks` the
    /// indices that picked them, with their values; false when it reads
    /// `id` in a way that reads all of it (see `piece_own_read`).
    fn own_read_ranges(
        &mut self,
        id: usize,
        e: &Expression,
        ranges: &mut Vec<(u32, u32)>,
        picks: &mut Vec<(Expression, Value)>,
    ) -> bool {
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => true,
            ExprKind::Ident(_)
            | ExprKind::Index { .. }
            | ExprKind::RangeSelect { .. }
            | ExprKind::MemberAccess { .. } => {
                if !self.own_read_indices(id, e, ranges, picks) {
                    return false;
                }
                match self.own_read_target(id, e, picks) {
                    Some(Some(bits)) => {
                        ranges.push(bits);
                        true
                    }
                    Some(None) => true,
                    None => false,
                }
            }
            ExprKind::Paren(x)
            | ExprKind::Unary { operand: x, .. }
            | ExprKind::TypedPattern { pattern: x, .. }
            | ExprKind::Matches { expr: x, .. } => self.own_read_ranges(id, x, ranges, picks),
            ExprKind::NamedArg(arg) => match &arg.expr {
                Some(x) => self.own_read_ranges(id, x, ranges, picks),
                None => true,
            },
            ExprKind::Tagged(t) => match &t.inner {
                Some(x) => self.own_read_ranges(id, x, ranges, picks),
                None => true,
            },
            ExprKind::Binary { left, right, .. } | ExprKind::Range(left, right) => {
                self.own_read_ranges_all(id, [&**left, &**right], ranges, picks)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => self.own_read_ranges_all(
                id,
                [&**condition, &**then_expr, &**else_expr],
                ranges,
                picks,
            ),
            ExprKind::Concatenation(xs) => self.own_read_ranges_all(id, xs, ranges, picks),
            ExprKind::SystemCall(c) => self.own_read_ranges_all(id, &c.args, ranges, picks),
            ExprKind::Replication(r) => self.own_read_ranges_all(
                id,
                std::iter::once(&*r.count).chain(&r.exprs),
                ranges,
                picks,
            ),
            ExprKind::Inside(i) => self.own_read_ranges_all(
                id,
                std::iter::once(&*i.expr).chain(&i.ranges),
                ranges,
                picks,
            ),
            ExprKind::StreamOp(st) => self.own_read_ranges_all(
                id,
                st.slice_size.iter().map(|x| &**x).chain(&st.exprs),
                ranges,
                picks,
            ),
            ExprKind::AssignmentPattern(items) => {
                self.own_read_ranges_all(id, items.iter().map(|i| i.expr()), ranges, picks)
            }
            ExprKind::Call(call) => {
                let (func, args) = (&call.func, &call.args);
                if self.callee_body_reads(id, func) {
                    return false;
                }
                // The function's name reads nothing; a method's receiver
                // does.
                let receiver = match self.own_read_target(id, func, picks) {
                    Some(Some(bits)) => {
                        ranges.push(bits);
                        true
                    }
                    Some(None) => true,
                    None => false,
                };
                receiver && self.own_read_ranges_all(id, args, ranges, picks)
            }
            _ => {
                let (ids, _) = self.resolve_override_reads(e);
                !ids.contains(&id)
            }
        }
    }

    /// Whether the function `func` names reads `id` in its body, apart from
    /// what its name and receiver read (§13.4): its arguments are left out,
    /// and the reads with its body are set against those without.
    fn callee_body_reads(&mut self, id: usize, func: &Expression) -> bool {
        let call = Expression::new(
            ExprKind::Call(Box::new(crate::ast::expr::CallData {
                func: Box::new(func.clone()),
                args: Vec::new(),
            })),
            func.span,
        );
        if !self.resolve_override_reads(&call).0.contains(&id) {
            return false;
        }
        let skip = SKIP_FN_BODY_READS.with(|c| c.replace(true));
        let named = self.resolve_override_reads(&call).0.contains(&id);
        SKIP_FN_BODY_READS.with(|c| c.set(skip));
        !named
    }

    /// `own_read_ranges` of each of `xs`.
    fn own_read_ranges_all<'e>(
        &mut self,
        id: usize,
        xs: impl IntoIterator<Item = &'e Expression>,
        ranges: &mut Vec<(u32, u32)>,
        picks: &mut Vec<(Expression, Value)>,
    ) -> bool {
        xs.into_iter()
            .all(|x| self.own_read_ranges(id, x, ranges, picks))
    }

    /// `own_read_ranges` of the indices of the select chain `e`.
    fn own_read_indices(
        &mut self,
        id: usize,
        e: &Expression,
        ranges: &mut Vec<(u32, u32)>,
        picks: &mut Vec<(Expression, Value)>,
    ) -> bool {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                self.own_read_ranges(id, index, ranges, picks)
                    && self.own_read_indices(id, expr, ranges, picks)
            }
            ExprKind::RangeSelect(r) => {
                self.own_read_ranges_all(id, [&*r.left, &*r.right], ranges, picks)
                    && self.own_read_indices(id, &r.expr, ranges, picks)
            }
            ExprKind::MemberAccess(m) => self.own_read_indices(id, &m.expr, ranges, picks),
            ExprKind::Paren(expr) => self.own_read_indices(id, expr, ranges, picks),
            ExprKind::Ident(h) => {
                let selects: Vec<&Expression> =
                    h.path.iter().flat_map(|seg| seg.selects.iter()).collect();
                self.own_read_ranges_all(id, selects, ranges, picks)
            }
            _ => true,
        }
    }

    /// What the select chain `e` (its indices aside) reads of `id`:
    /// `Some(Some(bits))`, the bits its indices select now (adding the
    /// indices to `picks`); `Some(None)`, nothing of `id`, also when an index
    /// is x or z or selects outside the signal (§11.5.1); `None`, all of it.
    /// A name that does not resolve is taken as a method of its receiver
    /// (`s.e.next`, `e.name`).
    fn own_read_target(
        &mut self,
        id: usize,
        e: &Expression,
        picks: &mut Vec<(Expression, Value)>,
    ) -> Option<Option<(u32, u32)>> {
        if Self::select_chain_pure(e) {
            let mut bad = false;
            let lit = |x: &Expression| matches!(x.kind, ExprKind::Number(_));
            let at = self.freeze_select_indices_but(e, &mut bad, lit);
            let found = if bad {
                Some(None)
            } else if !Self::literal_select_chain(&at) {
                None
            } else if let Some((sid, _, lo, w)) = self.force_select_range(&at) {
                Some((sid == id).then_some((lo, w)))
            } else {
                self.own_select_clip(id, &at)
            };
            // Also for a select read whole below, whose bits are found once
            // its indices have other values.
            let noted = self.note_index_picks(id, e, picks);
            if let Some(bits) = found {
                return noted.then_some(bits);
            }
        }
        let (ids, unresolved) = self.resolve_override_reads(e);
        let receiver = (unresolved || ids.contains(&id))
            .then(|| Self::select_chain_receiver(e))
            .flatten()
            .map(|r| self.own_read_target(id, &r, picks));
        match receiver {
            // A superset of what a member of the receiver reads.
            Some(Some(Some(bits))) => Some(Some(bits)),
            _ if ids.contains(&id) => None,
            Some(r) if unresolved => r,
            _ => Some(None),
        }
    }

    /// What the select, member access or parenthesis `e` applies to: `w` of
    /// `w[1]`, `w[3:2]`, `w.a` and `(w)`; `None` for any other expression.
    fn select_operand(e: &Expression) -> Option<&Expression> {
        match &e.kind {
            ExprKind::Index { expr, .. } | ExprKind::Paren(expr) => Some(expr),
            ExprKind::RangeSelect(r) => Some(&r.expr),
            ExprKind::MemberAccess(m) => Some(&m.expr),
            _ => None,
        }
    }

    /// The receiver of the member or method `e` names: `s.e` of `s.e.next`.
    fn select_chain_receiver(e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::MemberAccess(m) => Some((*m.expr).clone()),
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let mut h = h.clone();
                h.path.pop();
                Some(Expression::new(ExprKind::Ident(h), e.span))
            }
            _ => None,
        }
    }

    /// Add to `picks` each index of the select chain `e` that is not a
    /// literal, with its value now; false when one reads `id` itself, whose
    /// bits a part force's own store moves.
    fn note_index_picks(
        &mut self,
        id: usize,
        e: &Expression,
        picks: &mut Vec<(Expression, Value)>,
    ) -> bool {
        let mut cur = e;
        let mut found: Vec<&Expression> = Vec::new();
        loop {
            cur = match &cur.kind {
                ExprKind::Index { expr, index } => {
                    found.push(index);
                    expr
                }
                ExprKind::RangeSelect(r) => {
                    found.extend([&*r.left, &*r.right]);
                    &r.expr
                }
                ExprKind::MemberAccess(m) => &m.expr,
                ExprKind::Paren(expr) => expr,
                _ => break,
            };
        }
        for x in found {
            if matches!(x.kind, ExprKind::Number(_)) {
                continue;
            }
            if self.resolve_override_reads(x).0.contains(&id) {
                return false;
            }
            let v = self.eval_expr(x);
            picks.push((x.clone(), v));
        }
        true
    }

    /// The bits of `id` that `at`, a select with literal indices that
    /// `force_select_range` did not place, reads (§11.5.1): the part inside
    /// the range of a part-select that reaches outside it
    /// (`force_select_in_range`), none for a select with an index outside
    /// its dimension (`select_outside`). `None` for any other select.
    fn own_select_clip(&mut self, id: usize, at: &Expression) -> Option<Option<(u32, u32)>> {
        if let Some(((sid, _, lo, w), _, _)) = self.force_select_in_range(at) {
            return Some((sid == id).then_some((lo, w)));
        }
        self.select_outside(at).then_some(None)
    }

    /// Whether an index of the select chain `at`, whose indices are
    /// literals, is outside the dimension it selects: wholly outside the
    /// range that `$low` and `$high` of what it selects from give (§20.7),
    /// in an unpacked dimension, a packed one or a member's. Such a select
    /// reads no bit of what it selects from (§11.5.1).
    fn select_outside(&mut self, at: &Expression) -> bool {
        let (base, first, last) = match &at.kind {
            ExprKind::Index { expr, index } => match self.force_index(index) {
                Some(l) => (expr, l, l),
                None => return false,
            },
            ExprKind::RangeSelect(sel) => {
                let (Some(l), Some(r)) =
                    (self.force_index(&sel.left), self.force_index(&sel.right))
                else {
                    return false;
                };
                let expr = &sel.expr;
                match sel.kind {
                    RangeKind::Constant => (expr, l.min(r), l.max(r)),
                    RangeKind::IndexedUp if r > 0 => (expr, l, l.saturating_add(r - 1)),
                    RangeKind::IndexedDown if r > 0 => (expr, l.saturating_sub(r - 1), l),
                    _ => return false,
                }
            }
            ExprKind::MemberAccess(m) => return self.select_outside(&m.expr),
            ExprKind::Paren(expr) => return self.select_outside(expr),
            _ => return false,
        };
        let mut bound = |q: &str| {
            let v = self.eval_bound_query(q, base, 1);
            v.to_i64().filter(|_| !v.has_xz())
        };
        match (bound("$low"), bound("$high")) {
            (Some(lo), Some(hi)) if last < lo || first > hi => true,
            _ => self.select_outside(base),
        }
    }

    /// Whether every index of the select chain `e` is free of side effects
    /// (`index_is_pure`), and those of a hierarchical name are literals.
    fn select_chain_pure(e: &Expression) -> bool {
        let lit = |x: &Expression| matches!(x.kind, ExprKind::Number(_));
        let mut cur = e;
        loop {
            cur = match &cur.kind {
                ExprKind::Index { expr, index } if Self::index_is_pure(index) => expr,
                ExprKind::RangeSelect(r)
                    if Self::index_is_pure(&r.left) && Self::index_is_pure(&r.right) =>
                {
                    &r.expr
                }
                ExprKind::MemberAccess(m) => &m.expr,
                ExprKind::Paren(expr) => expr,
                ExprKind::Ident(h) => return h.path.iter().all(|s| s.selects.iter().all(lit)),
                _ => return false,
            };
        }
    }

    /// Whether evaluating the index `e` only gives its value: it calls
    /// nothing, and increments, decrements or assigns nothing (§11.4.2).
    pub(in crate::compiler::simulator) fn index_is_pure(e: &Expression) -> bool {
        use crate::ast::expr::{BinaryOp as B, UnaryOp as U};
        let pure = Self::index_is_pure;
        match &e.kind {
            ExprKind::Number(_) | ExprKind::StringLiteral(_) => true,
            ExprKind::Ident(h) => h.path.iter().all(|seg| seg.selects.iter().all(pure)),
            ExprKind::Paren(x) => pure(x),
            ExprKind::MemberAccess(m) => pure(&m.expr),
            ExprKind::Unary { op, operand } => {
                !matches!(op, U::PreIncr | U::PreDecr | U::PostIncr | U::PostDecr) && pure(operand)
            }
            ExprKind::Binary { op, left, right } => {
                !matches!(op, B::Assign) && pure(left) && pure(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => pure(condition) && pure(then_expr) && pure(else_expr),
            ExprKind::Concatenation(xs) => xs.iter().all(pure),
            ExprKind::Index { expr, index } => pure(expr) && pure(index),
            ExprKind::RangeSelect(r) => pure(&r.expr) && pure(&r.left) && pure(&r.right),
            _ => false,
        }
    }

    /// Whether `e` is a name with selects, members and parentheses whose
    /// every index is a literal.
    fn literal_select_chain(e: &Expression) -> bool {
        let lit = |x: &Expression| matches!(x.kind, ExprKind::Number(_));
        let mut cur = e;
        loop {
            cur = match &cur.kind {
                ExprKind::Index { expr, index } if lit(index) => expr,
                ExprKind::RangeSelect(r) if lit(&r.left) && lit(&r.right) => &r.expr,
                ExprKind::MemberAccess(m) => &m.expr,
                ExprKind::Paren(expr) => expr,
                ExprKind::Ident(h) => return h.path.iter().all(|s| s.selects.iter().all(lit)),
                _ => return false,
            };
        }
    }

    /// After a refresh of the part force of `id`: keep the value each piece
    /// took (`vals`), the bits it read of `id` (`own`), and the epochs,
    /// after the force's own store, of what it reads. A piece evaluated now
    /// (`fresh`) without a kept value finds what it reads first.
    fn keep_piece_values(
        &mut self,
        id: usize,
        pieces: &[PartialForcePiece],
        mut vals: Vec<Option<Value>>,
        mut own: Vec<Option<OwnRead>>,
        fresh: &[usize],
    ) {
        let mut found: Vec<(usize, PieceValue)> = Vec::new();
        for &pi in fresh {
            let known = self
                .partial_forces
                .get(&id)
                .and_then(|pf| pf.values.get(pi))
                .is_some_and(Option::is_some);
            if known {
                continue;
            }
            let Some(v) = vals[pi].take() else {
                continue;
            };
            let saved = self.name_resolve_hint.borrow().clone();
            *self.name_resolve_hint.borrow_mut() = pieces[pi].hint.clone();
            let mut pv = self.piece_value_now(&pieces[pi].rvalue, v);
            *self.name_resolve_hint.borrow_mut() = saved;
            pv.own = own[pi].take();
            found.push((pi, pv));
        }
        let epochs = std::mem::take(&mut self.active_force_signal_epochs);
        if let Some(pf) = self.partial_forces.get_mut(&id) {
            pf.values.resize(pieces.len().max(pf.values.len()), None);
            for (pi, v) in vals.into_iter().enumerate() {
                if let (Some(v), Some(Some(c))) = (v, pf.values.get_mut(pi)) {
                    c.value = v;
                    c.own = own[pi].take();
                }
            }
            for (pi, pv) in found {
                pf.values[pi] = Some(pv);
            }
            for c in pf.values.iter_mut().flatten() {
                if let Some(reads) = &c.reads {
                    c.epochs = reads
                        .iter()
                        .map(|&r| epochs.get(r).copied().unwrap_or(0))
                        .collect();
                }
            }
        }
        self.active_force_signal_epochs = epochs;
    }

    pub(in crate::compiler::simulator) fn force_target(
        &mut self,
        lv: &Expression,
    ) -> Option<(String, Option<usize>)> {
        if let Some(target) = self.inst_array_member_canon(lv) {
            return self.force_target(&target);
        }
        if let ExprKind::Ident(hier) = &lv.kind {
            if hier.path.iter().all(|s| s.selects.is_empty()) {
                let name = self.resolve_hier_name(hier);
                let id = self.signal_name_to_id.get(name.as_ref()).copied();
                return Some((name.to_string(), id));
            }
        }
        // §10.6.2: a HIERARCHICAL target (`force u.internal = v`) parses as
        // MemberAccess, not a dotted Ident, so it fell past both arms and
        // returned None — the force degraded to a plain write that the
        // target's own driver overwrote on its next evaluation (and a
        // collapsed output port never showed it at all). Flatten the member
        // chain and accept it only when it names real storage, so unrelated
        // MemberAccess shapes (struct fields, class properties) keep the
        // previous behaviour.
        if let Some(name) = self.flat_member_name(lv) {
            // §23.8. Method bodies can retain a top-qualified lvalue.
            // The signal table stores it relative to that top.
            if let Some(relative) = name.strip_prefix(&*self.module.name)
                .and_then(|s| s.strip_prefix('.'))
                && let Some(&id) = self.signal_name_to_id.get(relative)
            {
                return Some((relative.to_owned(), Some(id)));
            }
            if let Some(&id) = self.signal_name_to_id.get(name.as_str()) {
                return Some((name, Some(id)));
            }
            // §10.6.2: an element of a 2-D/N-D array kept in packed memory
            // has no name entry, only a cell in the arena.
            if let Some(id) = resolve_nd_array_elem_id(&name, &self.array_nd_first_id) {
                return Some((name, Some(id)));
            }
            if self.sig_contains_key(&name) {
                return Some((name, None));
            }
            // Instance-scoped force issued from inside a scope: retry under
            // the active resolution hint, as the name-keyed paths do.
            let hinted = self
                .name_resolve_hint
                .borrow()
                .as_ref()
                .map(|h| format!("{}.{}", h, name));
            if let Some(hn) = hinted {
                if let Some(&id) = self.signal_name_to_id.get(hn.as_str()) {
                    return Some((hn, Some(id)));
                }
                if self.sig_contains_key(&hn) {
                    return Some((hn, None));
                }
            }
        }
        // §10.6.2: `force mem[i] = v` on a FIXED-array element. The element
        // has a real signal id, so the id-keyed force guard protects it like
        // any scalar. Previously this shape returned None and the force
        // silently degraded to a plain write — the next procedural write
        // simply overrode it.
        if let ExprKind::Index { expr: base, index } = &lv.kind {
            if let ExprKind::Ident(bh) = &base.kind {
                if bh.path.iter().all(|s| s.selects.is_empty()) {
                    let bname = self.resolve_hier_name(bh);
                    if self.has_array_entry(&*bname)
                        && !self.has_dynamic_array(&*bname)
                        && !self.has_queue_var(&*bname)
                        && !self.has_assoc_entry(&*bname)
                    {
                        let idx = self.eval_expr(index).to_i64()?;
                        if let Some(id) = self.get_array_elem_id(&bname, idx) {
                            // A packed-arena cell is pinned inside the arena
                            // (`force_cell` / `release_cell`), not through the
                            // signal-table `forced_signals` map.
                            return Some((format!("{}[{}]", bname, idx), Some(id)));
                        }
                    }
                }
            }
        }
        None
    }

    /// Resolve a `force`/`release` lvalue to its unpacked-struct base name and
    /// flattened `StructUnionType`, if it names an unpacked struct stored as
    /// per-member signals (e.g. an unpacked-struct variable, net, or UDN).
    fn resolve_unpacked_struct_target(
        &mut self,
        lvalue: &Expression,
    ) -> Option<(String, crate::ast::types::StructUnionType)> {
        let base_name = if let Some(target) = self.inst_array_member_canon(lvalue) {
            return self.resolve_unpacked_struct_target(&target);
        } else if let ExprKind::Ident(h) = &lvalue.kind
            && h.path.iter().all(|s| s.selects.is_empty())
        {
            self.resolve_hier_name(h).to_string()
        } else if let Some(name) = self.flat_member_name(lvalue) {
            if self.module.var_decl_types.contains_key(&name) {
                name
            } else if let Some(hint) = self.name_resolve_hint.borrow().as_ref() {
                format!("{}.{}", hint, name)
            } else {
                name
            }
        } else if let ExprKind::Index { expr: base, index } = &lvalue.kind
            && let ExprKind::Ident(bh) = &base.kind
            && bh.path.iter().all(|s| s.selects.is_empty())
        {
            let bn = self.resolve_hier_name(bh);
            let idx = self.eval_expr(index).to_i64()?;
            format!("{}[{}]", bn, idx)
        } else {
            return None;
        };

        let mut lookup = base_name.as_str();
        let dt = loop {
            if let Some(d) = self.module.var_decl_types.get(lookup) {
                break d;
            }
            if let Some(open) = lookup.rfind('[')
                && lookup.ends_with(']')
            {
                lookup = &lookup[..open];
            } else {
                return None;
            }
        };
        let resolved =
            super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        match resolved {
            DataType::Struct(su)
                if !su.packed
                    && !su.members.is_empty()
                    && !(matches!(su.kind, crate::ast::types::StructUnionKind::Union)
                        && !su.tagged) =>
            {
                Some((base_name, su.clone()))
            }
            _ => None,
        }
    }

    fn collect_struct_force_leaves(
        &self,
        base_name: &str,
        base_lval: &Expression,
        rhs: &Expression,
        su: &crate::ast::types::StructUnionType,
        out: &mut Vec<(String, Expression, Expression)>,
    ) {
        use crate::ast::expr::{AssignmentPatternItem, ExprKind};
        let peeled_rhs = rhs.peel_typed_pattern();
        let pattern_items = match &peeled_rhs.kind {
            ExprKind::AssignmentPattern(items) => Some(items.as_slice()),
            _ => None,
        };
        let mut pos_idx = 0usize;
        let mut member_idx = 0usize;
        for m in &su.members {
            for decl in &m.declarators {
                let mname = &decl.name.name;
                let leaf_name = format!("{base_name}.{mname}");
                let member_ident = crate::ast::Identifier {
                    name: mname.clone(),
                    span: lval_span(base_lval),
                };
                let leaf_lval = Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(base_lval.clone()),
                        member: member_ident.clone(),
                        scoped: false,
                    })),
                    base_lval.span,
                );
                let mrhs = if let Some(items) = pattern_items {
                    if let Some(found) = items.iter().find_map(|it| match it {
                        AssignmentPatternItem::Named(k, e) if k.ident.name == *mname => {
                            Some(e.clone())
                        }
                        _ => None,
                    }) {
                        found
                    } else if let Some(AssignmentPatternItem::Ordered(e)) = items.get(pos_idx) {
                        pos_idx += 1;
                        e.clone()
                    } else if let Some(def) = items.iter().find_map(|it| match it {
                        AssignmentPatternItem::Default(e) => Some(e.clone()),
                        _ => None,
                    }) {
                        def
                    } else if member_idx < items.len()
                        && let Some(AssignmentPatternItem::Ordered(e)) = items.get(member_idx)
                    {
                        e.clone()
                    } else {
                        Expression::new(
                            ExprKind::MemberAccess(Box::new(MemberAccessData {
                                expr: Box::new(rhs.clone()),
                                member: member_ident.clone(),
                                scoped: false,
                            })),
                            rhs.span,
                        )
                    }
                } else {
                    Expression::new(
                        ExprKind::MemberAccess(Box::new(MemberAccessData {
                            expr: Box::new(rhs.clone()),
                            member: member_ident.clone(),
                            scoped: false,
                        })),
                        rhs.span,
                    )
                };
                member_idx += 1;

                let eff_dims = super::elaborate::struct_member_dims(
                    &m.data_type,
                    &decl.dimensions,
                    &self.module.typedef_unpacked_dims,
                );
                let resolved_m = super::elaborate::resolve_typedef_chain(
                    &m.data_type,
                    &self.module.typedef_types,
                );
                if !eff_dims.is_empty() {
                    if let Some((lo, hi)) = super::elaborate::extract_array_range(
                        &eff_dims,
                        &self.module.parameters,
                    ) {
                        let a = lo.min(hi);
                        let b = lo.max(hi);
                        if (b - a) < 1024 {
                            let peeled_mrhs = mrhs.peel_typed_pattern();
                            let arr_items = match &peeled_mrhs.kind {
                                ExprKind::AssignmentPattern(its) => Some(its.as_slice()),
                                _ => None,
                            };
                            for (offset, idx) in (a..=b).enumerate() {
                                let elem_name = format!("{leaf_name}[{idx}]");
                                let idx_expr = Expression::new(
                                    ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                                        size: None,
                                        signed: false,
                                        base: crate::ast::expr::NumberBase::Decimal,
                                        value: idx.to_string(),
                                        cached_val: Default::default(),
                                    })),
                                    base_lval.span,
                                );
                                let elem_lval = Expression::new(
                                    ExprKind::Index {
                                        expr: Box::new(leaf_lval.clone()),
                                        index: Box::new(idx_expr.clone()),
                                    },
                                    base_lval.span,
                                );
                                let elem_rhs = if let Some(its) = arr_items {
                                    if let Some(AssignmentPatternItem::Ordered(e)) =
                                        its.get(offset)
                                    {
                                        e.clone()
                                    } else if let Some(def) = its.iter().find_map(|it| match it {
                                        AssignmentPatternItem::Default(e) => Some(e.clone()),
                                        _ => None,
                                    }) {
                                        def
                                    } else {
                                        Expression::new(
                                            ExprKind::Index {
                                                expr: Box::new(mrhs.clone()),
                                                index: Box::new(idx_expr),
                                            },
                                            mrhs.span,
                                        )
                                    }
                                } else {
                                    Expression::new(
                                        ExprKind::Index {
                                            expr: Box::new(mrhs.clone()),
                                            index: Box::new(idx_expr),
                                        },
                                        mrhs.span,
                                    )
                                };
                                if let DataType::Struct(sub_su) = resolved_m
                                    && !sub_su.packed
                                    && !sub_su.members.is_empty()
                                {
                                    self.collect_struct_force_leaves(
                                        &elem_name,
                                        &elem_lval,
                                        &elem_rhs,
                                        sub_su,
                                        out,
                                    );
                                } else {
                                    out.push((elem_name, elem_lval, elem_rhs));
                                }
                            }
                            continue;
                        }
                    }
                }
                if let DataType::Struct(sub_su) = resolved_m
                    && !sub_su.packed
                    && !sub_su.members.is_empty()
                {
                    self.collect_struct_force_leaves(&leaf_name, &leaf_lval, &mrhs, sub_su, out);
                } else {
                    out.push((leaf_name, leaf_lval, mrhs));
                }
            }
        }
    }

    pub(in crate::compiler::simulator) fn try_force_unpacked_struct(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        is_force: bool,
    ) -> bool {
        let Some((base_name, su)) = self.resolve_unpacked_struct_target(lvalue) else {
            return false;
        };
        let mut leaves = Vec::new();
        self.collect_struct_force_leaves(&base_name, lvalue, rvalue, &su, &mut leaves);
        if leaves.is_empty()
            || !leaves.iter().any(|(name, _, _)| {
                self.signal_name_to_id.contains_key(name.as_str())
                    || self.signals.contains_key(name.as_str())
            })
        {
            return false;
        }
        // Snapshot all leaf RHS values before mutating any leaf in case RHS
        // reads back from the struct itself or its aliases.
        let mut evaluated = Vec::with_capacity(leaves.len());
        for (leaf_name, leaf_lval, leaf_rval) in leaves {
            let v = self.eval_override(|sim| sim.eval_expr(&leaf_rval));
            evaluated.push((leaf_name, leaf_lval, leaf_rval, v));
        }
        for (leaf_name, leaf_lval, leaf_rval, v) in evaluated {
            let id = self.signal_name_to_id.get(leaf_name.as_str()).copied();
            if let Some(id) = id {
                self.unforce_cell(id);
                if is_force {
                    self.force_active_ids.insert(id);
                }
            }
            self.forced_names.remove(&leaf_name);
            self.assign_value(&leaf_lval, &v);
            self.ctl_note_deposit(&leaf_lval);
            match id {
                Some(id) => {
                    self.force_cell(id, v);
                    self.arm_force_expr(leaf_name, &leaf_lval, &leaf_rval);
                }
                None => {
                    self.forced_names.insert(leaf_name.clone());
                    self.arm_force_expr(leaf_name, &leaf_lval, &leaf_rval);
                }
            }
            if let Some(sig) = id
                && self.vpi_cb_mask != 0
            {
                let reason = if is_force {
                    vpi_cb::CB_FORCE
                } else {
                    vpi_cb::CB_ASSIGN
                };
                self.vpi_notify_override(reason, Some(sig));
            }
        }
        true
    }

    pub(in crate::compiler::simulator) fn try_release_unpacked_struct(
        &mut self,
        lvalue: &Expression,
        is_release: bool,
    ) -> bool {
        let Some((base_name, su)) = self.resolve_unpacked_struct_target(lvalue) else {
            return false;
        };
        let mut leaves = Vec::new();
        self.collect_struct_force_leaves(&base_name, lvalue, lvalue, &su, &mut leaves);
        if leaves.is_empty()
            || !leaves.iter().any(|(name, _, _)| {
                self.signal_name_to_id.contains_key(name.as_str())
                    || self.signals.contains_key(name.as_str())
            })
        {
            return false;
        }
        let base_target = self.force_target(lvalue);
        for (leaf_name, _, _) in &leaves {
            let id = self.signal_name_to_id.get(leaf_name.as_str()).copied();
            self.release_override(Some((leaf_name.as_str(), id)));
            if let Some(sig) = id
                && self.vpi_cb_mask != 0
            {
                let reason = if is_release {
                    vpi_cb::CB_RELEASE
                } else {
                    vpi_cb::CB_DEASSIGN
                };
                self.vpi_queue_release(reason, Some(sig));
            }
        }
        if let Some((bname, bid)) = base_target {
            self.release_override(Some((bname.as_str(), bid)));
        }
        true
    }
}

#[inline]
fn lval_span(e: &Expression) -> crate::ast::Span {
    e.span
}
