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
        let value = if !Self::rhs_takes_context(rvalue) {
            self.eval_expr(rvalue)
        } else if let Some((_, _, width)) = slice {
            self.eval_expr_ctx(rvalue, width)
        } else {
            self.eval_target_rhs(lvalue, rvalue)
        };
        Self::apply_concat_slice(&value, slice)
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
        if self.active_force_exprs.is_empty() {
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
                    self.refresh_partial_force(id, &lvalue);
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
        if self.proc_assign_exprs.is_empty() {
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

            if self.proc_assign_exprs[idx].has_unresolved_reads {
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

    /// §10.6.2 `release` / §10.6.1 `deassign` of `target` (the name and table
    /// slot `force_target` resolved, if any).
    pub(in crate::compiler::simulator) fn release_override(
        &mut self,
        target: Option<(&str, Option<usize>)>,
    ) {
        if let Some((name, id)) = target {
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
                    && writers.iter().all(|&e| {
                        let entry = &self.comb_entries[e];
                        entry.cold.always_pid.is_some()
                            || matches!(
                                entry.item,
                                CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. }
                            )
                    });
                if procedural_only {
                    self.invalidate_edge_blocks_for_release(Some(id));
                    self.dirty_any = true;
                    return;
                }
                // Re-evaluate continuous drivers (nets). For a variable no
                // comb entry writes it, so the scan finds nothing and the
                // value is retained.
                self.redrive_released_signal(id);
                // A NET with no continuous driver has nothing to re-drive it
                // after a release, so it falls back to its natural undriven
                // value (`z`, or the 0/1 pull of a tri0/tri1) — §6.6.1/§10.6.2.
                if !is_packed_id(id)
                    && self.comb_writers_of(id).is_empty()
                    && id < self.signal_default_values.len()
                    && let Some(default) = self.signal_default_values[id].clone()
                {
                    write_sig!(self, id, default);
                }
                // The net takes its drivers' value at once: the reference
                // reads the driven value in the statement after `release`.
                if !self.settling && !self.in_edge_block {
                    let drivers: Vec<CombEntry> = self
                        .comb_writers_of(id)
                        .into_iter()
                        .map(|eidx| &self.comb_entries[eidx])
                        .filter(|e| !e.cold.read_signal_ids.is_empty())
                        .cloned()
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

    fn flood_edge_blocks(&mut self) {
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
    /// continuously driven signal (`w[0]`, `w[7:6]`, `w[i +: 2]`), or a member of a packed-struct
    /// signal (`w.a`, `u.o.hdr.v`): the signal id, its base identifier
    /// expression, and the physical (lo bit, width) selected.
    pub(in crate::compiler::simulator) fn force_select_range(
        &mut self,
        lv: &Expression,
    ) -> Option<(usize, Expression, u32, u32)> {
        if matches!(lv.kind, ExprKind::MemberAccess(_) | ExprKind::Ident(_)) {
            return self.force_member_range(lv);
        }
        let (base, a, b) = match &lv.kind {
            ExprKind::Index { expr, index } => {
                let l = self.eval_expr(index).to_i64()?;
                (expr, l, l)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, kind, left, right) = (&bx_range_select.expr, &bx_range_select.kind, &bx_range_select.left, &bx_range_select.right);
                let l = self.eval_expr(left).to_i64()?;
                let r = self.eval_expr(right).to_i64()?;
                match kind {
                    RangeKind::Constant => (expr, l, r),
                    RangeKind::IndexedUp if r > 0 => (expr, l + r - 1, l),
                    RangeKind::IndexedDown if r > 0 => (expr, l, l - r + 1),
                    _ => return None,
                }
            }
            _ => return None,
        };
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
        if is_packed_id(id) || id >= self.signal_widths.len()
            || (!self.module.nets.contains(&name) && !self.cont_driven.contains(&id))
        {
            return None;
        }
        let phys = |lab: i64| -> i64 {
            if let Some(&(_, hi_l)) = self.module.ascending_packed.get(&name) {
                hi_l - lab
            } else {
                let off = self
                    .module
                    .packed_full_dims
                    .get(&name)
                    .and_then(|d| d.first())
                    .map(|&(dl, dr)| dl.min(dr))
                    .unwrap_or(0);
                lab - off
            }
        };
        let (pa, pb) = (phys(a), phys(b));
        let lo = pa.min(pb);
        let hi = pa.max(pb);
        let w = self.signal_widths[id] as i64;
        if lo < 0 || hi >= w {
            return None;
        }
        Some((id, (**base).clone(), lo as u32, (hi - lo + 1) as u32))
    }

    /// IEEE 1800-2023 §10.6.2: a continuously driven packed member
    /// (`force w.a = 1`, `force u.o.hdr.v = 0`, nested members included).
    /// The member is a contiguous run of the net's bits (§7.2.1), so it is
    /// forced like a constant part-select: those bits take the forcing
    /// expression and the others keep following the net's drivers. `None`
    /// for a whole signal, a non-struct member chain or a procedurally driven variable.
    fn force_member_range(&mut self, lv: &Expression) -> Option<(usize, Expression, u32, u32)> {
        if let ExprKind::Ident(h) = &lv.kind
            && h.path.len() < 2
        {
            return None;
        }
        let (name, lo, width) = self.packed_struct_member_slice(lv)?;
        if width == 0 || self.has_array_entry(&name) {
            return None;
        }
        let id = *self.signal_name_to_id.get(name.as_str())?;
        if is_packed_id(id) || id >= self.signal_widths.len()
            || (!self.module.nets.contains(&name) && !self.cont_driven.contains(&id))
        {
            return None;
        }
        if lo.checked_add(width)? > self.signal_widths[id] {
            return None;
        }
        let base = self.member_chain_base(lv, &name)?;
        Some((id, base, lo, width))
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

    /// §10.6.2 `force` of a net bit/part-select: those bits take `rvalue`
    /// (tracked like a whole-net force expression); the others keep
    /// following the net's drivers.
    pub(in crate::compiler::simulator) fn force_partial(
        &mut self,
        sel: (usize, Expression, u32, u32),
        rvalue: &Expression,
    ) {
        let (id, base, lo, width) = sel;
        let w = self.signal_widths[id] as usize;
        let hint = self.name_resolve_hint.borrow().clone();
        let pf = self
            .partial_forces
            .entry(id)
            .or_insert_with(|| PartialForce {
                bits: vec![None; w],
                pieces: Vec::new(),
            });
        let p = pf.pieces.len();
        pf.pieces.push(PartialForcePiece {
            rvalue: rvalue.clone(),
            width,
            hint,
            concat_slice: None,
        });
        for k in 0..width {
            if let Some(slot) = pf.bits.get_mut((lo + k) as usize) {
                *slot = Some((p, k));
            }
        }
        self.arm_partial_force(id, &base);
        self.refresh_partial_force(id, &base);
        // Merging overlapping force ranges can leave prior pieces dead (every
        // bit they covered is now driven by a later force). Drop them so
        // `pieces` stays bounded across many force/release cycles on a net.
        self.prune_partial_pieces(id);
    }

    /// §10.6.2 `release` of a net bit/part-select: those bits return to the
    /// net's drivers at once; the net is fully released with its last bit.
    pub(in crate::compiler::simulator) fn release_partial(
        &mut self,
        sel: (usize, Expression, u32, u32),
    ) {
        let (id, base, lo, width) = sel;
        if !self.partial_forces.contains_key(&id) {
            let Some(value) = self.forced_signals.get(&id).cloned() else {
                return;
            };
            let Some((name, _)) = self.force_target(&base) else {
                return;
            };
            let net_width = self.signal_widths[id];
            let piece = if let Some(active) = self.active_force_exprs.iter().find(|e| e.key == name) {
                PartialForcePiece {
                    rvalue: active.rvalue.clone(),
                    width: net_width,
                    hint: active.hint.clone(),
                    concat_slice: active.slice,
                }
            } else {
                let literal = NumberLiteral::Integer {
                    size: Some(net_width),
                    signed: false,
                    base: NumberBase::Binary,
                    value: value.to_bin(),
                    cached_val: Default::default(),
                };
                PartialForcePiece {
                    rvalue: Expression::new(ExprKind::Number(Box::new(literal)), base.span),
                    width: net_width,
                    hint: None,
                    concat_slice: None,
                }
            };
            self.partial_forces.insert(id, PartialForce {
                bits: (0..net_width).map(|bit| Some((0, bit))).collect(),
                pieces: vec![piece],
            });
        }
        let pf = self.partial_forces.get_mut(&id).expect("partial force initialized");
        for k in lo..lo.saturating_add(width) {
            if let Some(slot) = pf.bits.get_mut(k as usize) {
                *slot = None;
            }
        }
        if pf.bits.iter().all(|b| b.is_none()) {
            let target = self.force_target(&base);
            self.release_override(target.as_ref().map(|(n, id)| (n.as_str(), *id)));
            return;
        }
        self.prune_partial_pieces(id);
        self.arm_partial_force(id, &base);
        self.refresh_partial_force(id, &base);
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
        let mut live_pieces = Vec::new();
        for b in pf.bits.iter().flatten() {
            if remap[b.0] == usize::MAX {
                remap[b.0] = live_pieces.len();
                live_pieces.push(pf.pieces[b.0].clone());
            }
        }
        if live_pieces.len() == old_len {
            return; // nothing to prune
        }
        pf.pieces = live_pieces;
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
        self.remove_active_force_expr(&key);
        // §10.6.2: the net's drivers from the writers index, as the release
        // paths find them; a scan of every entry here ran on each force of
        // part of the net.
        let mut ids: Vec<usize> = Vec::new();
        for eidx in self.comb_writers_of(id) {
            ids.extend(self.comb_entries[eidx].cold.read_signal_ids.iter().map(|&x| x as usize));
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
        let read_epochs = ids
            .iter()
            .map(|&r| self.active_force_signal_epochs.get(r).copied().unwrap_or(0))
            .collect();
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
    }

    /// Recompute a partially forced net: lift the override, re-evaluate its
    /// drivers, then pin the forced bits over the driven value.
    pub(in crate::compiler::simulator) fn refresh_partial_force(
        &mut self,
        id: usize,
        base: &Expression,
    ) {
        let Some(pf) = self.partial_forces.get(&id) else {
            return;
        };
        let pieces = pf.pieces.clone();
        let bits = pf.bits.clone();
        let mut vals: Vec<Option<Value>> = vec![None; pieces.len()];
        for (pi, _) in bits.iter().flatten() {
            if vals[*pi].is_none() {
                let piece = &pieces[*pi];
                let saved = self.name_resolve_hint.borrow().clone();
                *self.name_resolve_hint.borrow_mut() = piece.hint.clone();
                let value = if piece.concat_slice.is_some() {
                    self.eval_override_rhs(base, &piece.rvalue, piece.concat_slice)
                } else {
                    self.eval_expr_ctx(&piece.rvalue, piece.width).resize(piece.width)
                };
                *self.name_resolve_hint.borrow_mut() = saved;
                vals[*pi] = Some(value);
            }
        }
        self.forced_signals.remove(&id);
        self.ctl_note_external_write(id);
        if !self.settling && !self.in_edge_block {
            let drivers: Vec<CombEntry> = self
                .comb_writers_of(id)
                .into_iter()
                .map(|eidx| self.comb_entries[eidx].clone())
                .collect();
            for entry in &drivers {
                self.eval_comb_entry_full(entry);
            }
        }
        let mut merged = self.signal_table[id].clone();
        for (i, b) in bits.iter().enumerate() {
            if let Some((pi, k)) = b {
                if let Some(v) = &vals[*pi] {
                    merged.set_bit(i, v.get_bit(*k as usize));
                }
            }
        }
        if merged != self.signal_table[id] {
            self.assign_value(base, &merged);
        }
        // A gate driving the net must see the override (see the whole-net
        // force path).
        self.ctl_note_deposit(base);
        let stored = self.signal_table[id].clone();
        self.forced_signals.insert(id, stored);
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
            let v = self.eval_expr(&leaf_rval);
            evaluated.push((leaf_name, leaf_lval, leaf_rval, v));
        }
        for (leaf_name, leaf_lval, leaf_rval, v) in evaluated {
            let id = self.signal_name_to_id.get(leaf_name.as_str()).copied();
            if let Some(id) = id {
                self.unforce_cell(id);
                self.partial_forces.remove(&id);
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
