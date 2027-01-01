//! Simulator settling.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// The caller deduplicates pending entries and lends the empty injection
/// bitmap between passes. Leave both levels empty for forward propagation.
fn sort_settle_batch(entries: &mut [usize], words: &mut [u64], summary: &mut [u64]) {
    if entries.is_sorted() {
        return;
    }
    if entries.len() < 64 || summary.len() > entries.len() {
        entries.sort_unstable();
        return;
    }
    for &e in entries.iter() {
        let w = e >> 6;
        words[w] |= 1u64 << (e & 63);
        summary[w >> 6] |= 1u64 << (w & 63);
    }
    let mut out = 0;
    for (si, occupied) in summary.iter_mut().enumerate() {
        let mut occupied = std::mem::take(occupied);
        while occupied != 0 {
            let w = (si << 6) + occupied.trailing_zeros() as usize;
            occupied &= occupied - 1;
            let mut bits = std::mem::take(&mut words[w]);
            while bits != 0 {
                entries[out] = (w << 6) + bits.trailing_zeros() as usize;
                out += 1;
                bits &= bits - 1;
            }
        }
    }
    debug_assert_eq!(out, entries.len());
}

#[cfg(test)]
mod batch_sort_tests {
    use super::sort_settle_batch;

    #[test]
    fn sorted_batches_match_reference_and_release_all_scratch_bits() {
        let mut words = vec![0; 193];
        let mut summary = vec![0; 4];
        for size in [0, 1, 2, 63, 64, 65, 256, 4097, 12289] {
            // 4093 is coprime to 12289 and distributes the IDs across words.
            let mut entries: Vec<_> = (0..size).map(|i| (i * 4093 + 63) % 12289).collect();
            let mut expected = entries.clone();
            expected.sort_unstable();
            sort_settle_batch(&mut entries, &mut words, &mut summary);
            assert_eq!(entries, expected);
            assert!(words.iter().chain(&summary).all(|&w| w == 0));
        }
    }
}

impl Simulator {
    /// Install a register frame of the evaluation's own for the bytecode of
    /// the combinational logic a settle evaluates, and return the caller's
    /// saved frame descriptor.
    #[inline]
    pub(super) fn enter_private_regs(&mut self) -> super::class_state::VmFrameToken {
        self.vm_regs.push_frame(0)
    }

    /// Put the caller's register frame back (see `enter_private_regs`).
    #[inline]
    pub(super) fn leave_private_regs(&mut self, caller: super::class_state::VmFrameToken) {
        self.vm_regs.pop_frame(caller);
    }

    pub(super) fn settle_combinatorial(&mut self) {
        if self.finished {
            return;
        }
        // §9.2.2.2: an entry held for the time-0 start batch does not stay
        // held past time zero, whichever loop moved the time on.
        if !self.comb_time0_held.is_empty() && self.time != 0 {
            self.release_time0_held();
        }
        if self.event_measure {
            self.event_phase += 1; // comb SETTLE phase (distinct from sample)
        }
        // §10.6.2: expression-RHS forces track their operands (rare —
        // guarded to a single is_empty check on the hot path).
        if !self.active_force_exprs.is_empty() {
            self.refresh_active_forces();
        }
        // §10.6.1: expression-RHS procedural continuous assigns (the layer
        // below force) likewise track their operands.
        if !self.proc_assign_exprs.is_empty() {
            self.refresh_proc_assigns();
        }
        // §4.4.2.2: once the slot's late rounds saturate, each signal that
        // changes for the first time lets the stopped nets run their drivers
        // again (`redrive_reached_late_nets`).
        if !self.settling && !self.late_dirty.is_empty() && self.late_slot_saturated() {
            for &id in &self.dirty_list {
                if self.dirty_signals[id] && self.late_slot_inputs.insert(id) {
                    self.late_fresh += 1;
                }
            }
        }
        // The late rounds note what changed from outside a loop.
        if !self.late_seen.is_empty() && !self.settling {
            self.note_late_inputs();
        }
        // §9.4.2: a continuous assignment is no process's own write, so the
        // blocks waiting on its target must wake, whichever ran last.
        let was_no_writer = std::mem::replace(&mut self.edge_exec_no_writer, true);
        // §29: sequential UDPs mutate per-instance state during evaluation,
        // which the parallel/BSP isolated eval (`&self`, view-based) cannot do.
        // Force the serial fixpoint path whenever the design contains any UDP.
        self.settle_dispatch();
        // A `release` executed inside the pass (by a level-sensitive block
        // evaluated as a comb entry) could not re-drive its net because the
        // entry table was taken out: do it now and settle again until quiet.
        // A deferred process settle skips continuous drivers. Keep the
        // release pending for the full pass. A partial force also needs
        // the first settle outside the clocked block to re-pin its bits.
        let mut rounds = 0;
        let edge = self.in_edge_block;
        while rounds < 8
            && !self.proc_settle_defer
            && !(self.pending_release_ids.is_empty() && (edge || self.pending_repin_ids.is_empty()))
        {
            rounds += 1;
            let ids = std::mem::take(&mut self.pending_release_ids);
            let repin = if edge {
                Vec::new()
            } else {
                std::mem::take(&mut self.pending_repin_ids)
            };
            let marked = ids.into_iter().map(|id| (id, true));
            for (id, redrive) in marked.chain(repin.into_iter().map(|id| (id, false))) {
                // A part force left on the signal pins its bits over what its
                // own drivers give now (a variable's continuous ones,
                // §10.6.2), stored under the signal's own name; a signal
                // released whole is re-driven. A part release that a whole
                // force or a later release has replaced needs nothing.
                let part = self.partial_forces.contains_key(&id);
                match if part { self.rooted_base(id) } else { None } {
                    Some(base) => self.refresh_partial_force_at(id, &base, false, Some(None)),
                    None if redrive || part => self.mark_release_sources_dirty(id),
                    None => {}
                }
            }
            if self.dirty_any {
                self.settle_dispatch();
            }
        }
        self.edge_exec_no_writer = was_no_writer;
        if !self.active_force_exprs.is_empty() {
            self.refresh_active_forces();
        }
        if !self.proc_assign_exprs.is_empty() {
            self.refresh_proc_assigns();
        }
        // §38.36.1: continuous assignments settle without `write_sig!`, so
        // watched values are compared here; releases are reported once the
        // released net has been re-driven.
        if self.vpi_cb_mask != 0 {
            self.vpi_checkpoint();
        }
        // §4.4.2.2: the settle ran the drivers of nets a zero-delay loop
        // left stopped, or a statement set or lifted an override on one.
        if self.override_stmts != self.late_overrides_seen && !self.settling {
            self.note_late_overrides();
        }
        if !(self.late_gates.is_empty()
            && self.late_gate_segs.is_empty()
            && self.late_gate_ranges.is_empty())
            && !self.settling
        {
            self.note_late_gates();
        }
        if !self.late_noted.is_empty() && !self.settling {
            self.redrive_reached_late_nets();
        }
    }

    pub(super) fn settle_dispatch(&mut self) {
        if self.has_udp
            || self.has_timing_checks
            || self.proc_settle_defer
            || !self.deferred_proc_entries.is_empty()
        {
            self.settle_combinatorial_inner();
        } else if self.bsp_shadow || self.bsp_settle {
            if self.comb_observer.len() != self.comb_entries.len() {
                self.build_comb_observer();
            }
            if self.comb_self_exempt.len() != self.comb_entries.len() {
                self.build_comb_self_exempt();
            }
            // BSP has no observer pass, and no second run of a self-latching
            // block. Shadow mode also cannot replay source-level observers
            // because their side effects are visible.
            if self.comb_has_observer || !self.self_latch.is_empty() {
                self.settle_combinatorial_inner();
            } else if self.bsp_shadow {
                self.settle_combinatorial_bsp_shadow();
            } else {
                self.settle_combinatorial_bsp();
            }
        } else {
            self.settle_combinatorial_inner();
        }
        // §10.6.2 again, AFTER the settle body: a tracked operand that is
        // itself comb-driven (a bound module forcing from `host.wire`, where
        // the wire copies a child port) only bumps its epoch DURING the
        // settle above — the entry refresh at the top of this call ran too
        // early to see it, and if no later settle comes the override went
        // stale. The forced targets are override-registered, so this write
        // cannot re-trigger the very entries that fed it (no oscillation);
        // a target with comb readers marks them dirty and the caller's
        // next settle picks that up as usual.
    }

    /// `release` of a net: its continuous drivers must re-evaluate. Outside a
    /// settle the source signals of every entry writing the net are marked
    /// dirty right away; inside one (entry table taken out, dirty marks
    /// dropped with the pass) the id is queued for `settle_combinatorial`.
    pub(super) fn redrive_released_signal(&mut self, id: usize) {
        self.packed_array_copy_values
            .retain(|&(dst, _), _| dst != id);
        if self.settling || self.comb_entries.is_empty() {
            // Once, when the C release and its part release both queue it.
            if !self.pending_release_ids.contains(&id) {
                self.pending_release_ids.push(id);
            }
            self.dirty_any = true;
            return;
        }
        self.mark_release_sources_dirty(id);
    }

    /// IEEE 1801-2024 §9.6.7: on the transition to NORMAL the combinational and
    /// level-sensitive logic of the domain is re-evaluated, and edge-sensitive
    /// logic is not. `release` of a variable keeps its value (IEEE 1800-2023
    /// §10.6.2), so the UPF glue calls this after the release: it runs every
    /// level-sensitive block that writes the variable once more. Inside a
    /// settle pass the entry table is taken out, so the request is queued.
    pub(super) fn upf_reevaluate_writers(&mut self, args: &[Expression]) {
        let Some((_, Some(id))) = args.first().and_then(|a| self.force_target(a)) else {
            return;
        };
        if self.settling || self.comb_entries.is_empty() {
            self.redrive_released_signal(id);
            return;
        }
        let writers: Vec<CombEntry> = self
            .comb_writers_of(id)
            .into_iter()
            .map(|eidx| self.comb_entries[eidx].clone())
            .collect();
        for entry in &writers {
            self.eval_released_comb_entry(entry);
        }
    }

    /// The indices of the comb entries that write signal `id`, in table
    /// order (§10.6.2). A release re-drives the net from them; looking them
    /// up in `comb_writer_index` replaces a scan of every entry, which a
    /// testbench releasing a signal each clock repeated every cycle. Empty
    /// while a settle pass has the table taken out, as the scan was.
    pub(super) fn comb_writers_of(&mut self, id: usize) -> Vec<usize> {
        let n = self.comb_entries.len();
        if n == 0 {
            return Vec::new();
        }
        if self
            .comb_writer_index
            .as_ref()
            .is_none_or(|(len, _)| *len != n)
        {
            self.comb_writer_index = Some((n, Self::comb_writer_index_of(&self.comb_entries)));
        }
        self.comb_writer_index
            .as_ref()
            .and_then(|(_, index)| index.get(&id))
            .map(|writers| writers.iter().map(|&e| e as usize).collect())
            .unwrap_or_default()
    }

    /// The comb entries of `entries` that write each signal, in order.
    pub(super) fn comb_writer_index_of(entries: &[CombEntry]) -> HashMap<usize, Vec<u32>> {
        let mut index: HashMap<usize, Vec<u32>> = HashMap::default();
        for (eidx, entry) in entries.iter().enumerate() {
            for &w in &entry.cold.write_signal_ids {
                let writers = index.entry(w as usize).or_default();
                // An entry that lists a signal twice is one writer.
                if writers.last() != Some(&(eidx as u32)) {
                    writers.push(eidx as u32);
                }
            }
        }
        index
    }

    pub(super) fn exec_bulk_array_copy(&mut self, runs: &[super::comb_network::BulkCopyRun]) {
        let warn_x_on = self.warn_x;
        let has_forces = !self.forced_signals.is_empty();
        for run in runs {
            let mut dst_id = run.dst_first as isize;
            let mut src_id = run.src_first as isize;
            for _ in 0..run.len {
                let d = dst_id as usize;
                let s = src_id as usize;
                dst_id += run.dst_step;
                src_id += run.src_step;
                if d == s {
                    continue;
                }
                if is_packed_id(d) {
                    let val = self.cell_read(s);
                    let changed = self.packed.write(d, &val);
                    if changed {
                        self.table_modified = true;
                        self.note_packed_seg_dirty(d);
                    }
                } else {
                    if has_forces && self.forced_signals.contains_key(&d) {
                        continue;
                    }
                    let src_val = self.cell_read(s);
                    let resized = self.fit_value_to_signal(d, &src_val);
                    if self.signal_table[d] != resized {
                        if warn_x_on {
                            let (sv, sx) = resized.raw_bits();
                            let (dv, dx) = self.signal_table[d].raw_bits();
                            self.warn_x_note_bits(d, dv, dx, sv, sx);
                        }
                        self.mark_dirty_id(d);
                        write_sig!(self, d, resized);
                        self.table_modified = true;
                    }
                }
            }
        }
    }

    pub(super) fn mark_release_sources_dirty(&mut self, id: usize) {
        let mut sources: Vec<usize> = Vec::new();
        let mut constant_drivers: Vec<CombEntry> = Vec::new();
        for eidx in self.comb_writers_of(id) {
            let entry = &self.comb_entries[eidx];
            if entry.cold.read_signal_ids.is_empty() {
                constant_drivers.push(entry.clone());
            } else {
                sources.extend(entry.cold.read_signal_ids.iter().map(|&x| x as usize));
            }
        }
        for src_id in sources {
            if src_id < self.dirty_signals.len() && !self.dirty_signals[src_id] {
                self.dirty_signals[src_id] = true;
                self.dirty_list.push(src_id);
                self.dirty_any = true;
            }
        }
        // §10.6.2: a driver that reads no signal (`wire w = 4'h5;`,
        // `assign w = 4'h6;`) is never re-run by a dirty mark, so the
        // released net kept the forced value. Re-run it here; its value does
        // not depend on evaluation order.
        for entry in &constant_drivers {
            self.eval_released_comb_entry(entry);
        }
    }

    /// §10.6.2 / §21.2.1.7: evaluating a net's driver uses its declaration
    /// scope, then returns to the scope of the procedure doing the release.
    pub(super) fn eval_released_comb_entry(&mut self, entry: &CombEntry) {
        let scope = std::mem::take(&mut self.m_block_scope);
        let scope_id = self.m_block_scope_id;
        let active = self.m_block_active;
        self.eval_comb_entry_full(entry);
        self.m_block_scope = scope;
        self.m_block_scope_id = scope_id;
        self.m_block_active = active;
    }

    /// Level-BSP combinational settle (XEZIM_BSP_SETTLE=1). Reaches the SAME
    /// fixpoint as `settle_combinatorial_inner`, but drains triggered entries
    /// in a level-ordered wavefront: entries sharing a static level are
    /// mutually independent (no intra-level read-after-write), which is the
    /// structure a parallel intra-level eval (Stage 2) plugs into. Serial here.
    /// Isolated entries (copy/bytecode/gate) eval via `eval_comb_entry_isolated`
    /// against the signal table (taken into `view`); the rare AST entries via
    /// `eval_ast_comb_entry` (restores the table around the call). Per-write
    /// bookkeeping mirrors `write_sig!`. Falls back to canonical settle if
    /// levels are missing.
    /// Per-write bookkeeping the level-BSP drain must mirror from `write_sig!`
    /// beyond the has_xz / inline-bit mirrors it already keeps: the dirty-edge
    /// position (without it a comb-driven clock never fires its edge blocks
    /// under the dirty-edge scan), the VCD dirty mark and the force epochs.
    /// Value-trace and DPI value-change callbacks are not replayed here.
    #[inline(always)]
    pub(super) fn bsp_after_write(&mut self, id: usize) {
        self.note_edge_write(id);
        vcd_mark!(self, id);
        if (!self.active_force_exprs.is_empty() || !self.proc_assign_exprs.is_empty())
            && id < self.active_force_signal_epochs.len()
        {
            self.active_force_signal_epochs[id] =
                self.active_force_signal_epochs[id].wrapping_add(1);
            self.force_epoch_gen = self.force_epoch_gen.wrapping_add(1);
        }
    }

    pub(super) fn settle_combinatorial_bsp(&mut self) {
        if self.settling || !self.dirty_any {
            return;
        }
        if !self.sig_range_deps.is_empty() {
            return self.settle_combinatorial_inner();
        }
        let num_entries = self.comb_entries.len();
        if self.comb_level.len() != num_entries || num_entries == 0 {
            self.settle_combinatorial_inner();
            return;
        }
        self.settling = true;
        self.settle_calls += 1;
        if self.settle_triggered.len() < num_entries {
            self.settle_triggered.resize(num_entries, false);
        }
        let limit = self.settle_limit as u64;

        // --- seed (identical to settle_combinatorial_inner) ---
        for &eidx in &self.settle_triggered_list {
            self.settle_triggered[eidx] = false;
        }
        self.settle_triggered_list.clear();
        let skip_deferred_at_t0 = self.time == 0 && !self.comb_time0_fired;
        let seed_dirty_len = self.dirty_list.len();
        for seed_idx in 0..seed_dirty_len {
            let id = self.dirty_list[seed_idx];
            if self.dirty_signals[id] {
                self.dirty_signals[id] = false;
                if id + 1 < self.comb_dep_offsets.len() {
                    let lo = self.comb_dep_offsets[id] as usize;
                    let hi = self.comb_dep_offsets[id + 1] as usize;
                    for k in lo..hi {
                        let eidx = self.comb_dep_entries[k] as usize;
                        if skip_deferred_at_t0 && self.comb_entries[eidx].defer_at_time0 {
                            continue;
                        }
                        if !self.settle_triggered[eidx] {
                            self.settle_triggered[eidx] = true;
                            self.settle_triggered_list.push(eidx);
                        }
                    }
                }
            }
        }
        self.dirty_list.clear();
        self.dirty_any = false;
        let dirty_segs = std::mem::take(&mut self.dirty_packed_segs);
        for seg in dirty_segs {
            if seg < self.packed_seg_dirty.len() {
                self.packed_seg_dirty[seg] = false;
            }
            if let Some(deps) = self.packed_seg_deps.get(seg) {
                for &eidx_u32 in deps {
                    let eidx = eidx_u32 as usize;
                    if skip_deferred_at_t0 && self.comb_entries[eidx].defer_at_time0 {
                        continue;
                    }
                    if !self.settle_triggered[eidx] {
                        self.settle_triggered[eidx] = true;
                        self.settle_triggered_list.push(eidx);
                    }
                }
            }
        }
        for ui in 0..self.comb_unresolved_idx.len() {
            let eidx = self.comb_unresolved_idx[ui];
            if eidx < num_entries && !self.settle_triggered[eidx] {
                self.settle_triggered[eidx] = true;
                self.settle_triggered_list.push(eidx);
            }
        }
        // See `settle_combinatorial_inner`: the one-shot must not retire on a
        // static-init settle that runs before the comb graph is built.
        if self.time == 0 && !self.comb_time0_fired && !self.comb_entries.is_empty() {
            for ti in 0..self.comb_time0_idx.len() {
                let eidx = self.comb_time0_idx[ti];
                if eidx < num_entries && !self.settle_triggered[eidx] {
                    self.settle_triggered[eidx] = true;
                    self.settle_triggered_list.push(eidx);
                }
            }
            self.comb_time0_fired = true;
        }
        if self.settle_triggered_list.is_empty() {
            self.settling = false;
            return;
        }

        // --- wavefront drain ---
        let num_levels = self.comb_level.iter().copied().max().unwrap_or(0) as usize + 1;
        // Reuse persistent buckets (retain capacity across calls); grow once.
        let mut buckets = std::mem::take(&mut self.bsp_buckets);
        if buckets.len() < num_levels {
            buckets.resize_with(num_levels, Vec::new);
        }
        for b in buckets.iter_mut() {
            b.clear();
        }
        let mut seed_list = std::mem::take(&mut self.settle_triggered_list);
        let mut next_seed = std::mem::take(&mut self.bsp_next_seed);
        next_seed.clear();
        let mut view = std::mem::take(&mut self.signal_table);
        let caller_regs = self.enter_private_regs();
        let mut vm_regs = self.vm_regs_pool.pop().unwrap_or_default();
        let mut dirtied: Vec<u32> = Vec::new();
        let mut par_scratch: Vec<usize> = Vec::new();
        let mut sweeps = 0u64;

        loop {
            sweeps += 1;
            if sweeps > limit {
                break;
            }
            for &e in &seed_list {
                if self.settle_triggered[e] {
                    buckets[self.comb_level[e] as usize].push(e);
                }
            }
            seed_list.clear();
            for l in 0..num_levels {
                // Width diagnostic: count entries actually evaluated at this
                // level this sweep (steady-state only) to gauge intra-level
                // parallelism. Cheap pre-scan of still-triggered entries.
                if self.bsp_widths_on && self.time > 0 && !buckets[l].is_empty() {
                    let mut w = 0usize;
                    for &e in &buckets[l] {
                        if self.settle_triggered[e] {
                            w += 1;
                        }
                    }
                    if w > 0 {
                        let b = if w == 1 {
                            0
                        } else if w < 16 {
                            1
                        } else if w < 64 {
                            2
                        } else if w < 256 {
                            3
                        } else if w < 1024 {
                            4
                        } else {
                            5
                        };
                        self.bsp_width_buckets[b] += w as u64;
                    }
                }
                // Parallel intra-level batch (Stage 2): when enabled and the
                // level is wide, evaluate its par_safe entries across worker
                // threads. Within a level every entry reads only lower,
                // already-finalized levels, and par_safe guarantees single-writer
                // outputs, so concurrent eval against the shared `view` is
                // race-free (disjoint writes). Non-par entries fall through to
                // the serial drain below.
                if self.bsp_par && buckets[l].len() >= self.bsp_par_threshold {
                    par_scratch.clear();
                    for &eidx in &buckets[l] {
                        if self.settle_triggered[eidx] && self.comb_par_safe[eidx] {
                            self.settle_triggered[eidx] = false;
                            par_scratch.push(eidx);
                        }
                    }
                    if par_scratch.len() >= self.bsp_par_threshold {
                        self.entry_evals += par_scratch.len() as u64;
                        if self.in_pre_process_settle {
                            for &eidx in &par_scratch {
                                if self.comb_entries[eidx].defer_at_time0 {
                                    self.t0_deferred_ran.insert(eidx);
                                }
                            }
                        }
                        dirtied.clear();
                        let nthreads = std::thread::available_parallelism()
                            .map(|x| x.get().min(8))
                            .unwrap_or(2)
                            .min(par_scratch.len())
                            .max(1);
                        let chunk = par_scratch.len().div_ceil(nthreads);
                        let two_state: &[bool] = &self.signal_two_state;
                        let copies: Vec<_> = par_scratch.iter().map(|&i| {
                            super::isolated_gates::parallel_copy(&self.comb_entries[i].item)
                                .expect("parallel eligibility only admits resolved copies")
                        }).collect();
                        let input = view.as_slice();
                        // Workers read the finalized earlier levels and return
                        // values. The main thread is the only signal writer.
                        let results: Vec<_> = std::thread::scope(|s| {
                            let mut handles = Vec::with_capacity(nthreads);
                            for part in copies.chunks(chunk) {
                                handles.push(s.spawn(move || {
                                    let mut writes = Vec::new();
                                    for &(src, dsts) in part {
                                        let (v, x) = input[src].raw_bits();
                                        for &dst in dsts {
                                            let (v, x) = if two_state.get(dst).copied().unwrap_or(false) {
                                                (v & !x, 0)
                                            } else {
                                                (v, x)
                                            };
                                            if input[dst].raw_bits() != (v, x) {
                                                writes.push((dst, v, x));
                                            }
                                        }
                                    }
                                    writes
                                }));
                            }
                            handles.into_iter().map(|h| h.join().unwrap()).collect()
                        });
                        for (id, v, x) in results.into_iter().flatten() {
                            if view[id].set_inline_bits(v, x) {
                                dirtied.push(id as u32);
                            }
                        }
                        // Bookkeeping for changed signals (isolated writes only
                        // touched `view`).
                        for &id_u in dirtied.iter() {
                            let id = id_u as usize;
                            let (vv, xx) = view[id].raw_bits();
                            if id < self.signal_has_xz.len() {
                                self.signal_has_xz[id] = if xx != 0 { 1 } else { 0 };
                            }
                            if id < self.signal_inline_bits.len() {
                                self.signal_inline_bits[id] = [vv, xx];
                            }
                            if self.event_measure
                                && !self.armed_edge
                                && id < self.sig_last_change.len()
                            {
                                self.sig_last_change[id] = self.event_phase;
                            }
                            self.note_armed_write(id);
                            self.bsp_after_write(id);
                        }
                        self.table_modified = true;
                        // Propagate to dependents (serial, after the barrier).
                        for &id_u in dirtied.iter() {
                            let id = id_u as usize;
                            if id + 1 < self.comb_dep_offsets.len() {
                                let lo = self.comb_dep_offsets[id] as usize;
                                let hi = self.comb_dep_offsets[id + 1] as usize;
                                for k in lo..hi {
                                    let dep = self.comb_dep_entries[k] as usize;
                                    if !self.settle_triggered[dep] {
                                        self.settle_triggered[dep] = true;
                                        let dl = self.comb_level[dep] as usize;
                                        if dl > l {
                                            buckets[dl].push(dep);
                                        } else {
                                            next_seed.push(dep);
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        // Too few par entries after filtering — re-arm so the
                        // serial drain below handles them.
                        for &eidx in &par_scratch {
                            self.settle_triggered[eidx] = true;
                        }
                    }
                }
                let mut bi = 0;
                while bi < buckets[l].len() {
                    let eidx = buckets[l][bi];
                    bi += 1;
                    if !self.settle_triggered[eidx] {
                        continue;
                    }
                    self.settle_triggered[eidx] = false;
                    self.entry_evals += 1;
                    if self.in_pre_process_settle && self.comb_entries[eidx].defer_at_time0 {
                        self.t0_deferred_ran.insert(eidx);
                    }
                    dirtied.clear();
                    let is_ast = matches!(
                        self.comb_entries[eidx].item,
                        CombItem::ContAssign { .. } | CombItem::AlwaysBlock { .. }
                    );
                    // Isolated eval for non-AST entries; if it reports the block
                    // uses an insn it can't handle, discard the partial result
                    // and fall through to the full &mut self path below.
                    // NBA-bearing blocks MUST use the full path so their
                    // deferred NBAs are scheduled (isolated eval drops them).
                    let mut needs_full = is_ast || self.comb_has_nba[eidx];
                    if !needs_full {
                        let supported = self.eval_comb_entry_isolated(
                            eidx,
                            &mut view,
                            &mut vm_regs,
                            &mut dirtied,
                        );
                        if supported {
                            // Replicate write_sig! bookkeeping for changed
                            // signals (eval_comb_entry_isolated only mutates view).
                            for &id_u in dirtied.iter() {
                                let id = id_u as usize;
                                let (v, x) = view[id].raw_bits();
                                if id < self.signal_has_xz.len() {
                                    self.signal_has_xz[id] = if x != 0 { 1 } else { 0 };
                                }
                                if id < self.signal_inline_bits.len() {
                                    self.signal_inline_bits[id] = [v, x];
                                }
                                if self.event_measure
                                    && !self.armed_edge
                                    && id < self.sig_last_change.len()
                                {
                                    self.sig_last_change[id] = self.event_phase;
                                }
                                self.note_armed_write(id);
                                self.bsp_after_write(id);
                            }
                            self.table_modified = true;
                        } else {
                            dirtied.clear();
                            needs_full = true;
                        }
                    }
                    if needs_full {
                        // Full path needs the table back on self; `self.vm_regs`
                        // already holds its private frame from `enter_private_regs`.
                        self.signal_table = std::mem::take(&mut view);
                        // SAFETY: eval_comb_entry_full never mutates
                        // self.comb_entries — the canonical settle runs the same
                        // eval with comb_entries taken OUT (empty), proving the
                        // eval path neither reads nor writes it. A raw shared
                        // ref avoids cloning the whole CombEntry (compiled
                        // bytecode / AST stmt) on every NBA/AST entry, which was
                        // the dominant `process`-time cost on c910.
                        let entry: &CombEntry =
                            unsafe { &*(&self.comb_entries[eidx] as *const CombEntry) };
                        self.eval_comb_entry_full(entry);
                        view = std::mem::take(&mut self.signal_table);
                        for i in 0..self.dirty_list.len() {
                            let id = self.dirty_list[i];
                            if self.dirty_signals[id] {
                                self.dirty_signals[id] = false;
                                dirtied.push(id as u32);
                            }
                        }
                        self.dirty_list.clear();
                        self.dirty_any = false;
                    }
                    // Propagate changed signals to their comb dependents.
                    for &id_u in dirtied.iter() {
                        let id = id_u as usize;
                        if id + 1 < self.comb_dep_offsets.len() {
                            let lo = self.comb_dep_offsets[id] as usize;
                            let hi = self.comb_dep_offsets[id + 1] as usize;
                            for k in lo..hi {
                                let dep = self.comb_dep_entries[k] as usize;
                                if dep == eidx && self.comb_self_exempt[eidx] {
                                    continue;
                                }
                                if !self.settle_triggered[dep] {
                                    self.settle_triggered[dep] = true;
                                    let dl = self.comb_level[dep] as usize;
                                    if dl > l {
                                        buckets[dl].push(dep);
                                    } else {
                                        next_seed.push(dep);
                                    }
                                }
                            }
                        }
                    }
                    // Propagate changed packed-arena segments to their comb dependents.
                    if !self.dirty_packed_segs.is_empty() {
                        let dirty_segs = std::mem::take(&mut self.dirty_packed_segs);
                        for seg in dirty_segs {
                            if seg < self.packed_seg_dirty.len() {
                                self.packed_seg_dirty[seg] = false;
                            }
                            if let Some(deps) = self.packed_seg_deps.get(seg) {
                                for &dep_u32 in deps {
                                    let dep = dep_u32 as usize;
                                    if dep == eidx && self.comb_self_exempt[eidx] {
                                        continue;
                                    }
                                    if !self.settle_triggered[dep] {
                                        self.settle_triggered[dep] = true;
                                        let dl = self.comb_level[dep] as usize;
                                        if dl > l {
                                            buckets[dl].push(dep);
                                        } else {
                                            next_seed.push(dep);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                buckets[l].clear();
            }
            if next_seed.is_empty() {
                break;
            }
            std::mem::swap(&mut seed_list, &mut next_seed);
            next_seed.clear();
        }

        self.signal_table = view;
        self.vm_regs_pool.push(vm_regs);
        self.leave_private_regs(caller_regs);
        // Restore reusable buffers (retain capacity for the next call).
        seed_list.clear();
        self.settle_triggered_list = seed_list;
        next_seed.clear();
        self.bsp_next_seed = next_seed;
        self.bsp_buckets = buckets;
        self.dirty_list.clear();
        self.dirty_any = false;
        self.settling = false;
    }

    /// BSP-settle shadow comparator (XEZIM_BSP_SHADOW=1). Per settle: snapshot
    /// pre-state, run canonical (truth), restore pre-state, run BSP, diff, and
    /// abort at the first divergent signal with its name. The sim evolves on the
    /// CANONICAL result (always completes).
    pub(super) fn settle_combinatorial_bsp_shadow(&mut self) {
        if self.settling || !self.dirty_any {
            return;
        }
        if self.time == 0 {
            // time-0 init settle is enormous; run BSP only, no compare.
            self.settle_combinatorial_bsp();
            return;
        }
        if self.dirty_list.len() > 256 {
            self.settle_combinatorial_inner();
            return;
        }
        let pre_dirty_list = self.dirty_list.clone();
        let pre_dirty_any = self.dirty_any;
        let pre_time0 = self.comb_time0_fired;
        let pre_table = self.signal_table.clone();

        self.settle_combinatorial_inner(); // canonical = truth

        let canon = std::mem::replace(&mut self.signal_table, pre_table);
        self.dirty_any = pre_dirty_any;
        for &id in &pre_dirty_list {
            self.dirty_signals[id] = true;
        }
        self.dirty_list = pre_dirty_list;
        self.comb_time0_fired = pre_time0;
        self.settle_combinatorial_bsp();

        let n = canon.len().min(self.signal_table.len());
        let mut diffs = 0u64;
        let mut shown = 0;
        for sid in 0..n {
            let (cv, cx) = canon[sid].raw_bits();
            let (pv, px) = self.signal_table[sid].raw_bits();
            if cv == pv && cx == px {
                continue;
            }
            diffs += 1;
            if shown < 16 {
                shown += 1;
                eprintln!(
                    "[BSP-SHADOW] time={} diff sid={} '{}' canon=(v{:#x},x{:#x}) bsp=(v{:#x},x{:#x})",
                    self.time,
                    sid,
                    self.name_for_id(sid),
                    cv,
                    cx,
                    pv,
                    px,
                );
            }
        }
        self.signal_table = canon; // sim continues on canonical
        if diffs > 0 {
            eprintln!(
                "[BSP-SHADOW] time={} FIRST divergence: {} signals differ — aborting",
                self.time, diffs
            );
            self.abort_run();
            return;
        }
        self.bsp_shadow_checks += 1;
        if self.bsp_shadow_checks % 5000 == 0 {
            eprintln!(
                "[BSP-SHADOW] checked {} time>0 settles, no divergence (now time={})",
                self.bsp_shadow_checks, self.time
            );
        }
    }

    /// The elaborator has already scaled each delay expression to global ticks.
    pub(super) fn eval_driver_delays(&mut self, exprs: &[Option<Expression>; 3]) -> [Option<u64>; 3] {
        exprs.each_ref().map(|expr| {
            expr.as_ref().map(|e| apply_delay_mode(self.eval_delay_ticks(e)))
        })
    }

    /// AST comb-entry eval (`CombItem::ContAssign` / `AlwaysBlock`). These need
    /// the full `&mut self` interpreter (`eval_expr_ctx` / `exec_statement`), so
    /// they can't go through `eval_comb_entry_isolated`. Factored out of the
    /// `settle_combinatorial_inner` match so the canonical settle and a future
    /// level-BSP settle driver share one implementation. `entry` borrows the
    /// caller's (taken) comb-entry list, not `self`. Behavior is identical to
    /// the former inline arms (signal_table writes + dirty bookkeeping).
    /// Per-AST-eval CA timing: only profile when `profile_timing` is on; the
    /// count is meaningful regardless but only consumed by verbose chatter.
    #[inline]
    fn prof_ast_ca(&mut self, t: &Option<std::time::Instant>) {
        if let Some(t) = t {
            self.prof_settle_ca_ns += t.elapsed().as_nanos() as u64;
        }
        self.prof_settle_ca_count += 1;
    }

    /// A continuous assign whose RHS is an untyped assignment pattern and
    /// whose target is an unpacked aggregate (whole record, unpacked-struct
    /// member, unpacked-array member) is spread member-wise across the leaf
    /// signals, mirroring the procedural blocking path in execution.rs. Called
    /// from `eval_ast_comb_entry` only when `eval_pattern_for_lvalue` could
    /// not re-pack the target (returned None) and there is no delay.
    fn spread_ast_ca_pattern(&mut self, lhs: &Expression, rhs: &Expression) -> bool {
        let ExprKind::AssignmentPattern(items) = &self.unpacked_pattern(rhs).kind else {
            return false;
        };
        if items.is_empty() {
            return false;
        }
        if matches!(&lhs.kind, ExprKind::Ident(_)) {
            self.pattern_aggregate_names(lhs)
                .into_iter()
                .any(|n| self.assign_pattern_aggregate(&n, items))
        } else {
            self.assign_pattern_element(lhs, rhs)
                || match self.flat_member_name(lhs) {
                    Some(flat) => self.assign_pattern_flat(&flat, items),
                    None => false,
                }
        }
    }

    /// Per-AST-eval always-block timing (see [`Self::prof_ast_ca`]).
    #[inline]
    fn prof_ast_ab(&mut self, t: &Option<std::time::Instant>) {
        if let Some(t) = t {
            self.prof_settle_ab_ns += t.elapsed().as_nanos() as u64;
        }
        self.prof_settle_ab_count += 1;
    }

    /// §23.9: install the scope a combinational entry's bare names are
    /// declared in (see `activation_scope`) and return the one it replaces,
    /// for the caller to restore. Without it a bare name followed the resolve
    /// hint, which an earlier hierarchical reference of the same statement
    /// had moved into the instance it names (`ar[0].a = a` read `ar[0].a`),
    /// or took the scope of the process whose write started this settle. The
    /// entry's `scope_hint` is a guess from the names it uses, so it is not
    /// enough. An assignment without a known scope keeps the hint-first order.
    pub(super) fn enter_comb_scope(&self, entry: &CombEntry) -> Option<String> {
        let scope = entry.cold.rhs_time_scope.as_deref().map(str::to_string);
        self.activation_scope.replace(scope)
    }

    pub(super) fn eval_ast_comb_entry(&mut self, entry: &CombEntry) {
        let saved_activation = self.enter_comb_scope(entry);
        self.eval_ast_comb_entry_scoped(entry);
        *self.activation_scope.borrow_mut() = saved_activation;
    }

    fn eval_ast_comb_entry_scoped(&mut self, entry: &CombEntry) {
        match &entry.item {
            CombItem::ContAssign {
                lhs,
                rhs,
                delay: explicit_delay,
                delay_target,
                delay_exprs,
                hdl_delay,
            } => {
                if *hdl_delay {
                    for &w in &entry.cold.write_signal_ids {
                        self.note_late_driver(w as usize);
                    }
                }
                if let Some(c) = entry.cold.cov {
                    self.cov_count(c);
                }
                let delay_target = delay_target.as_deref().copied();
                let scope_hint = entry.cold.scope_hint.clone();
                let t_entry = self.profile_timing.then(std::time::Instant::now);
                let saved_hint = self.name_resolve_hint.borrow().clone();
                // §23.6: top-scope work must clear the caller's instance hint.
                *self.name_resolve_hint.borrow_mut() = scope_hint.clone();
                let mut lhs_id = self.get_lhs_signal_id(lhs);
                if scope_hint.is_none() {
                    // The bare-lhs resolve above can itself need the hint
                    // (an instance-scoped CA whose lhs is a bare name) — the
                    // entry's pre-resolved write id breaks that cycle. Without
                    // it, a submodule pattern CA (`assign r = '{hi: p.lo,…}`)
                    // read its operands UNSCOPED and produced x.
                    let hint_id = lhs_id.or_else(|| entry.cold.write_signal_ids.first().map(|&x| x as usize));
                    if let Some(id) = hint_id {
                        if let Some(full) = self.name_opt(id) {
                            if let Some((parent, _)) = full.rsplit_once('.') {
                                *self.name_resolve_hint.borrow_mut() = Some(parent.to_string());
                            }
                        }
                    }
                    if lhs_id.is_none() {
                        lhs_id = self.get_lhs_signal_id(lhs);
                    }
                }
                // A HIERARCHICAL lhs writes into a foreign scope, but the RHS
                // is lexical to the WRITING scope. The lhs resolution above
                // ratchets name_resolve_hint to the TARGET's parent, under
                // which a bare RHS name binds to a same-named net inside the
                // target — a TB `assign dut.core.rst_in = grst_l` read the
                // DUT's own dead `grst_l` and forwarded x forever (its clock
                // sibling worked only because that name had no deep twin).
                // Restore the entry's own hint before evaluating the RHS.
                // Bare-lhs entries keep the write-derived hint set above —
                // their operands ARE target-scoped (submodule pattern CAs).
                fn lhs_is_hier(e: &Expression) -> bool {
                    match &e.kind {
                        ExprKind::MemberAccess(bx_member_access) => { let expr = &bx_member_access.expr; lhs_is_hier(expr) },
            ExprKind::Index { expr, .. } => { lhs_is_hier(expr) },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; lhs_is_hier(expr) },
                        ExprKind::Ident(h) => {
                            h.path.len() > 1
                                || h.path.first().is_some_and(|s| s.name.name.contains('.'))
                        }
                        _ => false,
                    }
                }
                if lhs_is_hier(lhs) {
                    *self.name_resolve_hint.borrow_mut() = scope_hint.clone();
                }
                let w = self.infer_lhs_width(lhs);
                // §10.8, §10.9: a pattern takes the net's declared type.
                let saved_ts = self.timescale_scope_override.replace(
                    entry
                        .cold
                        .rhs_time_scope
                        .as_deref()
                        .unwrap_or_default()
                        .to_owned(),
                );
                // Coalesced whole-unpacked-struct continuous call (`assign s = f(args);`):
                // evaluate `f(args)` ONCE and scatter its result across every leaf signal,
                // rather than re-running `f` N times inside per-member drivers.
                if *explicit_delay == 0
                    && !*hdl_delay
                    && delay_exprs.is_none()
                    && matches!(rhs.kind, ExprKind::Call(_))
                    && entry.cold.write_signal_ids.len() >= 2
                    && let Some(flat) = self.flat_member_name(lhs)
                {
                    let (dst, spread_su) = self.struct_copy_target(flat);
                    if let Some(su) = spread_su
                        && !self.has_dynamic_array(&dst)
                        && !self.has_array_entry(&dst)
                        && !self.names_nd_subarray(&dst)
                        && !self.has_assoc_entry(&dst)
                    {
                        self.pending_ret_struct = None;
                        let v = self.eval_expr(rhs);
                        let spread = self.spread_into_unpacked_struct(&dst, &su, &v);
                        if spread {
                            if self.pending_ret_struct.is_some() {
                                self.copy_ret_struct_colls(&dst, &su);
                            }
                            self.timescale_scope_override = saved_ts;
                            *self.name_resolve_hint.borrow_mut() = saved_hint;
                            self.prof_ast_ca(&t_entry);
                            return;
                        }
                    }
                }
                let rhs_is_call = matches!(rhs.kind, ExprKind::Call(_));
                if rhs_is_call {
                    self.pending_ret_collection = None;
                }
                let packed_pattern = self.eval_pattern_for_lvalue(lhs, rhs);
                let rvalue_unpacked = self.unpacked_pattern(rhs);
                // §10.9/§10.10: an untyped assignment pattern on an unpacked
                // aggregate target whose leaves are separate signals (an
                // unpacked struct member, an unpacked-array member, a whole
                // record) is spread member-wise — `eval_pattern_for_lvalue`
                // above can only re-pack a target it can view as packed, so
                // it returns None for these and the fallback `eval_expr_ctx`
                // collapses the whole pattern into one scalar, zeroing the
                // leaves (`assign s.p = '{default:6};` gave 0,0,0,0 instead
                // of 6,6,6,6). Mirror the procedural blocking path: spread
                // across the flattened leaf names immediately. Only when
                // there is no delay — a delayed assign must stay on the
                // collapse path (which is what it did before).
                if *explicit_delay == 0
                    && !*hdl_delay
                    && delay_exprs.is_none()
                    && packed_pattern.is_none()
                    && matches!(rvalue_unpacked.kind, ExprKind::AssignmentPattern(_))
                    && self.spread_ast_ca_pattern(lhs, rhs)
                {
                    self.timescale_scope_override = saved_ts;
                    *self.name_resolve_hint.borrow_mut() = saved_hint;
                    self.prof_ast_ca(&t_entry);
                    return;
                }
                // §10.3.3, §10.9.1: delayed, the pattern's leaves take the
                // values the spread above gives them, each on its own signal.
                if (*explicit_delay > 0 || *hdl_delay || delay_exprs.is_some())
                    && packed_pattern.is_none()
                    && matches!(rvalue_unpacked.kind, ExprKind::AssignmentPattern(_))
                    && let Some(leaves) = self.delayed_pattern_leaves(lhs, rhs)
                {
                    let runtime = delay_exprs.as_deref().map(|exprs| self.eval_driver_delays(exprs));
                    self.timescale_scope_override = saved_ts;
                    let delay = match runtime {
                        Some([Some(rise), _, _]) => rise,
                        _ => *explicit_delay,
                    };
                    let runtime = runtime.map(|[_, fall, off]| (fall, off));
                    self.schedule_delayed_leaves(lhs, leaves, delay, delay_target, runtime, *hdl_delay);
                    *self.name_resolve_hint.borrow_mut() = saved_hint;
                    self.prof_ast_ca(&t_entry);
                    return;
                }
                let val = match packed_pattern {
                    Some(v) => v.resize_for_assign(w),
                    None => self.eval_expr_ctx(rhs, w).resize_for_assign(w),
                };
                if rhs_is_call
                    && *explicit_delay == 0
                    && !*hdl_delay
                    && delay_exprs.is_none()
                    && self.pending_ret_collection.is_some()
                    && self.assign_pending_ret_collection(lhs)
                {
                    self.timescale_scope_override = saved_ts;
                    *self.name_resolve_hint.borrow_mut() = saved_hint;
                    self.prof_ast_ca(&t_entry);
                    return;
                }
                let runtime = delay_exprs.as_deref().map(|exprs| self.eval_driver_delays(exprs));
                self.timescale_scope_override = saved_ts;
                let delay = if let Some([Some(rise), _, _]) = runtime {
                    rise
                } else if *explicit_delay > 0 {
                    *explicit_delay
                } else {
                    lhs_id
                        .and_then(|id| self.sdf_delays.get(id).copied())
                        .unwrap_or(0)
                };
                // §30.4: the target selects bits of nets with a specify path
                // (or SDF) delay; `schedule_delayed_cont_lhs` finds each one.
                let delayed_bits = delay == 0
                    && runtime.is_none()
                    && lhs_id.is_none()
                    && !self.sdf_delays.is_empty()
                    && entry.cold.write_signal_ids.iter().any(|&id| {
                        self.sdf_delays.get(id as usize).copied().unwrap_or(0) > 0
                    });
                // A packed segment wakes all of its readers. Only redrive
                // cells whose source changed, preserving deposits (§38.34).
                let copy_ids = if delay == 0 && matches!(rhs.kind, ExprKind::Index { .. }) {
                    let cell = |e: &Expression| {
                        let (base, idx) = Self::const_elem_ref(e, &self.module)?;
                        self.elem_cell(&base, &idx)
                    };
                    cell(lhs)
                        .zip(cell(rhs))
                        .filter(|&(_, src)| is_packed_id(src))
                } else {
                    None
                };
                // A parent actual can share its leaf name with the formal.
                // Use the resolved cell rather than the destination scope.
                let val = match copy_ids {
                    Some((_, src)) if !*hdl_delay && runtime.is_none() => self.cell_read(src),
                    _ => val,
                };
                if let Some(ids) = copy_ids {
                    if self.packed_array_copy_values.get(&ids) == Some(&val) {
                        *self.name_resolve_hint.borrow_mut() = saved_hint;
                        self.prof_ast_ca(&t_entry);
                        return;
                    }
                    self.packed_array_copy_values.insert(ids, val.clone());
                }
                // Runtime-annotatable vector receivers keep the same time-zero
                // initialization as the direct port-copy path. Explicit HDL
                // delays still apply to initialization (§10.3.3).
                let initialize_sdf_input = self.time == 0 && delay > 0 && *explicit_delay == 0
                    && runtime.is_none()
                    && lhs_id.is_some_and(|id| self.is_annotatable_vector_port(id));
                if let Some(id) = lhs_id
                    && self.time > 0
                    && self.has_sdf_interconnect_bits(id)
                {
                    let value = self.fit_value_to_signal(id, &val);
                    self.schedule_sdf_interconnect_bits(id, value);
                } else if !initialize_sdf_input
                    && (runtime.is_some() || delay > 0 || delayed_bits || *hdl_delay
                        || delay_target.is_some_and(|t| t.select_delays.is_some())
                        || lhs_id.is_some_and(|id| {
                            self.gate_fall_delay_by_id.contains_key(&id)
                                || self.gate_off_delay_by_id.contains_key(&id)
                                || self.module_paths.as_ref()
                                    .is_some_and(|mp| mp.table_of(id).is_some())
                        }))
                {
                    if let Some(id) = lhs_id {
                        // §10.3.3: a delayed continuous assignment must still
                        // normalize real<->integral like the immediate path
                        // (a `real` target driven by an int, or an int target
                        // driven by a real) before the value is scheduled.
                        let val = if self.signal_real[id] {
                            self.fit_value_to_signal(id, &val)
                        } else if val.is_real {
                            Self::real_to_int(val.to_f64(), self.signal_widths[id])
                        } else {
                            self.two_state_fit(id, val)
                        };
                        if self.signal_table[id] != val {
                            if !self.delayed_update_pending_is(id, &val) {
                                self.schedule_delayed_transition(id, val, delay, delay_target,
                                    runtime.map(|[_, fall, off]| (fall, off)), *hdl_delay);
                            }
                        } else {
                            self.cancel_delayed(id);
                        }
                    } else {
                        self.schedule_delayed_cont_lhs(
                            lhs,
                            &val,
                            delay,
                            delay_target,
                            runtime.map(|[_, fall, off]| (fall, off)),
                            *hdl_delay,
                        );
                    }
                } else if let Some(id) = lhs_id {
                    let width = self.signal_widths[id];
                    let mut resized = if self.signal_real[id] {
                        self.fit_value_to_signal(id, &val)
                    } else if val.is_real {
                        Self::real_to_int(val.to_f64(), width)
                    } else {
                        val.resize(width)
                    };
                    resized.is_signed = self.signal_signed[id];
                    if self.signal_table[id] != resized {
                        self.mark_dirty_id(id);
                        write_sig!(self, id, resized);
                        self.table_modified = true;
                    }
                } else {
                    self.assign_value(lhs, &val);
                }
                *self.name_resolve_hint.borrow_mut() = saved_hint;
                self.prof_ast_ca(&t_entry);
            }
            CombItem::AlwaysBlock { stmt, .. } => {
                let always_pid = entry.cold.always_pid;
                if self.always_inactive_any
                    && always_pid.is_some_and(|p| self.is_always_pid_inactive(p))
                {
                    return;
                }
                let scope_hint = entry.cold.scope_hint.clone();
                let t_entry = self.profile_timing.then(std::time::Instant::now);
                let saved_hint = self.name_resolve_hint.borrow().clone();
                // §23.6: top-scope work must clear the caller's instance hint.
                *self.name_resolve_hint.borrow_mut() = scope_hint.clone();
                self.settle_prev_values.clear();
                for &id in &entry.cold.write_signal_ids {
                    let id = id as usize;
                    self.settle_prev_values
                        .push((id, self.signal_table[id].clone()));
                }
                // §20.3.1, §20.3.3: time calls use the block's module.
                // An absent name hint still needs an explicit top override;
                // None would inherit the last scheduled process's timescale.
                let saved_ts = self.timescale_scope_override.take();
                self.timescale_scope_override = Some(scope_hint.clone().unwrap_or_default());
                if !self.deferred_asserts.is_empty() || !self.pending_unique_violations.is_empty() {
                    if let Some(pid) = always_pid {
                        self.flush_deferred_reports(pid);
                    }
                }
                let saved_pid = always_pid.map(|p| std::mem::replace(&mut self.current_pid, p));
                self.exec_statement(stmt);
                if let Some(p) = saved_pid {
                    self.current_pid = p;
                }
                self.timescale_scope_override = saved_ts;
                *self.name_resolve_hint.borrow_mut() = saved_hint;
                for i in 0..self.settle_prev_values.len() {
                    let (id, ref old_val) = self.settle_prev_values[i];
                    if self.signal_table[id] != *old_val {
                        if !self.dirty_signals[id] {
                            self.dirty_signals[id] = true;
                            self.dirty_list.push(id);
                        }
                        self.dirty_any = true;
                    }
                }
                self.prof_ast_ab(&t_entry);
            }
            _ => {}
        }
    }

    /// §10.3.3: a delayed assignment captures each destination and its bits
    /// at evaluation time. Use the same physical offsets as clocking drives.
    fn schedule_delayed_cont_lhs(
        &mut self,
        lhs: &Expression,
        value: &Value,
        rise: u64,
        target: Option<DelayTarget>,
        runtime: Option<(Option<u64>, Option<u64>)>,
        hdl: bool,
    ) {
        match &lhs.kind {
            ExprKind::Paren(inner) => {
                self.schedule_delayed_cont_lhs(inner, value, rise, target, runtime, hdl);
                return;
            }
            ExprKind::Concatenation(parts) => {
                let mut low = 0usize;
                for part in parts.iter().rev() {
                    let width = self.infer_lhs_width(part) as usize;
                    if width != 0 {
                        let bits = value.range_select(low + width - 1, low);
                        self.schedule_delayed_cont_lhs(part, &bits, rise, None, runtime, hdl);
                        low += width;
                    }
                }
                return;
            }
            _ => {}
        }

        // §10.3 Table 10-1: the selects of a target are constant. One that is
        // not is read once per update and the target is then read with its
        // value; an x or z select writes nothing (§11.5.1, §7.4.6).
        let key = (lhs as *const Expression as usize, lhs.span.start, lhs.span.end);
        let mut vals = Vec::new();
        let fixed;
        let lhs = match self.delayed_select_values(lhs, &mut vals) {
            Some(false) => return,
            Some(true) if !vals.is_empty() => {
                let mut e = lhs.clone();
                Self::fix_delayed_selects(&mut e, &mut vals.iter());
                fixed = e;
                &fixed
            }
            _ => lhs,
        };

        let selected;
        let (value, member_select) = match self.packed_member_select_bits(lhs) {
            Some(None) => return,
            Some(Some(bits)) => {
                selected = value.resize(bits.value_width).range_select(
                    (bits.skip + bits.width - 1) as usize,
                    bits.skip as usize,
                );
                (&selected, Some((bits.id, bits.lo, bits.width)))
            }
            None => (value, None),
        };
        let slice = member_select
            .or_else(|| {
                let (name, lo, width) = self.packed_struct_member_slice(lhs)?;
                Some((self.resolve_signal_id(&name)?, lo, width))
            })
            .or_else(|| {
                // A raw index range (an element of a packed array) places the
                // target only when it is as wide as the target.
                let (id, lo, width, plain) = self.drive_select_bits(lhs)?;
                (plain || width == self.infer_lhs_width(lhs)).then_some((id, lo, width))
            });
        if let Some((id, lo, width)) = slice {
            self.schedule_delayed_bits(id, lo, width, value, rise, target, runtime, hdl);
        } else if let Some(id) = self.delayed_whole_target(lhs) {
            let value = self.fit_value_to_signal(id, value);
            let rise = if rise == 0 {
                self.sdf_delays.get(id).copied().unwrap_or(0)
            } else {
                rise
            };
            if self.signal_table[id] == value {
                self.cancel_delayed(id);
            } else if !self.delayed_update_pending_is(id, &value) {
                self.schedule_delayed_transition(id, value, rise, target, runtime, hdl);
            }
        } else if !self.schedule_delayed_placed(lhs, key, vals, value, rise, target, runtime, hdl) {
            self.drive_unplaced_delayed(lhs, value, rise, runtime, hdl);
        }
    }

    /// §10.3.3: schedule bits `lo..lo + width` of `id` to take `value`, with
    /// the fall and turn-off delays that apply to this slice.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn schedule_delayed_bits(
        &mut self,
        id: usize,
        lo: u32,
        width: u32,
        value: &Value,
        rise: u64,
        target: Option<DelayTarget>,
        runtime: Option<(Option<u64>, Option<u64>)>,
        hdl: bool,
    ) {
        let value = self.two_state_fit(id, value.resize(width));
        let rise = if rise == 0 { self.sdf_delays.get(id).copied().unwrap_or(0) } else { rise };
        let rise = if !hdl && runtime.is_none() {
            self.interconnect_rise(id, rise)
        } else {
            rise
        };
        let fall_off = runtime
            .or(target.and_then(|t| t.select_delays))
            .or_else(|| {
                // §10.3.3: a concatenation or packed-struct member
                // reaches here without a select_delays target; fall and
                // turn-off delays were recorded per constituent net in
                // `comb_compilation` and apply per slice.
                let f = self.gate_fall_delay_by_id.get(&id).copied();
                let o = self.gate_off_delay_by_id.get(&id).copied();
                (f.or(o)).map(|_| (f, o))
            });
        let delay = if let Some((fall, off)) = fall_off {
            let old = self.signal_table[id].range_select((lo + width - 1) as usize, lo as usize);
            let vector = width > 1 || target.is_some_and(|t| t.vector);
            Self::transition_delay(&value, &old, rise, fall, off, vector)
        } else {
            rise
        };
        self.schedule_delayed_slice(id, lo, width, &value, delay, hdl);
    }

    /// The signal a delayed target names whole: a name, or a select or member
    /// that is exactly one cell (`n[1]`, `s.m`).
    fn delayed_whole_target(&mut self, lhs: &Expression) -> Option<usize> {
        let id = self.get_lhs_signal_id(lhs)?;
        (matches!(lhs.kind, ExprKind::Ident(_)) || self.signal_widths[id] == self.infer_lhs_width(lhs))
            .then_some(id)
    }

    /// One select of a delayed target: None when it is x or z, `Some(None)`
    /// when it is a constant expression, else its value now.
    fn delayed_select_value(&mut self, s: &Expression) -> Option<Option<i64>> {
        if super::elaborate::const_eval_i64_with_params(s, None).is_some() {
            return Some(None);
        }
        let v = self.eval_expr(s);
        if v.has_xz() {
            return None;
        }
        v.to_i64().map(Some)
    }

    /// The selects of delayed target `e` that are not constant expressions,
    /// read once each, outermost first, into `out`. `Some(false)` when one is
    /// x or z; None for a form other than a name, select or member.
    fn delayed_select_values(&mut self, e: &Expression, out: &mut Vec<i64>) -> Option<bool> {
        let (inner, sels): (&Expression, [Option<&Expression>; 2]) = match &e.kind {
            ExprKind::Ident(_) => return Some(true),
            ExprKind::Paren(x) => (x, [None, None]),
            ExprKind::MemberAccess(m) => (&m.expr, [None, None]),
            ExprKind::Index { expr, index } => (expr, [Some(index), None]),
            ExprKind::RangeSelect(r) => (&r.expr, [Some(&r.left), Some(&r.right)]),
            _ => return None,
        };
        for s in sels.into_iter().flatten() {
            match self.delayed_select_value(s) {
                None => return Some(false),
                Some(v) => out.extend(v),
            }
        }
        self.delayed_select_values(inner, out)
    }

    /// Replace the selects of `e` that are not constant expressions by the
    /// values `delayed_select_values` read, in the same order.
    fn fix_delayed_selects(e: &mut Expression, vals: &mut std::slice::Iter<'_, i64>) {
        let fix = |s: &mut Box<Expression>, vals: &mut std::slice::Iter<'_, i64>| {
            if super::elaborate::const_eval_i64_with_params(s, None).is_some() {
                return;
            }
            let v = vals.next().copied().unwrap_or(0);
            let mut lit = Self::int_lit_expr(v.unsigned_abs() as i64, s.span);
            if v < 0 {
                lit = Expression::new(
                    ExprKind::Unary { op: crate::ast::expr::UnaryOp::Minus, operand: Box::new(lit) },
                    s.span,
                );
            }
            **s = lit;
        };
        match &mut e.kind {
            ExprKind::Paren(x) => Self::fix_delayed_selects(x, vals),
            ExprKind::MemberAccess(m) => Self::fix_delayed_selects(&mut m.expr, vals),
            ExprKind::Index { expr, index } => {
                fix(index, vals);
                Self::fix_delayed_selects(expr, vals);
            }
            ExprKind::RangeSelect(r) => {
                fix(&mut r.left, vals);
                fix(&mut r.right, vals);
                Self::fix_delayed_selects(&mut r.expr, vals);
            }
            _ => {}
        }
    }

    /// §10.3.3: schedule a delayed target that the resolvers above do not
    /// place, run by run into the cells that hold it: a select or member of
    /// an unpacked array element (`n[1][3:0]`, `p[0].h`, `m[1][1][3:1]`), of
    /// a packed array of structures (`pp[0].h`), through an interface or a
    /// hierarchical name, or an unpacked array member of an unpacked
    /// structure (`u[1].m = '{a, b}`). Where the bits go is found once per
    /// target, scope and value of its non-constant selects (`vals`) and kept.
    /// Returns false if the target cannot be placed.
    #[allow(clippy::too_many_arguments)]
    fn schedule_delayed_placed(
        &mut self,
        lhs: &Expression,
        (at, start, end): (usize, u32, u32),
        vals: Vec<i64>,
        value: &Value,
        rise: u64,
        target: Option<DelayTarget>,
        runtime: Option<(Option<u64>, Option<u64>)>,
        hdl: bool,
    ) -> bool {
        let key = (at, start, end, self.name_resolve_hint.borrow().clone(), vals);
        let bits = match self.delayed_target_bits.get(&key) {
            Some(bits) => bits.clone(),
            None => {
                // A scope the path selects by a constant expression is named
                // by its value, wherever the target is read.
                let folded = self.delayed_scope_selects_folded(lhs);
                let lhs = folded.as_ref().unwrap_or(lhs);
                let bits = if self.delayed_selects_have_xz(lhs) {
                    Some((0, Vec::new()))
                } else {
                    let bits = self
                        .delayed_cell_bits(lhs)
                        .or_else(|| self.delayed_element_bits(lhs, value.width));
                    if bits.as_ref().is_some_and(|b| b.1.is_empty()) {
                        self.warn_delayed_target(
                            lhs,
                            "selects no bits of the variable it names; it writes nothing (§11.5.1)",
                        );
                    }
                    bits
                };
                let bits = bits.map(Rc::new);
                self.delayed_target_bits.insert(key, bits.clone());
                bits
            }
        };
        let Some(bits) = bits else {
            return false;
        };
        let value = value.resize(bits.0);
        for &(cell, lo, n, at) in &bits.1 {
            let part = value.range_select((at + n - 1) as usize, at as usize);
            self.schedule_delayed_bits(cell, lo, n, &part, rise, target, runtime, hdl);
        }
        true
    }

    /// §7.4, §7.2.1, §23.3.2: the storage cell that `e` names: a whole
    /// signal, an element of an unpacked array (`n[1]`, `m[1][0]`, `i.m[1]`,
    /// `b[1].m[0]` through an array of instances, `g[1].m[0]` in a generate
    /// block), or a member of an unpacked structure; None for anything
    /// else, a real, or an element kept in the packed arena. The selects of
    /// `e` are constant. A path is resolved as a whole: a signal that only
    /// shares its last name is not the one it names.
    fn delayed_target_cell(&mut self, e: &Expression) -> Option<usize> {
        // A scope the path selects by a constant expression (`w[N-1].n`,
        // `z[j+1].n` for a genvar `j`) is named by its value.
        if let Some(folded) = self.delayed_scope_selects_folded(e) {
            return self.delayed_target_cell(&folded);
        }
        // An array member of an element of an array of instances is stored
        // under one name (`inst_array_member_canon`).
        if let Some(folded) = self.inst_array_member_canon(e) {
            return self.delayed_target_cell(&folded);
        }
        // The selects of a path's last name select an element of it.
        if let Some(elem) = Self::path_selects_as_indices(e) {
            return self.delayed_target_cell(&elem);
        }
        let id = match &e.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => self.get_lhs_signal_id(e)?,
            ExprKind::Ident(h) => {
                let name = self.resolve_hier_name(h).into_owned();
                self.resolve_signal_id(&name)?
            }
            ExprKind::Index { .. } => {
                let mut idx = Vec::new();
                let mut cur = e;
                while let ExprKind::Index { expr, index } = &cur.kind {
                    let i = self.eval_expr(index);
                    if i.has_xz() {
                        return None;
                    }
                    idx.push(i.to_i64()?);
                    cur = expr;
                }
                let ExprKind::Ident(h) = &cur.kind else {
                    return None;
                };
                if h.path.last().is_some_and(|s| !s.selects.is_empty()) {
                    return None;
                }
                idx.reverse();
                let base = self.resolve_hier_name(h).into_owned();
                self.elem_cell(&base, &idx)?
            }
            ExprKind::MemberAccess(_) => {
                let flat = self.flat_member_name(e)?;
                self.resolve_signal_id(&flat)?
            }
            _ => return None,
        };
        (!is_packed_id(id) && !self.signal_real.get(id).copied().unwrap_or(true)).then_some(id)
    }

    /// `e` with the selects of the scopes on its path that are not number
    /// literals (`w[N-1].n`, `z[j+1].n` for a genvar `j`) written as their
    /// values; None if there are none, or one has no known value.
    fn delayed_scope_selects_folded(&mut self, e: &Expression) -> Option<Expression> {
        let mut out = e.clone();
        let changed = self.delayed_fold_scope_selects(&mut out, false)?;
        changed.then_some(out)
    }

    /// `delayed_scope_selects_folded` in place: whether a select changed.
    /// `scope`: a member of `e` is named below it.
    fn delayed_fold_scope_selects(&mut self, e: &mut Expression, scope: bool) -> Option<bool> {
        match &mut e.kind {
            ExprKind::Index { expr, index } => {
                let mut changed = self.delayed_fold_scope_selects(expr, scope)?;
                if scope && !matches!(index.kind, ExprKind::Number(_)) {
                    let v = self.eval_expr(index);
                    if v.has_xz() {
                        return None;
                    }
                    **index = Self::int_lit_expr(v.to_i64()?, index.span);
                    changed = true;
                }
                Some(changed)
            }
            ExprKind::RangeSelect(sel) => self.delayed_fold_scope_selects(&mut sel.expr, scope),
            ExprKind::MemberAccess(m) => self.delayed_fold_scope_selects(&mut m.expr, true),
            ExprKind::Ident(h) if h.root.is_none() => {
                // The last name's selects select an element of it, unless a
                // member of that element is named.
                let scopes = h.path.len() - usize::from(!scope);
                let mut changed = false;
                for seg in h.path.iter_mut().take(scopes) {
                    for sel in &mut seg.selects {
                        if !matches!(sel.kind, ExprKind::Number(_)) {
                            let v = self.eval_expr(sel);
                            if v.has_xz() {
                                return None;
                            }
                            *sel = Self::int_lit_expr(v.to_i64()?, sel.span);
                            changed = true;
                        }
                    }
                }
                if changed {
                    h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                    h.cached_resolved_name = crate::ast::cache::NameCache::new();
                    h.bound = crate::ast::binding::Bound::UNSET;
                }
                Some(changed)
            }
            _ => Some(false),
        }
    }

    /// A path whose last name carries selects (`n[1]`, `b.m[0][1]`) as
    /// those selects, as indices, of the path without them; None for any
    /// other expression.
    fn path_selects_as_indices(e: &Expression) -> Option<Expression> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.root.is_some() || h.path.last()?.selects.is_empty() {
            return None;
        }
        let mut path = h.path.clone();
        let sels = std::mem::take(&mut path.last_mut()?.selects);
        let mut elem = Self::delayed_path_ident(h, path, e.span);
        for sel in sels {
            elem = Expression::new(
                ExprKind::Index {
                    expr: Box::new(elem),
                    index: Box::new(sel),
                },
                e.span,
            );
        }
        Some(elem)
    }

    /// The path `path` of identifier `h`, as an expression of its own.
    fn delayed_path_ident(
        h: &crate::ast::expr::HierarchicalIdentifier,
        path: Vec<crate::ast::expr::HierPathSegment>,
        span: crate::ast::Span,
    ) -> Expression {
        Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: h.module_scoped,
                path,
                span: h.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            })),
            span,
        )
    }

    /// The target `e` is part of, one select or member less: the operand
    /// of a select or member access, or a path without its last select or
    /// last name (`b[1].s[0].l` is part of `b[1].s[0]`, that of `b[1].s`).
    /// Whether it leaves a member or a name of the path out comes with it.
    fn delayed_target_parent(e: &Expression) -> Option<(Expression, bool)> {
        match &e.kind {
            ExprKind::Index { expr, .. } => Some(((**expr).clone(), false)),
            ExprKind::RangeSelect(sel) => Some(((*sel.expr).clone(), false)),
            ExprKind::MemberAccess(m) => Some(((*m.expr).clone(), true)),
            ExprKind::Ident(h) if h.root.is_none() => {
                let mut path = h.path.clone();
                let last = path.last_mut()?;
                let member = last.selects.pop().is_none();
                if member {
                    if path.len() < 2 {
                        return None;
                    }
                    path.pop();
                }
                Some((Self::delayed_path_ident(h, path, e.span), member))
            }
            _ => None,
        }
    }

    /// Where the bits of target `lhs` lie in the cell that holds it: the
    /// target's width and its runs of bits as (cell, lowest bit, width,
    /// offset in the value). The cell is the longest prefix of the target
    /// that names one and holds a bit of it. Read as an expression, the
    /// target takes its bits from the cell's bits; which ones is read off by
    /// filling the cell with each bit's position plus one, one read per bit
    /// of the position. The cell holds only these values while `lhs`, whose
    /// selects are constant, is read, and gets its own value back, bit for
    /// bit, before anything else runs: nothing is written, marked or woken.
    /// A bit read from elsewhere reads the same in every plane, so all zeros
    /// or all ones, and the planes are one more than needed so that neither
    /// numbers a bit; it is left out. No runs: the target selects no bit
    /// of a cell that only its selects are left out of (an out-of-range
    /// select). None: no cell holds it.
    fn delayed_cell_bits(&mut self, lhs: &Expression) -> Option<(u32, Vec<(usize, u32, u32, u32)>)> {
        let mut next = Some((lhs.clone(), false));
        let mut found = None;
        let mut left_member = false;
        while let Some((part, member)) = next.take() {
            left_member |= member;
            next = Self::delayed_target_parent(&part);
            let Some(cell) = self.delayed_target_cell(&part) else {
                continue;
            };
            let cell_w = self.signal_widths[cell] as usize;
            let planes = (usize::BITS - (cell_w + 1).leading_zeros()) as usize;
            let saved = self.signal_table[cell].clone();
            let mut code = Vec::new();
            let mut known = Vec::new();
            for p in 0..planes {
                let mut v = Value::zero(cell_w as u32);
                for k in 0..cell_w {
                    if ((k + 1) >> p) & 1 == 1 {
                        v.set_bit_code(k, 1);
                    }
                }
                v.is_signed = saved.is_signed;
                self.signal_table[cell] = v;
                let r = self.eval_expr(lhs);
                if p == 0 {
                    code = vec![0usize; r.width as usize];
                    known = vec![true; r.width as usize];
                }
                for (j, (c, k)) in code.iter_mut().zip(known.iter_mut()).enumerate() {
                    match (j < r.width as usize).then(|| r.get_bit_code(j)) {
                        Some(0) => {}
                        Some(1) => *c |= 1 << p,
                        _ => *k = false,
                    }
                }
            }
            self.signal_table[cell] = saved;
            let width = code.len();
            let ok = |j: usize| known[j] && (1..=cell_w).contains(&code[j]);
            let mut runs = Vec::new();
            let mut j = 0;
            while j < width {
                if ok(j) {
                    let start = j;
                    while j + 1 < width && ok(j + 1) && code[j + 1] == code[j] + 1 {
                        j += 1;
                    }
                    let lo = (code[start] - 1) as u32;
                    runs.push((cell, lo, (j - start + 1) as u32, start as u32));
                }
                j += 1;
            }
            if !runs.is_empty() {
                return Some((width as u32, runs));
            }
            if !left_member {
                found = Some(width as u32);
            }
        }
        found.map(|w| (w, Vec::new()))
    }

    /// Whether a select of delayed target `e`, whose selects are constant,
    /// is x or z (§11.5.1, §7.4.6: the target then writes nothing).
    fn delayed_selects_have_xz(&mut self, e: &Expression) -> bool {
        let (inner, sels): (&Expression, [Option<&Expression>; 2]) = match &e.kind {
            ExprKind::Paren(x) => (x, [None, None]),
            ExprKind::MemberAccess(m) => (&m.expr, [None, None]),
            ExprKind::Index { expr, index } => (expr, [Some(index), None]),
            ExprKind::RangeSelect(r) => (&r.expr, [Some(&r.left), Some(&r.right)]),
            _ => return false,
        };
        sels.into_iter().flatten().any(|s| self.eval_expr(s).has_xz()) || self.delayed_selects_have_xz(inner)
    }

    /// §7.6: an unpacked array member of an unpacked structure (`u[1].m`),
    /// one cell per element, as runs for `delayed_cell_bits`. A value of
    /// `width` bits holds the elements in their declared order, the first in
    /// its most significant bits.
    fn delayed_element_bits(
        &mut self,
        lhs: &Expression,
        width: u32,
    ) -> Option<(u32, Vec<(usize, u32, u32, u32)>)> {
        let flat = self.flat_member_name(lhs)?;
        let (_, Some(lists)) = self.flat_path_type(&flat)? else {
            return None;
        };
        let mut names = vec![flat];
        for list in &lists {
            names = names
                .iter()
                .flat_map(|n| list.iter().map(move |i| format!("{n}[{i}]")))
                .collect();
        }
        let mut cells = Vec::with_capacity(names.len());
        for n in &names {
            match self.resolve_signal_id(n) {
                Some(id) if !is_packed_id(id) && !self.signal_real[id] => cells.push(id),
                _ => return None,
            }
        }
        let total: u32 = cells.iter().map(|&id| self.signal_widths[id]).sum();
        if total != width || cells.is_empty() {
            return None;
        }
        let mut top = total;
        let runs = cells
            .into_iter()
            .map(|id| {
                let w = self.signal_widths[id];
                top -= w;
                (id, 0, w, top)
            })
            .collect();
        Some((total, runs))
    }

    /// §10.3.3: a delayed target nothing above places. A zero delay drives
    /// it at once, as an undelayed assignment does; any other delay does so
    /// too, with a warning, once per target.
    #[cold]
    fn drive_unplaced_delayed(
        &mut self,
        lhs: &Expression,
        value: &Value,
        rise: u64,
        runtime: Option<(Option<u64>, Option<u64>)>,
        hdl: bool,
    ) {
        let zero = rise == 0
            && runtime.is_none_or(|(f, o)| f.unwrap_or(0) == 0 && o.unwrap_or(0) == 0);
        if !(zero && hdl) {
            self.warn_delayed_target(
                lhs,
                "cannot be delayed; it takes the value at once (§10.3.3)",
            );
        }
        self.assign_value(lhs, value);
    }

    /// §10.3.3, §10.9.1: the leaves a delayed `lhs = '{...}` drives and
    /// their values, as the undelayed spread (`spread_ast_ca_pattern`)
    /// computes them, captured instead of written. None when the pattern
    /// does not spread over `lhs`.
    fn delayed_pattern_leaves(&mut self, lhs: &Expression, rhs: &Expression) -> Option<Vec<(String, Value)>> {
        let prev = self.pattern_nba_leaves.replace(Vec::new());
        let spread = self.spread_ast_ca_pattern(lhs, rhs);
        let leaves = self.pattern_nba_leaves.take().unwrap_or_default();
        self.pattern_nba_leaves = prev;
        (spread && !leaves.is_empty()).then_some(leaves)
    }

    /// §10.3.3: schedule each leaf of a delayed pattern assignment on its
    /// own signal, with the fall and turn-off delays that apply to it. A
    /// leaf without a signal of its own is driven at once, as
    /// `drive_unplaced_delayed` drives a target it cannot place.
    #[allow(clippy::too_many_arguments)]
    fn schedule_delayed_leaves(
        &mut self,
        lhs: &Expression,
        leaves: Vec<(String, Value)>,
        rise: u64,
        target: Option<DelayTarget>,
        runtime: Option<(Option<u64>, Option<u64>)>,
        hdl: bool,
    ) {
        for (name, value) in leaves {
            match self.resolve_signal_id(&name) {
                Some(id) if !is_packed_id(id) && self.signal_real[id] => {
                    let value = self.fit_value_to_signal(id, &value);
                    let fall_off = runtime.or(target.and_then(|t| t.select_delays));
                    if self.signal_table[id] == value {
                        self.cancel_delayed(id);
                    } else if !self.delayed_update_pending_is(id, &value) {
                        self.schedule_delayed_transition(id, value, rise, None, fall_off, hdl);
                    }
                }
                Some(id) if !is_packed_id(id) => {
                    let value = self.fit_value_to_signal(id, &value);
                    let width = self.signal_widths[id];
                    self.schedule_delayed_bits(id, 0, width, &value, rise, target, runtime, hdl);
                }
                _ => {
                    let zero = rise == 0
                        && runtime.is_none_or(|(f, o)| f.unwrap_or(0) == 0 && o.unwrap_or(0) == 0);
                    if !(zero && hdl) {
                        self.warn_delayed_target(
                            lhs,
                            "cannot be delayed; it takes the value at once (§10.3.3)",
                        );
                    }
                    self.write_leaf_by_name(&name, value);
                }
            }
        }
    }

    /// Warn once per target about a delayed continuous assignment's target.
    #[cold]
    fn warn_delayed_target(&mut self, lhs: &Expression, what: &str) {
        if self.warned_unplaced_delays.insert((lhs.span.start, lhs.span.end)) {
            let scope = self.name_resolve_hint.borrow().clone();
            let at = self
                .span_file_line_in(lhs.span, self.scope_src_file(scope.as_deref()))
                .unwrap_or_else(|| "?".to_string());
            eprintln!("[WARN] {at}: this continuous assignment's target {what}");
        }
    }

    /// §28.16 fused vector net delay (issue #1871, P2.2): evaluates the
    /// whole per-bit net-delay stage in one dispatch. Reads the driver-side
    /// copy `src`, and for every bit whose 1-bit delayed signal disagrees
    /// schedules that signal's transition — through the SAME
    /// `schedule_delayed_cont_lhs` inertial path the per-bit stages used.
    /// Bit `k` of `src` lands on `dst_bits[k]` (lsb-first). Every bit runs the
    /// bare-id whole-signal logic: if the bit already reads the new value the
    /// pending update (if any) is cancelled — the §PR1943 pulse filter — and
    /// otherwise the bit is scheduled inertially with the per-transition delay
    /// from the net's rise/fall/turn-off triplet. Identical by construction to
    /// the lowered per-bit `ContAssign` stages it replaces.
    fn eval_net_delay(&mut self, src: usize, dst_bits: &[usize], rise: u64) {
        let src_val = self.signal_table[src].clone();
        let mut k = 0usize;
        for &dst in dst_bits {
            let nbit = src_val.get_bit(k);
            let val = match nbit {
                LogicBit::Zero => Value::zero(1),
                LogicBit::One => Value::from_u64(1, 1),
                LogicBit::X => Value::all_x(1),
                LogicBit::Z => Value::all_z(1),
            };
            let val = self.fit_value_to_signal(dst, &val);
            // Mirror the per-bit stage's bare-id scheduling: whole-signal
            // inertial, computing the per-transition delay. Passing runtime=None
            // makes schedule_delayed_transition read the per-driver fall / turn-off
            // bounds from gate_fall_delay_by_id / gate_off_delay_by_id — exactly the
            // maps the replaced per-bit stages consulted (§10.3.3 / §28.16).
            if self.signal_table[dst] == val {
                self.cancel_delayed(dst);
            } else if !self.delayed_update_pending_is(dst, &val) {
                self.schedule_delayed_transition(dst, val, rise, None, None, false);
            }
            k += 1;
        }
    }

    /// Full `&mut self` eval of one comb entry against `signal_table` (used by
    /// the BSP driver as the fallback for entries the isolated evaluator can't
    /// handle — exotic compiled insns — and for AST entries). Mirrors the
    /// canonical `settle_combinatorial_inner` per-entry arms; marks dirty via
    /// the normal write path. `entry` borrows the caller's clone, not `self`.
    pub(super) fn eval_comb_entry_full(&mut self, entry: &CombEntry) {
        self.set_m_block_scope(entry.cold.scope_hint.as_deref());
        match &entry.item {
            CombItem::ContAssign { .. } | CombItem::AlwaysBlock { .. } => {
                self.eval_ast_comb_entry(entry);
            }
            CombItem::NetDelay {
                src,
                dst_bits,
                rise,
            } => self.eval_net_delay(*src, dst_bits, *rise),
            CombItem::CompiledContAssign { compiled, .. }
            | CombItem::CompiledAlwaysBlock { compiled, .. } => {
                if self.always_inactive_any
                    && entry
                        .cold
                        .always_pid
                        .is_some_and(|p| self.is_always_pid_inactive(p))
                {
                    return;
                }
                // Inside a settle the file is already the settle's own; a
                // `release`, a force refresh or a time-0 replay outside one
                // can run while a compiled caller waits (§13.4).
                let caller_regs = (!self.settling).then(|| self.enter_private_regs());
                if self.vm_regs.len() < compiled.num_regs as usize {
                    self.vm_regs
                        .resize(compiled.num_regs as usize, Value::zero(1));
                }
                let insns = unsafe {
                    std::slice::from_raw_parts(
                        compiled.instructions.as_ptr(),
                        compiled.instructions.len(),
                    )
                };
                // §20.3.1, §20.3.3: statement fallbacks run in the block's
                // own unit (the top unit for a top block). An instance's
                // block needs its scope installed too: outside it, its
                // fallbacks took the unit and source file of whichever
                // process ran last (`current_module_def`, `current_src_file`).
                let saved_ts = if compiled.has_fallback
                    && matches!(entry.item, CombItem::CompiledContAssign { .. })
                {
                    Some(self.timescale_scope_override.replace(
                        entry.cold.rhs_time_scope.as_deref().unwrap_or_default().to_owned(),
                    ))
                } else if compiled.has_fallback
                    && matches!(entry.item, CombItem::CompiledAlwaysBlock { .. })
                {
                    Some(
                        self.timescale_scope_override
                            .replace(entry.cold.scope_hint.clone().unwrap_or_default()),
                    )
                } else {
                    None
                };
                if compiled.has_fallback
                    && (!self.deferred_asserts.is_empty()
                        || !self.pending_unique_violations.is_empty())
                {
                    if let Some(pid) = entry.cold.always_pid {
                        self.flush_deferred_reports(pid);
                    }
                }
                let saved_pid = entry
                    .cold
                    .always_pid
                    .map(|p| std::mem::replace(&mut self.current_pid, p));
                let saved_scope = compiled.has_fallback.then(|| {
                    (
                        self.name_resolve_hint.replace(entry.cold.scope_hint.clone()),
                        self.enter_comb_scope(entry),
                    )
                });
                self.exec_insns(insns);
                if let Some((hint, activation)) = saved_scope {
                    *self.name_resolve_hint.borrow_mut() = hint;
                    *self.activation_scope.borrow_mut() = activation;
                }
                if let Some(p) = saved_pid {
                    self.current_pid = p;
                }
                if let Some(saved_ts) = saved_ts {
                    self.timescale_scope_override = saved_ts;
                }
                if let Some(caller_regs) = caller_regs {
                    self.leave_private_regs(caller_regs);
                }
            }
            CombItem::FusedGate { op } => {
                self.exec_fused_gate(op);
            }
            CombItem::CtlGate { slot } => {
                if let Some(dst) = self.ctl_gate_exec_self(*slot) {
                    self.mark_dirty_id(dst.sig_id as usize);
                }
            }
            CombItem::VectorGate { op } => {
                self.exec_vector_gate(op);
            }
            CombItem::ScatterGate { op } => {
                self.exec_scatter_gate(op);
            }
            CombItem::GateRegion { gates } => {
                for op in gates.iter() {
                    self.exec_fused_gate(op);
                }
            }
            CombItem::FusedBufFanout { src, dsts, invert } => {
                self.exec_fused_buf_fanout(*src, dsts, *invert);
            }
            CombItem::FusedAndFanout {
                common,
                branches,
                invert,
            } => {
                self.exec_fused_and_fanout(*common, branches, *invert);
            }
            CombItem::Udp { idx } => {
                let idx = *idx;
                self.eval_udp(idx);
            }
            CombItem::UdpBatch { event_ref, indices } => {
                self.eval_udp_batch(*event_ref, indices);
            }
            CombItem::TimingCheck { idx } => {
                let idx = *idx;
                self.eval_timing_watch(idx);
            }
            // Copies are always handled by the isolated path; reaching here for
            // them would be a logic error, but eval them correctly regardless.
            CombItem::FastDirectCopy { dst_id, src_id } => {
                // §10.7: fit to the destination net type (2-state X/Z drop,
                // real<->int, signedness) — same as DirectCopy.
                let v = self.fit_value_to_signal(*dst_id, &self.signal_table[*src_id].clone());
                if self.signal_table[*dst_id] != v {
                    self.mark_dirty_id(*dst_id);
                    write_sig!(self, *dst_id, v);
                }
            }
            CombItem::FastDirectFanout { src_id, dst_ids } => {
                let src = self.signal_table[*src_id].clone();
                for &dst_id in dst_ids.iter() {
                    let v = self.fit_value_to_signal(dst_id, &src);
                    if self.signal_table[dst_id] != v {
                        self.mark_dirty_id(dst_id);
                        write_sig!(self, dst_id, v);
                    }
                }
            }
            CombItem::DirectCopy { dst_id, src_id, .. } => {
                let v = self.fit_value_to_signal(*dst_id, &self.signal_table[*src_id].clone());
                if self.signal_table[*dst_id] != v {
                    self.mark_dirty_id(*dst_id);
                    write_sig!(self, *dst_id, v);
                }
            }
            CombItem::BulkArrayCopy { runs } => {
                self.exec_bulk_array_copy(runs);
            }
            CombItem::Noop => {}
        }
    }

    /// Classify the fused single-bit gates whose destination has no comb
    /// reader (its only consumers are edge blocks / processes): those never
    /// feed the worklist, so evaluation order inside a pass is irrelevant
    /// and they can run in a batch. Rebuilt whenever the dependency tables
    /// change. Clock-tree entries stay on the generic path.
    pub(super) fn build_quiet_bits(&mut self) {
        let n = self.signal_table.len();
        self.quiet_bits.clear();
        self.quiet_bits.resize(n.div_ceil(64), 0);
        for id in 0..n {
            let armed = self.armed_input_set(id);
            // An edge signal, or one a parked waiter is indexed under.
            let edge = self.waiter_signal_hooked(id);
            if !armed && !edge {
                self.quiet_bits[id >> 6] |= 1u64 << (id & 63);
            }
        }
        self.quiet_valid = true;
    }

    /// Operand graph census (`XEZIM_COMB_GRAPH=<path>`): one line per comb
    /// entry, `E <eidx> R <read ids> W <write ids>`, then one line per edge
    /// block, `B <bidx> W <write ids>` (`A<first>` for a dense array
    /// target), so a placement study can tell which operands are comb
    /// outputs, flop outputs or primary inputs, and how far apart an entry's
    /// operands sit in id space. Runs after the entries exist on BOTH paths
    /// (built, or restored from the prepared-comb cache).
    pub(super) fn dump_comb_graph(&self) {
        use super::bytecode::Insn as EI;
        use std::io::Write;
        let Ok(path) = std::env::var("XEZIM_COMB_GRAPH") else {
            return;
        };
        let Ok(mut f) = std::fs::File::create(&path) else {
            return;
        };
        for (i, e) in self.comb_entries.iter().enumerate() {
            let _ = write!(f, "E {} R", i);
            for r in &e.cold.read_signal_ids {
                let _ = write!(f, " {}", r);
            }
            let _ = write!(f, " W");
            for w in &e.cold.write_signal_ids {
                let _ = write!(f, " {}", w);
            }
            let _ = writeln!(f);
        }
        let mut n_blocks = 0usize;
        for (b, cb) in self.compiled_edge_blocks.iter().enumerate() {
            let Some(cb) = cb else { continue };
            n_blocks += 1;
            let _ = write!(f, "B {} W", b);
            for ins in cb.instructions.iter() {
                match ins {
                    EI::NbaAssign(sig, ..) => {
                        let _ = write!(f, " {}", sig);
                    }, EI::NbaAssignConst(b_nba_assign_const) => { let (sig, _, _) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width); {
                        let _ = write!(f, " {}", sig);
                    } }, EI::NbaAssignRange(b_nba_assign_range) => { let (sig, _, _, _) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); {
                        let _ = write!(f, " {}", sig);
                    } }, EI::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (sig, _, _, _) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); {
                        let _ = write!(f, " {}", sig);
                    } }, EI::NbaAssignBitDyn(sig, ..) => {
                        let _ = write!(f, " {}", sig);
                    }, EI::NbaAssignArrayRead(b_nba_assign_array_read) => { let (sig, _, _, _) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width); {
                        let _ = write!(f, " {}", sig);
                    } }
                    EI::NbaAssignArray(b_nba_assign_array) => { let (arr, _, _, _) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width); {
                        if let super::bytecode::ArrayOperand::Dense { first_id, .. } = arr.as_ref()
                        {
                            let _ = write!(f, " A{}", first_id);
                        }
                    } }, EI::NbaAssignArrayRange(b_nba_assign_array_range) => { let (arr, _, _, _, _) = (&b_nba_assign_array_range.array, &b_nba_assign_array_range.index_reg, &b_nba_assign_array_range.hi_reg, &b_nba_assign_array_range.lo_reg, &b_nba_assign_array_range.value_reg); {
                        if let super::bytecode::ArrayOperand::Dense { first_id, .. } = arr.as_ref()
                        {
                            let _ = write!(f, " A{}", first_id);
                        }
                    } }
                    _ => {}
                }
            }
            let _ = writeln!(f);
        }
        eprintln!(
            "[COMB-GRAPH] wrote {} entries, {} edge blocks to {}",
            self.comb_entries.len(),
            n_blocks,
            path
        );
    }

    /// Comb-graph signal placement: see the call site in `new`. Pure name
    /// reordering; `names` is sorted and deduplicated on entry and the
    /// result is a permutation of it.
    pub(super) fn place_signal_names(module: &ElaboratedModule, names: Vec<String>) -> Vec<String> {
        use crate::ast::expr::{ExprKind, Expression};
        use crate::ast::stmt::{Statement, StatementKind};
        fn expr_names(e: &Expression, module: &ElaboratedModule, out: &mut Vec<String>) {
            match &e.kind {
                ExprKind::Ident(h) => out.push(Simulator::resolve_hier_name_static(h, module)),
                ExprKind::Unary { operand, .. } => expr_names(operand, module, out),
                ExprKind::Binary { left, right, .. } => {
                    expr_names(left, module, out);
                    expr_names(right, module, out);
                }
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    expr_names(condition, module, out);
                    expr_names(then_expr, module, out);
                    expr_names(else_expr, module, out);
                }
                ExprKind::Concatenation(v) => v.iter().for_each(|x| expr_names(x, module, out)),
                ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                    expr_names(count, module, out);
                    exprs.iter().for_each(|x| expr_names(x, module, out));
                }
                ExprKind::Call(bx_call) => {let (func, args) = (&bx_call.func, &bx_call.args);
                    expr_names(func, module, out);
                    args.iter().for_each(|x| expr_names(x, module, out));
                }
                ExprKind::SystemCall(bx_system_call) => {let args = &bx_system_call.args;
                    args.iter().for_each(|x| expr_names(x, module, out))
                }
                ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                    expr_names(expr, module, out);
                    ranges.iter().for_each(|x| expr_names(x, module, out));
                }
                ExprKind::MemberAccess(bx_member_access1) => { let expr = &bx_member_access1.expr; expr_names(expr, module, out) },
                ExprKind::Index { expr, index } => {
                    expr_names(expr, module, out);
                    expr_names(index, module, out);
                }
                ExprKind::RangeSelect(bx_range_select1) => {let (expr, left, right) = (&bx_range_select1.expr, &bx_range_select1.left, &bx_range_select1.right);
                    expr_names(expr, module, out);
                    expr_names(left, module, out);
                    expr_names(right, module, out);
                }
                ExprKind::Range(a, b) => {
                    expr_names(a, module, out);
                    expr_names(b, module, out);
                }
                ExprKind::Paren(x) => expr_names(x, module, out),
                _ => {}
            }
        }
        fn stmt_names(
            st: &Statement,
            module: &ElaboratedModule,
            reads: &mut Vec<String>,
            writes: &mut Vec<String>,
        ) {
            match &st.kind {
                StatementKind::BlockingAssign { lvalue, rvalue }
                | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                    expr_names(rvalue, module, reads);
                    // Index/select operands of the target are reads too.
                    let mut lhs = Vec::new();
                    expr_names(lvalue, module, &mut lhs);
                    if let Some(first) = lhs.first() {
                        writes.push(first.clone());
                    }
                    reads.extend(lhs.into_iter().skip(1));
                }
                StatementKind::If {
                    condition,
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    expr_names(condition, module, reads);
                    stmt_names(then_stmt, module, reads, writes);
                    if let Some(e) = else_stmt {
                        stmt_names(e, module, reads, writes);
                    }
                }
                StatementKind::Case { expr, items, .. } => {
                    expr_names(expr, module, reads);
                    for it in items {
                        it.patterns
                            .iter()
                            .for_each(|x| expr_names(x, module, reads));
                        stmt_names(&it.stmt, module, reads, writes);
                    }
                }
                StatementKind::For {
                    condition,
                    step,
                    body,
                    ..
                } => {
                    if let Some(c) = condition {
                        expr_names(c, module, reads);
                    }
                    step.iter().for_each(|x| expr_names(x, module, reads));
                    stmt_names(body, module, reads, writes);
                }
                StatementKind::Foreach { array, body, .. } => {
                    expr_names(array, module, reads);
                    stmt_names(body, module, reads, writes);
                }
                StatementKind::While { condition, body }
                | StatementKind::DoWhile { body, condition } => {
                    expr_names(condition, module, reads);
                    stmt_names(body, module, reads, writes);
                }
                StatementKind::Repeat { count, body } => {
                    expr_names(count, module, reads);
                    stmt_names(body, module, reads, writes);
                }
                StatementKind::Forever { body } | StatementKind::ForeverTail { body } => {
                    stmt_names(body, module, reads, writes)
                }
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    stmts
                        .iter()
                        .for_each(|x| stmt_names(x, module, reads, writes))
                }
                StatementKind::TimingControl { stmt, .. } => {
                    stmt_names(stmt, module, reads, writes)
                }
                _ => {}
            }
        }
        let mut pos: HashMap<&str, usize> = HashMap::default();
        for (i, n) in names.iter().enumerate() {
            pos.insert(n.as_str(), i);
        }
        let n = names.len();
        // Undirected adjacency between the names one assign/block relates:
        // every operand is linked to every target of that statement. A
        // breadth-first walk over this graph, starting from the lowest
        // unplaced name and expanding a degree-sorted frontier (Cuthill–
        // McKee), keeps each entry's operands and outputs within a few ids
        // of each other while leaving declaration-adjacent bus bits, which
        // share writers, together. The earlier source-order greedy walk
        // scattered those bits and measured negative.
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut reads: Vec<String> = Vec::new();
        let mut writes: Vec<String> = Vec::new();
        let link = |reads: &[String], writes: &[String], adj: &mut Vec<Vec<u32>>| {
            let rs: Vec<usize> = reads
                .iter()
                .filter_map(|r| pos.get(r.as_str()).copied())
                .collect();
            let ws: Vec<usize> = writes
                .iter()
                .filter_map(|w| pos.get(w.as_str()).copied())
                .collect();
            for &w in &ws {
                for &r in &rs {
                    if r != w {
                        adj[w].push(r as u32);
                        adj[r].push(w as u32);
                    }
                }
            }
        };
        for ca in &module.continuous_assigns {
            reads.clear();
            writes.clear();
            match ca {
                crate::compiler::elaborate::ContinuousAssignment::PlainLink {
                    lhs, rhs, ..
                } => {
                    reads.push(rhs.to_string());
                    writes.push(lhs.to_string());
                }
                crate::compiler::elaborate::ContinuousAssignment::Full(f) => {
                    expr_names(&f.rhs, module, &mut reads);
                    let mut lhs = Vec::new();
                    expr_names(&f.lhs, module, &mut lhs);
                    if let Some(first) = lhs.first() {
                        writes.push(first.clone());
                    }
                    reads.extend(lhs.into_iter().skip(1));
                }
            }
            link(&reads, &writes, &mut adj);
        }
        for ab in &module.always_blocks {
            reads.clear();
            writes.clear();
            stmt_names(&ab.stmt, module, &mut reads, &mut writes);
            link(&reads, &writes, &mut adj);
        }
        for pa in &module.pending_always {
            reads.clear();
            writes.clear();
            stmt_names(&pa.source, module, &mut reads, &mut writes);
            link(&reads, &writes, &mut adj);
        }
        for a in adj.iter_mut() {
            a.sort_unstable();
            a.dedup();
        }
        if std::env::var("XEZIM_PLACE_DBG").is_ok() {
            let linked = adj.iter().filter(|a| !a.is_empty()).count();
            let edges: usize = adj.iter().map(|a| a.len()).sum::<usize>() / 2;
            eprintln!(
                "[PLACE] names={} linked={} edges={} cont_assigns={} always={} pending={}",
                n,
                linked,
                edges,
                module.continuous_assigns.len(),
                module.always_blocks.len(),
                module.pending_always.len()
            );
        }
        let mut placed = vec![false; n];
        let mut order: Vec<usize> = Vec::with_capacity(n);
        let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
        let mut frontier: Vec<usize> = Vec::new();
        for seed in 0..n {
            if placed[seed] {
                continue;
            }
            placed[seed] = true;
            queue.push_back(seed);
            while let Some(v) = queue.pop_front() {
                order.push(v);
                frontier.clear();
                for &u in &adj[v] {
                    let u = u as usize;
                    if !placed[u] {
                        placed[u] = true;
                        frontier.push(u);
                    }
                }
                // Low-degree neighbours first (Cuthill–McKee), ties by name.
                frontier.sort_by_key(|&u| (adj[u].len(), u));
                queue.extend(frontier.iter().copied());
            }
        }
        let mut names = names;
        let mut out: Vec<String> = Vec::with_capacity(n);
        for i in order {
            out.push(std::mem::take(&mut names[i]));
        }
        out
    }

    /// The lane map uses u32::MAX for ordinary work. Encode it as zero so a
    /// newly created dependency edge defaults to the ordinary scheduler.
    pub(super) fn refresh_gate_routes(&mut self) {
        for edge in &mut self.comb_dep_edges {
            edge.gate_slot = self
                .gate_lane
                .get(edge.entry as usize)
                .copied()
                .unwrap_or(u32::MAX)
                .wrapping_add(1);
        }
    }

    pub(super) fn build_gate_lane(&mut self) {
        let n = self.comb_entries.len();
        self.gate_lane.clear();
        self.gate_lane.resize(n, u32::MAX);
        self.gate_ops.clear();
        self.gate_obs.clear();
        for eidx in 0..n {
            let CombItem::FusedGate { op } = &self.comb_entries[eidx].item else {
                continue;
            };
            if self.is_clock_tree_entry.get(eidx).copied().unwrap_or(false) {
                continue;
            }
            let dst = match op {
                FusedGate::Buf1 { dst, .. }
                | FusedGate::Bin2 { dst, .. }
                | FusedGate::Mux2 { dst, .. }
                | FusedGate::UdpLut3 { dst, .. }
                | FusedGate::UdpCombLut { dst, .. } => *dst,
            };
            let id = dst.sig_id as usize;
            let readers = if id + 1 < self.comb_dep_offsets.len() {
                self.comb_dep_offsets[id + 1] - self.comb_dep_offsets[id]
            } else {
                0
            };
            if readers != 0 {
                continue;
            }
            self.gate_lane[eidx] = self.gate_ops.len() as u32;
            self.gate_ops.push(op.clone());
            let armed = self.armed_input_set(id);
            let edge = self.waiter_signal_hooked(id);
            let wide = self.signal_widths.get(id).copied().unwrap_or(65) > 64;
            self.gate_obs
                .push((armed as u8) | ((edge as u8) << 1) | ((wide as u8) << 2));
        }
        self.gate_queued.clear();
        self.gate_queued.resize(self.gate_ops.len(), false);
        self.gate_queue.clear();
        self.refresh_gate_routes();
        self.gate_lane_valid = true;
    }

    /// #35/#t0-comb-defer: gate-shaped entries are origin-ambiguous — a gate
    /// PRIMITIVE (`buf b(y, x);`) and a continuous assignment (`assign y = x;`)
    /// lower to the same fused op, and the vector/scatter/region/ctl passes
    /// preserve that ambiguity (see tests/misc/assign_z_passthrough.rs, which
    /// had to recover the distinction for z-passthrough semantics).
    /// `signal_gate_driven` records the origin per signal: an entry writing
    /// any non-gate-driven net is assign-origin and must take the #35
    /// deferral path like the copy variants in the settle loop below;
    /// primitive-origin entries stay eager (the reference-measured
    /// c1b-lazy/dep-eager split). Vector/scatter batches share one dst
    /// signal so the origin is uniform; a region mixing origins defers as a
    /// whole (it is one dispatch unit). Write ids the passes could not
    /// resolve — or an out-of-range id — conservatively count as primitive
    /// so this never widens the deferral on unknown data.
    pub(super) fn gate_entry_is_assign_origin(&self, entry: &CombEntry) -> bool {
        match &entry.item {
            CombItem::FusedGate { .. }
            | CombItem::VectorGate { .. }
            | CombItem::ScatterGate { .. }
            | CombItem::GateRegion { .. }
            | CombItem::CtlGate { .. } => entry
                .cold
                .write_signal_ids
                .iter()
                .any(|&id| !self.signal_gate_driven.get(id as usize).copied().unwrap_or(true)),
            _ => false,
        }
    }

    /// #35 / #1149: list the reads of a cont-assign entry that a deferring
    /// (post-proc-write) settle skipped, for the next full settle to
    /// re-dirty. Each id is listed once: the drain re-dirties an id only if
    /// it is not dirty yet, so a second copy changes nothing, and an entry
    /// that re-triggers on every settle (one with an unresolved read) is
    /// skipped again on every blocking write of the process. `marker` lists
    /// the out-of-range `u32::MAX` entry, which only keeps the list
    /// non-empty; an id out of range of `dirty_signals` (the drain skips it)
    /// is listed as that marker too.
    fn defer_proc_reads(&mut self, ids: impl IntoIterator<Item = usize>, mut marker: bool) {
        let n = self.dirty_signals.len();
        if self.deferred_proc_seen.len() < n.div_ceil(64) {
            self.deferred_proc_seen.resize(n.div_ceil(64), 0);
            // Ids that were out of range may be in range now.
            self.deferred_proc_gen += 1;
        }
        for id in ids {
            self.deferred_read_visits += 1;
            if id >= n {
                marker = true;
                continue;
            }
            let (w, b) = (id >> 6, 1u64 << (id & 63));
            if self.deferred_proc_seen[w] & b == 0 {
                self.deferred_proc_seen[w] |= b;
                self.deferred_proc_entries.push(id as u32);
            }
        }
        if marker && !self.deferred_proc_unres {
            self.deferred_proc_unres = true;
            self.deferred_proc_entries.push(u32::MAX);
        }
    }

    /// #1149: the listed-once bits of `deferred_proc_entries`, rebuilt from
    /// the list (a restored checkpoint holds only the list).
    pub(super) fn rebuild_deferred_proc_seen(&mut self) {
        let n = self.dirty_signals.len();
        self.deferred_proc_gen += 1;
        self.deferred_proc_seen.clear();
        self.deferred_proc_seen.resize(n.div_ceil(64), 0);
        self.deferred_proc_unres = false;
        for &sid in &self.deferred_proc_entries {
            let sid = sid as usize;
            if sid < n {
                self.deferred_proc_seen[sid >> 6] |= 1u64 << (sid & 63);
            } else {
                self.deferred_proc_unres = true;
            }
        }
    }

    /// Whether a settle pass would evaluate nothing: no dirty signal has a
    /// combinational reader, and nothing besides the dirty set (deferred or
    /// unresolved entries, packed segments, the first time-0 pass, pending
    /// gate or sensitivity refreshes, self-latching blocks, a deferring
    /// settle's change list) seeds the pass.
    #[inline]
    fn settle_has_no_work(&self) -> bool {
        if self.proc_settle_defer
            || !self.deferred_proc_entries.is_empty()
            || !self.dirty_packed_segs.is_empty()
            || !self.comb_unresolved_idx.is_empty()
            || !self.self_latch.is_empty()
            || !self.bit_sens_pending.is_empty()
            || self.comb_dep_edges.len() != self.comb_dep_entries.len()
            || !self.ctl_rearm_pending.is_empty()
            || !self.ts_ctl_rearm_pending.is_empty()
            || !self.case_ctl_rearm_pending.is_empty()
            || (self.time == 0 && !self.comb_time0_fired && !self.comb_entries.is_empty())
        {
            return false;
        }
        let offsets = &self.comb_dep_offsets;
        self.dirty_list.iter().all(|&id| {
            !self.dirty_signals[id]
                || (offsets
                    .get(id + 1)
                    .is_none_or(|&hi| offsets[id] == hi)
                    && Self::sig_range_deps_in(&self.sig_range_deps, id).is_none())
        })
    }

    /// Whether `settle_combinatorial` would evaluate nothing and change
    /// nothing but what `settle_trivially` changes: no force or procedural
    /// assign tracks an operand, no BSP mode, no held time-0 entry, no
    /// sleeping two-state entry or release to re-drive, no VPI callback to
    /// check, and the dirty set (if any) reaches no combinational reader
    /// (`settle_has_no_work`).
    #[inline]
    pub(super) fn settle_is_trivial(&self) -> bool {
        !self.finished
            && self.comb_time0_held.is_empty()
            && self.active_force_exprs.is_empty()
            && self.proc_assign_exprs.is_empty()
            && !self.bsp_shadow
            && !self.bsp_settle
            && self.ts_sleep.is_empty()
            && !self.settling
            && self.pending_release_ids.is_empty()
            && self.vpi_cb_mask == 0
            && if self.dirty_any {
                self.settle_has_no_work()
            } else {
                self.proc_settle_defer
                    || (self.deferred_proc_entries.is_empty() && self.dirty_packed_segs.is_empty())
            }
    }

    /// `settle_combinatorial` when `settle_is_trivial` holds: the settle
    /// phase is counted and the dirty marks are consumed.
    #[inline]
    pub(super) fn settle_trivially(&mut self) {
        if self.event_measure {
            self.event_phase += 1;
        }
        if self.dirty_any {
            self.settle_calls += 1;
            for &id in &self.dirty_list {
                self.dirty_signals[id] = false;
            }
            self.dirty_list.clear();
            self.dirty_any = false;
        }
    }

    pub(super) fn settle_combinatorial_inner(&mut self) {
        if !self.ts_sleep.is_empty() {
            self.ts_wake_sleepers();
        }

        if self.settling {
            return;
        }
        // #35: deferred cont-assign entries make a full settle necessary even
        // when nothing is freshly dirty — the deferral consumed the source
        // dirt when it recorded the entries.
        if !self.dirty_any
            && (self.proc_settle_defer
                || (self.deferred_proc_entries.is_empty() && self.dirty_packed_segs.is_empty()))
        {
            return;
        }
        // A procedural write to a signal no continuous assignment reads (a
        // process's own state, a counter, a `t <= #d ~t` toggle) leaves the
        // pass below nothing to evaluate: it would only consume the dirty
        // marks. Consume them here and skip the pass's table set-up.
        if self.settle_has_no_work() {
            self.settle_calls += 1;
            for &id in &self.dirty_list {
                self.dirty_signals[id] = false;
            }
            self.dirty_list.clear();
            self.dirty_any = false;
            return;
        }
        self.settling = true;
        self.settle_calls += 1;

        // Edges first: picking the controlling-value gates changes which
        // entries the gate lane may take.
        if self.comb_dep_edges.len() != self.comb_dep_entries.len()
            || !self.bit_sens_pending.is_empty()
        {
            self.bit_sens_refresh();
            self.build_sig_part_read();
        } else if self.sig_part_read.len() != self.comb_dep_offsets.len().saturating_sub(1) {
            // Not carried by a checkpoint.
            self.build_sig_part_read();
        }
        if !self.ctl_rearm_pending.is_empty() {
            for s in std::mem::take(&mut self.ctl_rearm_pending) {
                self.ctl_rearm(s);
            }
        }
        if !self.ts_ctl_rearm_pending.is_empty() {
            for s in std::mem::take(&mut self.ts_ctl_rearm_pending) {
                self.ts_ctl_rearm(s);
            }
        }
        if !self.case_ctl_rearm_pending.is_empty() {
            for s in std::mem::take(&mut self.case_ctl_rearm_pending) {
                self.case_ctl_rearm(s);
            }
        }
        if !self.gate_lane_valid || self.gate_lane.len() != self.comb_entries.len() {
            self.build_gate_lane();
        }
        if self.comb_self_exempt.len() != self.comb_entries.len() {
            self.build_comb_self_exempt();
        }
        if self.comb_observer.len() != self.comb_entries.len() {
            self.build_comb_observer();
        }
        if !self.quiet_valid || self.quiet_bits.len() != self.signal_table.len().div_ceil(64) {
            self.build_quiet_bits();
        }
        let entries = std::mem::take(&mut self.comb_entries);
        self.settle_entries_view = (entries.as_ptr(), entries.len());
        let dep_offsets = std::mem::take(&mut self.comb_dep_offsets);
        let dep_entries = std::mem::take(&mut self.comb_dep_entries);
        let mut dep_edges = std::mem::take(&mut self.comb_dep_edges);
        let sig_range_deps = std::mem::take(&mut self.sig_range_deps);
        debug_assert_eq!(dep_edges.len(), dep_entries.len());
        let tree_sig = std::mem::take(&mut self.is_clock_tree_signal);
        let tree_entry = std::mem::take(&mut self.is_clock_tree_entry);
        let num_entries = entries.len();

        // Resize persistent buffers if needed (only happens once)
        if self.settle_triggered.len() < num_entries {
            self.settle_triggered.resize(num_entries, false);
        }
        // The trigger bitmap and the next-pass worklist move into locals for
        // the duration of the settle, exactly like `entries`/`dep_*` above.
        // Both are indexed by every propagation step, and as `self` fields
        // LLVM has to reload their base pointer after each `&mut self` call in
        // the evaluation arms. Re-entry can't observe the empty fields: both
        // settle drivers bail on `self.settling`, which is already set, and
        // nothing else touches them. Restored on every exit path below.
        let mut triggered = std::mem::take(&mut self.settle_triggered);
        let mut next_list = std::mem::take(&mut self.settle_triggered_list);
        // The lane bypasses the per-entry hooks (activity monitor, trace,
        // per-entry profile, path census), so it is off while any is armed.
        let lane_on = !self.activity_mon
            && self.trace_always.is_none()
            && !self.profile_report
            && !self.trace_comb_paths
            && self.proc_depth == 0
            && !self.proc_settle_defer;
        let mut gate_queue = std::mem::take(&mut self.gate_queue);
        let mut gate_queued = std::mem::take(&mut self.gate_queued);

        let mut total_iters = 0u64;
        let limit = self.settle_limit as u64;

        // One-time seed: consume the initial dirty set, mark dependents.
        // settle_triggered acts as persistent "needs evaluation" across passes.
        for &eidx in &next_list {
            triggered[eidx] = false;
        }
        next_list.clear();
        // Before the deferred signals below are marked again: a deferring
        // settle has noted the ones that did change.
        let has_self_latch = !self.self_latch.is_empty();
        if has_self_latch {
            for &id in &self.dirty_list {
                if self.dirty_signals[id] {
                    self.self_latch.note_change(id);
                }
            }
        }
        // #35: a FULL settle first re-dirties the source signals of the
        // entries a deferring (post-proc-write) settle skipped, so they
        // re-trigger through the ordinary dependency walk below.
        // #t0-comb-defer: during the time-0 start batch the deferrals stay
        // held — a settle triggered by something else (clock generator,
        // tick top) must not consume them before the last start has run.
        if !self.proc_settle_defer
            && (self.time != 0 || self.t0_starts_remaining == 0)
            && !self.deferred_proc_entries.is_empty()
        {
            let mut deferred = std::mem::take(&mut self.deferred_proc_entries);
            for &sid in &deferred {
                let sid = sid as usize;
                if sid < self.dirty_signals.len() {
                    if let Some(w) = self.deferred_proc_seen.get_mut(sid >> 6) {
                        *w &= !(1u64 << (sid & 63));
                    }
                    if !self.dirty_signals[sid] {
                        self.dirty_signals[sid] = true;
                        self.dirty_list.push(sid);
                    }
                }
            }
            self.deferred_proc_unres = false;
            self.deferred_proc_gen += 1;
            // The list keeps its allocation for the next deferral.
            deferred.clear();
            self.deferred_proc_entries = deferred;
            self.dirty_any = true;
        }
        // First time-0 settle pass: don't fire `always @(list)` blocks that
        // can reach `$finish`/`$stop` — they should suspend at their event
        // control until a sensitivity input actually transitions, not run
        // with uninitialised inputs (see CombEntry::defer_at_time0).
        let skip_deferred_at_t0 = self.time == 0 && !self.comb_time0_fired;
        let seed_dirty_len = self.dirty_list.len();
        // `$ctl`: whether a seeded signal's edges may carry a `CtlGate`
        // mask (then a zero mask skips the dependent). Two instances, so a
        // design without controlled gates runs the original loop.
        macro_rules! seed_dirty {
            ($ctl:expr) => {
                for seed_idx in 0..seed_dirty_len {
                    let id = self.dirty_list[seed_idx];
                    if self.dirty_signals[id] {
                        self.dirty_signals[id] = false;
                        if id + 1 < dep_offsets.len() {
                            let lo = dep_offsets[id] as usize;
                            let hi = dep_offsets[id + 1] as usize;
                            let tree_clk = tree_sig.get(id).copied().unwrap_or(false);
                            let masked: bool = $ctl(id);
                            for (j, &eidx_u32) in dep_entries[lo..hi].iter().enumerate() {
                                let eidx = eidx_u32 as usize;
                                if skip_deferred_at_t0 && entries[eidx].defer_at_time0 {
                                    continue;
                                }
                                // A controlled `CtlGate` masked this edge
                                // (static masks are never zero on such a
                                // signal).
                                if masked && dep_edges[lo + j].mask == 0 {
                                    continue;
                                }
                                // the eager clock-tree pass already evaluated these
                                if tree_clk && tree_entry.get(eidx).copied().unwrap_or(false) {
                                    continue;
                                }
                                if lane_on && dep_edges[lo + j].gate_slot != 0 {
                                    let gate = (dep_edges[lo + j].gate_slot - 1) as usize;
                                    if !gate_queued[gate] {
                                        gate_queued[gate] = true;
                                        gate_queue.push(gate as u32);
                                    }
                                    continue;
                                }
                                if !triggered[eidx] {
                                    triggered[eidx] = true;
                                    next_list.push(eidx);
                                }
                            }
                        }
                        if let Some(rdeps) = Self::sig_range_deps_in(&sig_range_deps, id) {
                            if !self.late_gate_ranges.is_empty() {
                                self.note_late_gate_cell(id);
                            }
                            for &eidx_u32 in rdeps {
                                let eidx = eidx_u32 as usize;
                                if skip_deferred_at_t0 && entries[eidx].defer_at_time0 {
                                    continue;
                                }
                                if !triggered[eidx] {
                                    triggered[eidx] = true;
                                    next_list.push(eidx);
                                }
                            }
                        }
                    }
                }
            };
        }
        // A deferring settle lists the signals that change in it: first its
        // seeds (the signals the process wrote), noted before seeding
        // consumes their dirty marks, then each output an eager entry
        // changes (`trigger_deps!`). `defer_listed` of them are in
        // `deferred_proc_entries` already.
        let defer_mode = self.proc_settle_defer;
        let note_changes = defer_mode || has_self_latch;
        let mut defer_changed = std::mem::take(&mut self.defer_changed);
        defer_changed.clear();
        let mut defer_listed = 0usize;
        if defer_mode {
            for &id in &self.dirty_list[..seed_dirty_len] {
                if self.dirty_signals.get(id).copied().unwrap_or(false) {
                    defer_changed.push(id);
                }
            }
        }
        if self.ctl_sig.is_empty() {
            seed_dirty!(|_id: usize| false);
        } else {
            let ctl_sig = std::mem::take(&mut self.ctl_sig);
            seed_dirty!(|id: usize| ctl_sig.get(id).copied().unwrap_or(false));
            self.ctl_sig = ctl_sig;
        }
        self.dirty_list.clear();
        self.dirty_any = false;
        if !defer_mode && !self.dirty_packed_segs.is_empty() {
            let dirty_segs = std::mem::take(&mut self.dirty_packed_segs);
            for seg in dirty_segs {
                if seg < self.packed_seg_dirty.len() {
                    self.packed_seg_dirty[seg] = false;
                }
                if let Some(deps) = self.packed_seg_deps.get(seg) {
                    for &eidx_u32 in deps {
                        let eidx = eidx_u32 as usize;
                        if skip_deferred_at_t0 && entries[eidx].defer_at_time0 {
                            continue;
                        }
                        if !triggered[eidx] {
                            triggered[eidx] = true;
                            next_list.push(eidx);
                        }
                    }
                }
            }
        }

        // Unresolved entries always re-eval. Iterate the precomputed
        // index list instead of scanning `0..num_entries` (can be ~500K
        // and is called on every BlockingAssign). A t0-deferred entry (a
        // write-free `always @(list)` observer, unresolved because it reads
        // $time) is held back on the first t0 settle — same rule the
        // dirty-seed loop above applies (§9.2.2.1).
        for &eidx in self.comb_unresolved_idx.iter() {
            if eidx < num_entries && !triggered[eidx] {
                if skip_deferred_at_t0 && entries[eidx].defer_at_time0 {
                    continue;
                }
                triggered[eidx] = true;
                next_list.push(eidx);
            }
        }
        // Time-0 / empty-read-set fire unconditionally — but only the FIRST
        // settle call at time=0 needs to seed them. Subsequent settle calls
        // at the same (or later) time rely on dirty propagation through the
        // worklist. The prior O(num_entries) scan per call was ~500μs on
        // c910 and dominated per-assign cost during memory-init loops.
        //
        // `num_entries > 0` keeps the one-shot from being CONSUMED before the
        // comb graph exists. Class static initializers run during elaboration
        // (the `registry spec static init` phase), long before
        // `build combinational entries`; a blocking write in one of them
        // reaches `settle_after_proc_write`, whose settle finds an empty
        // entry list. Latching there seeded nothing yet retired the flag, so
        // the real time-0 settle skipped `comb_time0_idx` entirely and every
        // entry with an EMPTY READ SET — a constant-RHS continuous assign
        // such as `assign a[i][v][j] = '0;` — never evaluated at all, leaving
        // its net x for the whole run. UVM's parameterized-class registry
        // makes that early static-init settle happen in any UVM testbench.
        // Nothing re-seeds the time-0 entries at the yield: one this settle
        // seeds lists its reads if deferred.
        let t0_seeded = self.time == 0 && !self.comb_time0_fired && num_entries > 0;
        if self.time == 0 && !self.comb_time0_fired && num_entries > 0 {
            for &eidx in self.comb_time0_idx.iter() {
                if eidx < num_entries && !triggered[eidx] {
                    triggered[eidx] = true;
                    next_list.push(eidx);
                }
            }
            self.comb_time0_fired = true;
        }

        if next_list.is_empty() && gate_queue.is_empty() {
            self.settle_entries_view = (std::ptr::null(), 0);
            self.comb_entries = entries;
            self.comb_dep_offsets = dep_offsets;
            self.comb_dep_entries = dep_entries;
            self.comb_dep_edges = dep_edges;
            self.sig_range_deps = sig_range_deps;
            self.is_clock_tree_signal = tree_sig;
            self.is_clock_tree_entry = tree_entry;
            self.settle_triggered = triggered;
            self.settle_triggered_list = next_list;
            self.defer_changed = defer_changed;
            if self.profile_report {
                self.prof_cur.store(
                    crate::compiler::prof_sampler::KIND_OTHER,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
            self.gate_queue = gate_queue;
            self.gate_queued = gate_queued;
            if has_self_latch && !defer_mode {
                self.self_latch.end_settle();
            }
            self.settling = false;
            return;
        }
        let caller_regs = self.enter_private_regs();

        // Chaotic-iteration loop: drain a sorted worklist of triggered
        // entries each pass. New triggers added during a pass (via worklist
        // propagation below) land in `settle_triggered_list` for the next
        // pass. Sorting per pass keeps entries processed in topo order
        // (small k since only triggered entries appear), which is dramatically
        // faster than a 0..num_entries linear scan when num_entries is large
        // (e.g. ~467K on c910) but the triggered set is small.
        let mut cur_list = std::mem::take(&mut self.settle_dirty_ids);
        cur_list.clear();
        // Settle-limit attribution: when the loop is about to exhaust its
        // budget, record which signals are still being written — and by
        // which entry — so the warning below can NAME the non-converging
        // ring instead of just saying "signals may not have converged".
        // Costs one compare per pass until the final CHURN_TAIL passes.
        const CHURN_TAIL: u64 = 3;
        let mut churn: Vec<(usize, usize)> = Vec::new(); // (signal_id, entry_idx)
        let mut converged = false;

        // Diagnostic modes are latched for the whole settle: every one of
        // these is a construction-time / CLI flag, and `self.time` cannot
        // advance while `settling` is set — so re-reading them from `self` on
        // each of the ~679 entry evaluations per settle call is pure overhead.
        let prof_on = self.profile_timing;
        // Profile bookkeeping sized once per settle, not per evaluation.
        if prof_on && self.prof_entry_counts.len() != num_entries {
            self.prof_entry_counts.resize(num_entries, 0);
        }
        if self.profile_report && self.prof_sampler.is_none() {
            let s = crate::compiler::prof_sampler::ProfSampler::start();
            self.prof_cur = s.cur.clone();
            self.prof_sampler = Some(s);
        }
        static PREFETCH_MODE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        let prefetch_mode = *PREFETCH_MODE.get_or_init(|| {
            std::env::var("XEZIM_PREFETCH_MODE")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        });
        // Settle-worklist prefetch distance (entries ahead of the cursor).
        // Default 0 in mode 0: two-state arena entries never load `entries[]`,
        // so prefetching `entries[nxt]` pollutes L1 with dead 64B lines.
        let prefetch_dist: usize = {
            static D: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
            *D.get_or_init(|| {
                std::env::var("XEZIM_PREFETCH_DIST")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(if prefetch_mode == 0 { 0 } else { 8 })
            })
        };
        static INJECT_PREFETCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let inject_prefetch = *INJECT_PREFETCH
            .get_or_init(|| std::env::var("XEZIM_INJECT_PREFETCH").ok().as_deref() == Some("1"));
        let mon_on = self.activity_mon;
        let trace_on = self.trace_always.is_some();
        // Any per-evaluation diagnostic hook armed. All are construction-time
        // or CLI modes, fixed for the settle, so a normal run tests one bool
        // per evaluation instead of six.
        let diag_on = self.trace_comb_paths
            || self.coact_enabled
            || prof_on
            || mon_on
            || trace_on
            || self.profile_report;
        let warn_x_on = self.warn_x && self.time > 0;
        // Profiling counters accumulate in registers and fold back into `self`
        // once, instead of a read-modify-write per evaluation.
        // Dependents injected into the running pass, as a bitset plus the
        // index of the smallest pending one. A binary heap here cost a
        // push/pop per dependency edge (~780M per CoreMark run); the bitset
        // is one OR per injection and a forward word scan per take.
        let mut inject_bits: Vec<u64> = std::mem::take(&mut self.settle_inject_bits);
        let words = num_entries.div_ceil(64).max(1);
        if inject_bits.len() < words {
            inject_bits.resize(words, 0);
        }
        let mut next_inject: usize = usize::MAX;
        // Summary level: bit `w` set iff `inject_bits[w] != 0`, so the
        // forward scan for the next injected entry skips empty words in
        // one step instead of walking the whole (30k-entry / 470-word on
        // c906) bitset each time — that walk was 6% of the settle loop.
        let mut inject_sum: Vec<u64> = std::mem::take(&mut self.settle_inject_sum);
        let sum_words = words.div_ceil(64).max(1);
        if inject_sum.len() < sum_words {
            inject_sum.resize(sum_words, 0);
        }
        fn next_set_bit(bits: &[u64], sum: &[u64], from: usize) -> usize {
            let w = from >> 6;
            if w >= bits.len() {
                return usize::MAX;
            }
            let word = bits[w] & (u64::MAX << (from & 63));
            if word != 0 {
                return (w << 6) + word.trailing_zeros() as usize;
            }
            next_injected_word(bits, sum, w + 1)
        }
        #[inline]
        fn next_injected_word(bits: &[u64], sum: &[u64], first: usize) -> usize {
            let mut sw = first >> 6;
            if sw >= sum.len() {
                return usize::MAX;
            }
            let mut sword = sum[sw] & (u64::MAX << (first & 63));
            loop {
                if sword != 0 {
                    let nw = (sw << 6) + sword.trailing_zeros() as usize;
                    if nw >= bits.len() {
                        return usize::MAX;
                    }
                    let word = bits[nw];
                    debug_assert!(word != 0);
                    return (nw << 6) + word.trailing_zeros() as usize;
                }
                sw += 1;
                if sw >= sum.len() {
                    return usize::MAX;
                }
                sword = sum[sw];
            }
        }
        let pop_word = self.settle_pop_word;
        // §4.5, §9.2.2.2: an observer entry (`build_comb_observer`) is a
        // process of its own whose writes nothing in the settle reads. Triggered
        // while other entries are still settling, it waits in `held_obs`
        // (still marked triggered) and runs in a pass of its own once they
        // have converged. Run in its topological slot, an observer that a
        // cycle of continuous assignments feeds (a carry chain, one vector
        // written bit by bit while it is read) ran once per carry step, and
        // an immediate assertion in it failed on values that never coexist.
        let has_obs = self.comb_has_observer;
        let has_mux_guard = !self.mux_guard_by_entry.is_empty();
        let has_clock_tree = !tree_sig.is_empty();
        // Hoist observer and deferral checks out of the clean settle loop.
        let fast_no_guard = !self.proc_settle_defer
            && !has_obs
            && !self.in_pre_process_settle
            && !has_mux_guard
            && !has_self_latch
            && !diag_on;
        // Latch clean-settle fast path for `after_signal_write_inner`: avoids
        // checking 8 global observer flags on every signal write (~1.7B/run).
        self.fast_quiet_obs = self.signal_commit_plan.is_empty()
            && self.quiet_valid
            && self.value_trace_ids.is_none()
            && !self.dump_dirty_active
            && self.active_force_exprs.is_empty()
            && !(self.event_measure && !self.armed_edge)
            && !self.in_edge_block
            && !self.in_edge_cont
            && !self.dirty_edge
            && !self.dirty_edge_shadow
            && self.arm_census.is_none()
            && !self.profile_report;
        let observer = std::mem::take(&mut self.comb_observer);
        let mut held_obs: Vec<usize> = Vec::new();
        let mut obs_pass_next = false;
        let mut n_evals = 0u64;
        let mut mux_skipped = 0u64;
        let mut n_dc = 0u64;
        let mut n_ab = 0u64;
        let mut n_repass = 0u64;
        // Settle census (folded back once, like the counters above).
        let mut n_writes = 0u64;
        let mut n_dep_edges = 0u64;
        // XEZIM_SENS_CHECK (`sens_check.rs`): every dependent a change mask
        // skips is noted, and run again once the settle converges.
        let mut sens = self.sens_check.take();
        let mut sens_verifying = false;
        let mut sens_verify_next = false;

        // Trigger every comb entry that depends on signal `$id`, written by
        // entry `$eidx`. This is exactly what `mark_dirty_id($id)` plus the
        // loop's post-entry `dirty_list` rescan used to do, minus the round
        // trip: the push onto `dirty_list`, the `dirty_signals` set/clear
        // pair, the `dirty_any` store and a second `comb_dep_offsets` bounds
        // test. `[XZP] dirty_prop` measured 119.1M such round trips per c906
        // run, 93% of them from the fused arms below. Expanded inline (rather
        // than a method) so it can borrow the settle-local `dep_*`/worklist
        // vectors while the arms still hold `&mut self`.
        macro_rules! trigger_deps {
            ($id:expr, $eidx:expr, $chg:expr) => {{
                let __tid: usize = $id;
                let __chg: u64 = $chg;
                n_writes += 1;
                if note_changes && __chg != 0 {
                    if defer_mode {
                        defer_changed.push(__tid);
                    }
                    if has_self_latch {
                        self.self_latch.note_change(__tid);
                    }
                }
                if __tid + 1 < dep_offsets.len() {
                    // SAFETY: `__tid + 1 < dep_offsets.len()` was just tested;
                    // offsets are a CSR prefix sum into `dep_entries` and every
                    // entry index is below `num_entries` (`triggered.len()`),
                    // built together in `build_comb_entries` and validated
                    // when loaded from the prepared-comb cache.
                    let __lo = unsafe { *dep_offsets.get_unchecked(__tid) } as usize;
                    let __hi = unsafe { *dep_offsets.get_unchecked(__tid + 1) } as usize;
                    debug_assert!(__lo <= __hi && __hi <= dep_entries.len());
                    n_dep_edges += (__hi - __lo) as u64;
                    let __tree_clk =
                        has_clock_tree && tree_sig.get(__tid).copied().unwrap_or(false);
                    // SAFETY: `dep_edges` parallels `dep_entries`
                    // (`bit_sens_refresh` sizes it before every settle).
                    for __e in unsafe { dep_edges.get_unchecked(__lo..__hi) } {
                        // Bit-granular sensitivity: this dependent reads
                        // none of the bits that changed.
                        if __e.mask & __chg == 0 {
                            if let Some(sc) = sens.as_mut() {
                                sc.note_skip(__e, __tid, $eidx, __chg);
                            }
                            continue;
                        }
                        let __dep = __e.entry as usize;
                        // §9.2.2.2.1(b): an `always_comb` is never re-armed
                        // by its OWN write, nor is a self-exempt `always @*`.
                        // Merge both checks under a single `__dep == $eidx`
                        // branch so the common non-self edge pays one compare.
                        if __dep == $eidx {
                            if matches!(
                                entries[__dep].item,
                                CombItem::AlwaysBlock {
                                    is_always_comb: true,
                                    ..
                                } | CombItem::CompiledAlwaysBlock {
                                    is_always_comb: true,
                                    ..
                                }
                            ) || self
                                .comb_self_exempt
                                .get(__dep)
                                .copied()
                                .unwrap_or_else(|| entries[__dep].reads_own_writes())
                            {
                                continue;
                            }
                        }
                        if __tree_clk && tree_entry.get(__dep).copied().unwrap_or(false) {
                            continue;
                        }
                        if lane_on && __e.gate_slot != 0 {
                            let gate = (__e.gate_slot - 1) as usize;
                            if !gate_queued[gate] {
                                gate_queued[gate] = true;
                                gate_queue.push(gate as u32);
                            }
                            continue;
                        }
                        debug_assert!(__dep < triggered.len());
                        if !unsafe { *triggered.get_unchecked(__dep) } {
                            unsafe { *triggered.get_unchecked_mut(__dep) = true };
                            if __dep > $eidx {
                                // Keep the pass in entry (topological)
                                // order: an injected dependent runs BEFORE
                                // the entries that read it, so they are not
                                // re-triggered into a second pass. Appending
                                // it to the pass list ran it last and cost
                                // 15% more entry evaluations on c906.
                                // SAFETY: `inject_bits` is sized to `num_entries.div_ceil(64)`
                                // and `inject_sum` to `words.div_ceil(64)`; `__dep < num_entries`.
                                unsafe {
                                    *inject_bits.get_unchecked_mut(__dep >> 6) |=
                                        1u64 << (__dep & 63);
                                    *inject_sum.get_unchecked_mut(__dep >> 12) |=
                                        1u64 << ((__dep >> 6) & 63);
                                }
                                if __dep < next_inject {
                                    next_inject = __dep;
                                }
                            } else {
                                next_list.push(__dep);
                            }
                        }
                    }
                }
                if __chg != 0
                    && let Some(__rdeps) = Self::sig_range_deps_in(&sig_range_deps, __tid)
                {
                    if !self.late_gate_ranges.is_empty() {
                        self.note_late_gate_cell(__tid);
                    }
                    for &__dep_u32 in __rdeps {
                        let __dep = __dep_u32 as usize;
                        if __dep == $eidx
                            && (matches!(
                                entries[__dep].item,
                                CombItem::AlwaysBlock {
                                    is_always_comb: true,
                                    ..
                                } | CombItem::CompiledAlwaysBlock {
                                    is_always_comb: true,
                                    ..
                                }
                            ) || self
                                .comb_self_exempt
                                .get(__dep)
                                .copied()
                                .unwrap_or_else(|| entries[__dep].reads_own_writes()))
                        {
                            continue;
                        }
                        debug_assert!(__dep < triggered.len());
                        if !unsafe { *triggered.get_unchecked(__dep) } {
                            unsafe { *triggered.get_unchecked_mut(__dep) = true };
                            if __dep > $eidx {
                                unsafe {
                                    *inject_bits.get_unchecked_mut(__dep >> 6) |=
                                        1u64 << (__dep & 63);
                                    *inject_sum.get_unchecked_mut(__dep >> 12) |=
                                        1u64 << ((__dep >> 6) & 63);
                                }
                                if __dep < next_inject {
                                    next_inject = __dep;
                                }
                            } else {
                                next_list.push(__dep);
                            }
                        }
                    }
                }
            }};
        }
        // `mark_dirty_id`'s activity-monitor half, for the write paths that
        // now propagate directly instead of going through the dirty list.
        macro_rules! note_toggle {
            ($id:expr) => {{
                if mon_on {
                    if self.signal_toggle_counts.len() != self.signal_table.len() {
                        self.signal_toggle_counts.resize(self.signal_table.len(), 0);
                    }
                    self.signal_toggle_counts[$id] += 1;
                }
            }};
        }

        // §9.2.2.2 (#1736): reusable pre-evaluation output snapshot for
        // `always_comb`/`always @*` re-passes (`_iteration > 0`). Two blocks
        // that each write a default value and then overwrite it back to the
        // pre-eval value would otherwise re-trigger each other forever.
        let mut net_snap: Vec<(usize, Value)> = Vec::new();
        // The outputs of an entry evaluated off the two-state path, kept
        // before it runs so the propagation reports the bits that moved
        // (`value_chg_mask`) instead of the whole signal: any store the
        // four-state VM, a native plan or the interpreter makes is covered,
        // and an output not listed keeps the whole-signal mask.
        let mut vm_snap: Vec<(usize, u32)> = Vec::new();
        let mut vm_buf: Vec<u64> = Vec::new();

        // A converged batch can spend its last propagation pass before its
        // read-only observers run. Let that observer pass complete.
        while total_iters < limit || obs_pass_next || sens_verify_next {
            let _iteration = total_iters;
            total_iters += 1;
            let mut evaluated_any = false;
            let obs_pass = std::mem::take(&mut obs_pass_next);
            sens_verify_next = false;
            let capture_churn = _iteration + CHURN_TAIL >= limit;

            // Take the current worklist and sort by eidx (topo order).
            std::mem::swap(&mut cur_list, &mut next_list);
            sort_settle_batch(
                &mut cur_list,
                &mut inject_bits[..words],
                &mut inject_sum[..sum_words],
            );
            // Hot loop: >90% of iterations hit DC / CompiledContAssign /
            // CompiledAlwaysBlock — avoid scope_hint.clone() and Instant::now()
            // on those paths. Only the AST fallback arms pay that cost.
            //
            // NOTE: A previous version added a single-stage `_mm_prefetch`
            // on entries[cur_list[cur_pos+8]] which gave c906 cmark a
            // 31% wall-time win. Reverted because c910 t=1 k=0 starts
            // hanging at iters=200040 with the prefetch active despite
            // the prefetch being a semantic no-op — likely a downstream
            // cache-state interaction we haven't traced yet. Don't
            // re-enable without a c910 t=1 k=0 + t=4 k=4 cmark sanity.
            let mut cur_pos = 0usize;
            while cur_pos < cur_list.len() || next_inject != usize::MAX {
                let eidx = if next_inject != usize::MAX
                    && (cur_pos >= cur_list.len() || next_inject < cur_list[cur_pos])
                {
                    let e = next_inject;
                    let word_index = e >> 6;
                    let remaining = unsafe { *inject_bits.get_unchecked(word_index) }
                        & !(1u64 << (e & 63));
                    unsafe { *inject_bits.get_unchecked_mut(word_index) = remaining };
                    if remaining == 0 {
                        unsafe {
                            *inject_sum.get_unchecked_mut(e >> 12) &= !(1u64 << ((e >> 6) & 63));
                        }
                    }
                    next_inject = if pop_word {
                        // e is the smallest pending index. The word we
                        // just updated already excludes every earlier bit.
                        if remaining != 0 {
                            (word_index << 6) + remaining.trailing_zeros() as usize
                        } else {
                            next_injected_word(&inject_bits, &inject_sum, word_index + 1)
                        }
                    } else {
                        next_set_bit(&inject_bits, &inject_sum, e + 1)
                    };
                    // One-ahead prefetch of the NEXT injected entry's packed
                    // two-state header. The distance-8 prefetch below walks
                    // `cur_list` only; entries injected during the pass (the
                    // majority on the C906/C910 fabrics) are popped from the
                    // bitset and their header load — the loop's dominant
                    // stall — was never prefetched. The next index is known
                    // here, and this entry's evaluation (~500 host
                    // instructions) covers an L3 round trip. Bounds-checked
                    // index; the prefetch itself is inert.
                    #[cfg(target_arch = "x86_64")]
                    if inject_prefetch && next_inject < self.ts_hdr.len() {
                        unsafe {
                            core::arch::x86_64::_mm_prefetch(
                                self.ts_hdr.as_ptr().add(next_inject) as *const i8,
                                core::arch::x86_64::_MM_HINT_T0,
                            );
                        }
                    }
                    e
                } else {
                    cur_pos += 1;
                    cur_list[cur_pos - 1]
                };
                // The entry header load is the loop's dominant stall (~19%
                // of settle self-time: 35k 64-byte entries visited in
                // data-dependent order). The worklist names the upcoming
                // entries, so prefetch AHEAD of the cursor while this one
                // evaluates. One-ahead only hides the latency of a
                // dependent L1/L2 hit; the entry array is ~2 MB on the C906
                // SoC, so the misses that matter are L3 (and the 64-byte
                // entry is one line). `XEZIM_PREFETCH_DIST` tunes the
                // distance; 8 measured best, 0 disables.
                //
                // An earlier revision of this prefetch was reverted after a
                // C910 run hung with it enabled "despite the prefetch being
                // a semantic no-op". A prefetch instruction is indeed inert
                // — but the ADDRESS computation was not: it indexed
                // `cur_list[cur_pos + D]` without checking the worklist
                // length, so past the end it read a garbage index and formed
                // `entries.as_ptr().add(garbage)`, which is out-of-bounds
                // pointer arithmetic (UB) that LLVM is free to miscompile
                // around. BOTH indices are bounds-checked here, which keeps
                // the address inside the allocation on every path.
                #[cfg(target_arch = "x86_64")]
                if prefetch_dist != 0 {
                    let d = cur_pos + prefetch_dist;
                    if prefetch_mode != 0 {
                        // Two-state entries never touch `entries[]` any more:
                        // their first loads are the packed header and the
                        // arena stream. Header at full distance; the stream
                        // of the entry whose header arrived half a distance
                        // ago.
                        if d < cur_list.len() {
                            let nxt = cur_list[d];
                            if nxt < self.ts_hdr.len() {
                                unsafe {
                                    core::arch::x86_64::_mm_prefetch(
                                        self.ts_hdr.as_ptr().add(nxt) as *const i8,
                                        core::arch::x86_64::_MM_HINT_T0,
                                    );
                                }
                            }
                        }
                        if prefetch_mode >= 2 {
                            let d2 = cur_pos + prefetch_dist / 2;
                            if d2 < cur_list.len() {
                                let nxt = cur_list[d2];
                                if let Some(h) = self.ts_hdr.get(nxt) {
                                    let off = h.off as usize;
                                    if h.kind() != 0 && off < self.ts_arena.len() {
                                        unsafe {
                                            core::arch::x86_64::_mm_prefetch(
                                                self.ts_arena.as_ptr().add(off) as *const i8,
                                                core::arch::x86_64::_MM_HINT_T0,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        // Mode 3: the signal VALUES the entry loads first —
                        // the random 32-byte `Value` fetch at the head of
                        // nearly every two-state block is the executor's
                        // dominant stall. The stream was prefetched half a
                        // distance ago; read its first two instructions and
                        // touch the values they will load.
                        if prefetch_mode >= 3 {
                            let d3 = cur_pos + prefetch_dist / 4;
                            if d3 < cur_list.len() {
                                let nxt = cur_list[d3];
                                if let Some(h) = self.ts_hdr.get(nxt) {
                                    let off = h.off as usize;
                                    if h.kind() != 0 {
                                        let n = h.len().min(3);
                                        for k in 0..n {
                                            let Some(insn) = self.ts_arena.get(off + k) else {
                                                break;
                                            };
                                            use super::bytecode::TsInsn as T;
                                            let sig = match insn {
                                                T::LoadSig { sig, .. }
                                                | T::SigRange { sig, .. }
                                                | T::SigBit { sig, .. }
                                                | T::LoadSigNot { sig, .. }
                                                | T::SigRangeEqC { sig, .. }
                                                | T::LoadSigLogAnd { sig, .. }
                                                | T::SigBitNot { sig, .. }
                                                | T::LoadSigLogOr { sig, .. }
                                                | T::LoadSigAnd { sig, .. }
                                                | T::LoadSigRepl { sig, .. }
                                                | T::LoadSigSigRange { sig, .. }
                                                | T::SigRangeAnd { sig, .. }
                                                | T::SigRangeEq { sig, .. }
                                                | T::LoadSigBrNz { sig, .. }
                                                | T::BrSigFalse { sig, .. }
                                                | T::LoadSig2 { sig1: sig, .. }
                                                | T::SigBit2 { sig1: sig, .. } => *sig as usize,
                                                _ => continue,
                                            };
                                            if sig < self.signal_table.len() {
                                                unsafe {
                                                    core::arch::x86_64::_mm_prefetch(
                                                        self.signal_table.as_ptr().add(sig)
                                                            as *const i8,
                                                        core::arch::x86_64::_MM_HINT_T0,
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else if d < cur_list.len() {
                        let nxt = cur_list[d];
                        if nxt < entries.len() {
                            unsafe {
                                core::arch::x86_64::_mm_prefetch(
                                    entries.as_ptr().add(nxt) as *const i8,
                                    core::arch::x86_64::_MM_HINT_T0,
                                );
                            }
                        }
                    } else if cur_pos < cur_list.len() {
                        // Tail of a short worklist: fall back to one-ahead so
                        // small settle passes keep the original behaviour.
                        let nxt = cur_list[cur_pos];
                        if nxt < entries.len() {
                            unsafe {
                                core::arch::x86_64::_mm_prefetch(
                                    entries.as_ptr().add(nxt) as *const i8,
                                    core::arch::x86_64::_MM_HINT_T0,
                                );
                            }
                        }
                    }
                }
                if !triggered[eidx] {
                    continue;
                }
                // Consume the trigger now. If any signal is written AGAIN
                // later this pass (or next), the entry is re-triggered by
                // the worklist propagation below.
                triggered[eidx] = false;
                if self.always_inactive_any
                    && entries[eidx]
                        .cold
                        .always_pid
                        .is_some_and(|p| self.is_always_pid_inactive(p))
                {
                    continue;
                }
                if !fast_no_guard {
                    if self.proc_settle_defer
                        && (matches!(
                            entries[eidx].item,
                            CombItem::ContAssign { .. }
                                | CombItem::CompiledContAssign { .. }
                                | CombItem::DirectCopy { .. }
                                | CombItem::FastDirectCopy { .. }
                                | CombItem::FastDirectFanout { .. }
                                | CombItem::BulkArrayCopy { .. }
                                | CombItem::FusedBufFanout { .. }
                                | CombItem::FusedAndFanout { .. }
                                | CombItem::AlwaysBlock { .. }
                                | CombItem::CompiledAlwaysBlock { .. }
                        ) || self.gate_entry_is_assign_origin(&entries[eidx]))
                    {
                        if matches!(
                            entries[eidx].item,
                            CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. }
                        ) && !t0_seeded
                            && !defer_changed.is_empty()
                        {
                            if defer_listed < defer_changed.len() {
                                self.defer_proc_reads(defer_changed[defer_listed..].iter().copied(), false);
                                defer_listed = defer_changed.len();
                            }
                            continue;
                        }
                        if let CombItem::BulkArrayCopy { runs } = &entries[eidx].item {
                            for run in runs.iter() {
                                if is_packed_id(run.src_first) {
                                    self.note_packed_seg_dirty(run.src_first);
                                }
                            }
                        }
                        for &seg in &entries[eidx].cold.read_packed_segs {
                            if seg < self.packed_seg_dirty.len() && !self.packed_seg_dirty[seg] {
                                self.packed_seg_dirty[seg] = true;
                                self.dirty_packed_segs.push(seg);
                            }
                            self.dirty_any = true;
                        }
                        // An entry with an unresolved read comes here on every
                        // blocking write; its reads are listed once per drain.
                        if self.deferred_entry_gen.len() != entries.len() {
                            self.deferred_entry_gen.clear();
                            self.deferred_entry_gen.resize(entries.len(), 0);
                        }
                        if self.deferred_entry_gen[eidx] == self.deferred_proc_gen {
                            continue;
                        }
                        if !entries[eidx].cold.read_sig_ranges.is_empty() {
                            for &(lo, _) in &entries[eidx].cold.read_sig_ranges {
                                self.defer_proc_reads([lo], false);
                            }
                        }
                        let reads = &entries[eidx].cold.read_signal_ids;
                        self.defer_proc_reads(
                            reads.iter().map(|&x| x as usize),
                            entries[eidx].has_unresolved_reads && reads.is_empty(),
                        );
                        self.deferred_entry_gen[eidx] = self.deferred_proc_gen;
                        continue;
                    }
                    if has_obs && !obs_pass && observer.get(eidx).copied().unwrap_or(false) {
                        triggered[eidx] = true;
                        held_obs.push(eidx);
                        continue;
                    }
                    if self.in_pre_process_settle && entries[eidx].defer_at_time0 {
                        self.t0_deferred_ran.insert(eidx);
                    }
                    if has_mux_guard
                        && let Some(Some(slot)) = self.mux_guard_by_entry.get(eidx)
                        && self.mux_body_unchanged(slot.get() - 1)
                    {
                        mux_skipped += 1;
                        continue;
                    }
                    if has_self_latch
                        && let Some(latch) = &entries[eidx].cold.self_latch
                        && self.self_latch_runs_twice(eidx, &latch.inputs)
                    {
                        triggered[eidx] = true;
                        next_list.push(eidx);
                    }
                }
                if !self.delayed_bit_reads.is_empty()
                    && let Some((src, previous)) = self.delayed_bit_reads.get_mut(&eidx)
                {
                    let bit = self.signal_table[src.sig_id as usize].get_bit(src.bit as usize);
                    if previous.replace(bit) == Some(bit) {
                        continue;
                    }
                }
                evaluated_any = true;
                let dirty_before = self.dirty_list.len();

                n_evals += 1;
                net_snap.clear();
                // An always/comb block re-running within a time step flushes
                // the unique/priority violation it may have queued on the
                // previous evaluation of the same slot (IEEE 1800-2023
                // §12.5.3.1 / §12.4.2.1): a transient overlap/miss that a
                // later input change in the same slot removes must not
                // mature. The plan/fast-path evaluation below does not flush
                // otherwise, so this is the one spot that covers every path.
                if !self.pending_unique_violations.is_empty()
                    && let Some(pid) = entries[eidx].cold.always_pid
                {
                    self.flush_deferred_reports(pid);
                }
                if sens_verifying && let Some(sc) = sens.as_mut() {
                    sc.snap_outputs(
                        eidx,
                        &entries[eidx].cold.write_signal_ids,
                        &self.signal_table,
                    );
                }
                if _iteration > 0 {
                    n_repass += 1;
                    if matches!(
                        entries[eidx].item,
                        CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. }
                    ) {
                        for &wid in &entries[eidx].cold.write_signal_ids {
                            let wid = wid as usize;
                            if let Some(v) = self.signal_table.get(wid) {
                                net_snap.push((wid, v.clone()));
                            }
                        }
                    }
                }
                if !fast_no_guard && diag_on {
                    if self.trace_comb_paths {
                        if eidx >= self.comb_eval_counts.len() {
                            self.comb_eval_counts.resize(eidx + 1, [0; 2]);
                            self.comb_eval_last_time.resize(eidx + 1, u64::MAX);
                        }
                        self.comb_eval_counts[eidx][0] += 1;
                        if self.comb_eval_last_time[eidx] == self.time {
                            self.comb_eval_counts[eidx][1] += 1;
                        }
                        self.comb_eval_last_time[eidx] = self.time;
                    }
                    // Co-activation stamp: count, per predecessor edge, how often
                    // this entry evaluates in the same TIME SLOT as that
                    // predecessor. Opt-in; ~4 loads per eval when enabled.
                    if self.coact_enabled {
                        let now = self.time;
                        let lo = self.coact_pred_off[eidx] as usize;
                        let hi = self.coact_pred_off[eidx + 1] as usize;
                        for k in lo..hi {
                            let p = self.coact_pred_ent[k] as usize;
                            if self.coact_epoch[p] == now {
                                self.coact_edge_count[k] += 1;
                            }
                        }
                        self.coact_epoch[eidx] = now;
                    }
                    // Which CombItem shapes actually dominate evaluation — the
                    // number that says whether to attack the interpreter or the
                    // worklist. Gated: `profile_timing` is already an opt-in slow
                    // mode (it adds Instant::now() on these paths), so a normal
                    // run does not pay for this match.
                    if prof_on {
                        // The per-shape histogram is derived from these counts
                        // and each entry's static kind at report time.
                        self.prof_entry_counts[eidx] += 1;
                    }
                    if mon_on {
                        if let Some(slot) = self.activity_counts.get_mut(eidx) {
                            *slot += 1;
                        }
                    }
                    if trace_on {
                        let label = self.comb_entry_trace_label(eidx, &entries[eidx]);
                        self.trace_always_fire(&label);
                    }
                    // Profile report: two clock reads per evaluation made the
                    // settle 35% slower on gate-level designs; the sampler
                    // thread times what this one store publishes.
                    if self.profile_report {
                        self.prof_cur.store(
                            crate::compiler::prof_sampler::KIND_COMB | eidx as u64,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    }
                }
                // Plan-first fast path: an entry with a resolved two-state
                // plan runs straight from the plan table — no `CombEntry`
                // load (a cache miss on this design's 30k-entry table), no
                // item match, no `dispatch_comb_plan` round trip. A guard
                // bail falls through to the ordinary path below, which
                // re-dispatches (and demotes) exactly as before.
                let mut ts_fast = false;
                // A native bail keeps its write records: the stores it
                // made before the bail are already in the table, and the
                // executor's re-run below finds them unchanged.
                #[cfg(feature = "jit")]
                let mut ts_keep_recs = false;
                #[cfg(not(feature = "jit"))]
                let ts_keep_recs = false;
                #[cfg(feature = "jit")]
                if self.proc_depth == 0 && self.ts_jit_on {
                    if let Some(Some((f, off))) = self.ts_jit_fns.get(eidx).copied() {
                        if self.ts_native_comb_run(eidx, f, off, &mut dep_edges) {
                            ts_fast = true;
                            n_dc += 1;
                            if self.trace_comb_paths {
                                self.note_comb_path(eidx, 0);
                            }
                        } else {
                            // The executor below runs the entry as it would
                            // without native code (the hazard saves are
                            // restored); the native stores' write records
                            // stay, as for an x-read bail.
                            ts_keep_recs = true;
                        }
                    }
                }
                if !ts_fast && self.proc_depth == 0 {
                    let arena_hdr = self.ts_hdr.get(eidx).copied().unwrap_or_default();
                    if arena_hdr.kind() != 0 {
                        if !ts_keep_recs {
                            self.ts_rec_n = 0;
                        }
                        self.ts_direct_writes = true;
                        let ok = self.ts_guard_and_exec_arena(eidx, arena_hdr, &mut dep_edges);
                        self.ts_direct_writes = false;
                        if !ok && self.ts_last_xbail {
                            self.ts_xbail_note(0, eidx);
                        }
                        #[cfg(feature = "jit")]
                        if ok && self.ts_jit_on {
                            self.ts_native_note_comb(eidx);
                        }
                        if ok {
                            ts_fast = true;
                            n_dc += 1;
                            if matches!(arena_hdr.kind(), 2..=4) && !self.case_ctl.is_empty() {
                                self.case_ctl_update(eidx, &mut dep_edges);
                            }
                            if self.trace_comb_paths {
                                self.note_comb_path(eidx, 0);
                            }
                        } else {
                            self.ts_ctl_set_masked(eidx, &mut dep_edges, false);
                        }
                    } else if self.ts_has_overflow
                        // Only these two variants call dispatch_comb_plan.
                        // A large program elsewhere in the design should
                        // not make every direct connection fetch a plan.
                        && matches!(
                            entries[eidx].item,
                            CombItem::CompiledAlwaysBlock { .. }
                                | CombItem::CompiledContAssign { .. }
                        )
                        && let Some(CombPlan::Ts(ts)) = self.comb_plan.get(eidx)
                    {
                        let ts = std::sync::Arc::clone(ts);
                        if !ts_keep_recs {
                            self.ts_rec_n = 0;
                        }
                        self.ts_direct_writes = true;
                        self.ts_cur_eidx = eidx as u32;
                        let ok = self.ts_guard_and_exec(&ts);
                        self.ts_direct_writes = false;
                        if !ok && self.ts_last_xbail {
                            self.ts_xbail_note(0, eidx);
                        }
                        if ok {
                            ts_fast = true;
                            n_dc += 1;
                            if self.trace_comb_paths {
                                self.note_comb_path(eidx, 0);
                            }
                        }
                    }
                }
                if !ts_fast {
                    vm_snap.clear();
                    vm_buf.clear();
                    // A few wide outputs, of up to 4096 bits each, that some
                    // dependent reads only part of: copying more per
                    // evaluation would cost more than the wakes it saves.
                    // (Any other output keeps the mask its write reports.)
                    // Test the inline item first. Direct copies and fanouts
                    // report their own change masks and never need the
                    // separately allocated list of possible outputs.
                    if matches!(
                        entries[eidx].item,
                        CombItem::CompiledAlwaysBlock { .. }
                            | CombItem::CompiledContAssign { .. }
                            | CombItem::AlwaysBlock { .. }
                            | CombItem::ContAssign { .. }
                    ) && entries[eidx].cold.write_signal_ids.len() <= 8
                    {
                        for &wid in &entries[eidx].cold.write_signal_ids {
                            let wid = wid as usize;
                            if self.sig_part_read.get(wid).copied().unwrap_or(false) {
                                let off = vm_buf.len() as u32;
                                if Self::snap_words(
                                    &self.signal_table[wid],
                                    self.signal_widths[wid],
                                    &mut vm_buf,
                                ) {
                                    vm_snap.push((wid, off));
                                }
                            }
                        }
                    }
                    if self.proc_depth != 0 && !self.ts_ctl.is_empty() {
                        self.ts_ctl_set_masked(eidx, &mut dep_edges, false);
                    }
                    if !self.ts_sleep.is_empty() {
                        if let Some(c) = self.ts_asleep_comb.get_mut(eidx) {
                            if *c != 0 {
                                *c = c.saturating_add(1);
                            }
                        }
                    }
                    match &entries[eidx].item {
                        CombItem::Noop => {}
                        CombItem::FastDirectCopy { dst_id, src_id } => {
                            // LRM §9.3.1: skip if the destination is forced.
                            // The is_empty() short-circuit avoids hashing dst_id on
                            // every eval — this arm fires ~130M times on c910 and
                            // forced_signals is empty in the common (no-force) case.
                            if self.forced_signals.is_empty()
                                || !self.forced_signals.contains_key(dst_id)
                            {
                                let (mut sv, mut sx) = self.signal_table[*src_id].raw_bits_fast();
                                // §6.11.1/§10.7: a 2-state destination drops X/Z
                                // (X/Z -> 0) on every write; the raw-bit copy would
                                // otherwise keep it (e.g. an X-at-time-0 4-state driver).
                                if sx != 0
                                    && self.signal_two_state.get(*dst_id).copied().unwrap_or(false)
                                {
                                    sv &= !sx;
                                    sx = 0;
                                }
                                let (dv, dx) = self.signal_table[*dst_id].raw_bits_fast();
                                if warn_x_on {
                                    self.warn_x_note_bits(*dst_id, dv, dx, sv, sx);
                                }
                                if (sv != dv || sx != dx)
                                    && self.signal_table[*dst_id].set_inline_bits(sv, sx)
                                {
                                    self.table_modified = true;
                                    self.after_signal_write(*dst_id);
                                    if capture_churn {
                                        churn.push((*dst_id, eidx));
                                    }
                                    note_toggle!(*dst_id);
                                    trigger_deps!(*dst_id, eidx, (sv ^ dv) | (sx ^ dx));
                                }
                            }
                            n_dc += 1;
                        }
                        CombItem::FastDirectFanout { src_id, dst_ids } => {
                            let (src_v, src_x) = self.signal_table[*src_id].raw_bits_fast();
                            // Hoist the empty-check: skip per-dst hashing entirely
                            // when nothing is forced (the common case).
                            let any_forced = !self.forced_signals.is_empty();
                            for &dst_id in dst_ids.iter() {
                                if any_forced && self.forced_signals.contains_key(&dst_id) {
                                    continue;
                                }
                                let (mut sv, mut sx) = (src_v, src_x);
                                if sx != 0
                                    && self.signal_two_state.get(dst_id).copied().unwrap_or(false)
                                {
                                    sv &= !sx;
                                    sx = 0;
                                }
                                let (dv, dx) = self.signal_table[dst_id].raw_bits_fast();
                                if warn_x_on {
                                    self.warn_x_note_bits(dst_id, dv, dx, sv, sx);
                                }
                                if (sv == dv && sx == dx)
                                    || !self.signal_table[dst_id].set_inline_bits(sv, sx)
                                {
                                    continue;
                                }
                                self.sync_mirror(dst_id);
                                self.table_modified = true;
                                self.after_signal_write(dst_id);
                                if capture_churn {
                                    churn.push((dst_id, eidx));
                                }
                                note_toggle!(dst_id);
                                trigger_deps!(dst_id, eidx, (sv ^ dv) | (sx ^ dx));
                            }
                            n_dc += dst_ids.len() as u64;
                        }
                        CombItem::DirectCopy {
                            dst_id,
                            src_id,
                            width,
                        } => {
                            // Inline fast path. On gate-level netlists (e.g. yosys
                            // synth.v output) DirectCopy fires hundreds of millions
                            // of times — picorv32 test_synth measured 1.17B
                            // entry_evals dominated by DirectCopy. The slow path
                            // below clones a `Value`, runs PartialEq, and assigns —
                            // ~50ns/call. The fast path reads raw u64 bits via the
                            // inlined `raw_bits()` and mutates the destination in
                            // place via `set_inline_bits`, skipping the clone +
                            // enum-match comparison entirely. Falls back to the
                            // slow path for SDF-delayed targets, width mismatches
                            // (need a true resize), or Wide values.
                            let dst_w = self.signal_widths[*dst_id];
                            let mut handled = false;
                            // Fast inline path for <=64-bit DirectCopy (including
                            // 2-state targets, coercing X/Z -> 0 per §10.7).
                            if *width > 0
                                && *width <= 64
                                && dst_w == *width
                                && self.signal_widths[*src_id] == *width
                                && !self.signal_real[*dst_id]
                                && !self.signal_real[*src_id]
                                && !self
                                    .signal_is_string
                                    .get(*dst_id)
                                    .copied()
                                    .unwrap_or(false)
                                && !self.signal_table[*src_id].is_real
                                && !self.signal_table[*src_id].is_fill
                                && self.signal_table[*src_id].width == *width
                                && !self.signal_table[*dst_id].is_real
                                && !self.signal_table[*dst_id].is_fill
                                && self.signal_table[*dst_id].width == *width
                                && (self.sdf_delays.is_empty()
                                    || self.sdf_delays.get(*dst_id).copied().unwrap_or(0) == 0)
                            {
                                let dst_two_state =
                                    self.signal_two_state.get(*dst_id).copied().unwrap_or(false);
                                let mask = if *width >= 64 {
                                    u64::MAX
                                } else {
                                    (1u64 << *width) - 1
                                };
                                let (mut sv, mut sx) = self.signal_table[*src_id].raw_bits();
                                sv &= mask;
                                sx &= mask;
                                if dst_two_state {
                                    sv &= !sx;
                                    sx = 0;
                                }
                                let (dv, dx) = self.signal_table[*dst_id].raw_bits();
                                let dv_m = dv & mask;
                                let dx_m = dx & mask;
                                let signed_match =
                                    self.signal_table[*dst_id].is_signed == self.signal_signed[*dst_id];
                                if warn_x_on && !dst_two_state {
                                    self.warn_x_note_bits(*dst_id, dv_m, dx_m, sv, sx);
                                }
                                if signed_match && sv == dv_m && sx == dx_m {
                                    // Already equal; no work, no dirty mark.
                                    handled = true;
                                } else if self.signal_table[*dst_id].set_inline_bits(sv, sx) {
                                    self.signal_table[*dst_id].is_signed =
                                        self.signal_signed[*dst_id];
                                    self.table_modified = true;
                                    self.after_signal_write(*dst_id);
                                    if capture_churn {
                                        churn.push((*dst_id, eidx));
                                    }
                                    note_toggle!(*dst_id);
                                    trigger_deps!(*dst_id, eidx, (sv ^ dv_m) | (sx ^ dx_m));
                                    handled = true;
                                }
                                // If set_inline_bits returned false (Wide storage),
                                // fall through to the slow path.
                            }
                            if !handled {
                                let src_val = self.signal_table[*src_id].clone();
                                // §10.7 fit to the destination net type (2-state X/Z
                                // drop, real<->int, sign/X-extend, net signedness).
                                let resized = self.fit_value_to_signal(*dst_id, &src_val);
                                let delay = self.sdf_delays.get(*dst_id).copied().unwrap_or(0);
                                if delay > 0 && self.time > 0 {
                                    // §28.16 inertial delay: a value back at the net's
                                    // own cancels the pending update; one already
                                    // pending keeps its time.
                                    if self.signal_table[*dst_id] == resized {
                                        self.cancel_delayed(*dst_id);
                                    } else if !self.delayed_update_pending_is(*dst_id, &resized) {
                                        self.schedule_delayed(*dst_id, resized);
                                    }
                                } else if self.signal_table[*dst_id] != resized {
                                    // The chunks that move, for a net some
                                    // dependent reads only part of (all of
                                    // them when only, say, the signedness
                                    // differs).
                                    let chg = if self
                                        .sig_part_read
                                        .get(*dst_id)
                                        .copied()
                                        .unwrap_or(false)
                                    {
                                        match Self::value_chg_mask(
                                            dst_w,
                                            &self.signal_table[*dst_id],
                                            &resized,
                                        ) {
                                            0 => u64::MAX,
                                            c => c,
                                        }
                                    } else {
                                        u64::MAX
                                    };
                                    write_sig!(self, *dst_id, resized);
                                    self.table_modified = true;
                                    if capture_churn {
                                        churn.push((*dst_id, eidx));
                                    }
                                    note_toggle!(*dst_id);
                                    trigger_deps!(*dst_id, eidx, chg);
                                }
                            }
                            n_dc += 1;
                        }
                        CombItem::CompiledContAssign { compiled, .. } => {
                            // P5: X-free evaluations run on u64 words. NO
                            // `continue` — the worklist propagation after this
                            // match must still see the stores' dirtied signals.
                            if self.dispatch_comb_plan(eidx, compiled) {
                                n_dc += 1;
                            } else {
                                {
                                    if self.trace_comb_paths {
                                        self.note_comb_path(eidx, 2);
                                    }
                                    if self.vm_regs.len() < compiled.num_regs as usize {
                                        self.vm_regs
                                            .resize(compiled.num_regs as usize, Value::zero(1));
                                    }
                                    let insns = unsafe {
                                        std::slice::from_raw_parts(
                                            compiled.instructions.as_ptr(),
                                            compiled.instructions.len(),
                                        )
                                    };
                                    // A fallback in an `assign` (an expression the
                                    // compiler declined) re-enters the interpreter:
                                    // `%m`, bare names and `$time` must see THIS
                                    // entry's instance, as the always-block arm below
                                    // arranges. Pure-bytecode entries pay one bool.
                                    let saved = if compiled.has_fallback {
                                        let prev_hint = self.name_resolve_hint.borrow().clone();
                                        let prev_ts = self.timescale_scope_override.take();
                                        let prev_act = self.enter_comb_scope(&entries[eidx]);
                                        let sc = entries[eidx].cold.scope_hint.clone();
                                        self.set_m_block_scope(sc.as_deref());
                                        *self.name_resolve_hint.borrow_mut() = sc.clone();
                                        self.timescale_scope_override = Some(
                                            entries[eidx]
                                                .cold
                                                .rhs_time_scope
                                                .as_deref()
                                                .unwrap_or_default()
                                                .to_owned(),
                                        );
                                        Some((prev_hint, prev_ts, prev_act))
                                    } else {
                                        None
                                    };
                                    self.exec_insns(insns);
                                    if let Some((prev_hint, prev_ts, prev_act)) = saved {
                                        *self.activation_scope.borrow_mut() = prev_act;
                                        *self.name_resolve_hint.borrow_mut() = prev_hint;
                                        self.timescale_scope_override = prev_ts;
                                    }
                                }
                                // Counted in a register and folded into
                                // `prof_settle_dc_count` after the loop, so the
                                // per-evaluation cost is not a read-modify-write
                                // through `self` (which also forces the entry tables'
                                // base pointers to be re-derived on every iteration).
                                n_dc += 1;
                            }
                        }
                        CombItem::ContAssign { .. } | CombItem::AlwaysBlock { .. } => {
                            // Factored AST eval (shared with the BSP settle driver).
                            self.set_m_block_scope(entries[eidx].cold.scope_hint.as_deref());
                            // `name_resolve_hint` is a ratchet every resolution
                            // advances; without a reset here this entry resolves
                            // bare names under whatever scope the PREVIOUS entry
                            // left behind — and the shared-node cache then pins
                            // the wrong binding forever. A TB's hierarchical
                            // `assign dut.deep.rst_in = grst_l` evaluated after a
                            // DUT-internal entry read the DUT's own dead `grst_l`
                            // (the clock sibling worked only because its source
                            // name had no deep twin). Same disease as the
                            // edge-block fix in exec_bytecode.
                            *self.name_resolve_hint.borrow_mut() =
                                entries[eidx].cold.scope_hint.clone();
                            self.eval_ast_comb_entry(&entries[eidx]);
                            if self.proc_depth > 0
                                && matches!(entries[eidx].item, CombItem::AlwaysBlock { .. })
                            {
                                self.note_comb_ran_in_process(eidx, &entries[eidx]);
                            }
                        }
                        CombItem::NetDelay {
                            src,
                            dst_bits,
                            rise,
                        } => self.eval_net_delay(*src, dst_bits, *rise),
                        CombItem::CompiledAlwaysBlock { compiled, .. } => {
                            if self.always_inactive_any
                                && entries[eidx]
                                    .cold
                                    .always_pid
                                    .is_some_and(|p| self.is_always_pid_inactive(p))
                            {
                                continue;
                            }
                            if compiled.has_fallback
                                && (!self.deferred_asserts.is_empty()
                                    || !self.pending_unique_violations.is_empty())
                            {
                                if let Some(pid) = entries[eidx].cold.always_pid {
                                    self.flush_deferred_reports(pid);
                                }
                            }
                            // §20.3.1, §20.3.3: native statements can also fall
                            // back to the interpreter. Only top needs an override
                            // before native dispatch; the VM and two-state hooks
                            // install theirs when reached. Non-native builds do
                            // no time-scope work on the plan's hot path.
                            #[cfg(feature = "jit")]
                            let saved_ts = (compiled.has_fallback
                                && entries[eidx].cold.scope_hint.is_none())
                            .then(|| self.timescale_scope_override.replace(String::new()));
                            // §12.4.2.1, §16.4: a report queued by native code or the
                            // VM belongs to the block's own process.
                            let saved_pid = entries[eidx]
                                .cold
                                .always_pid
                                .map(|p| std::mem::replace(&mut self.current_pid, p));
                            if self.dispatch_comb_plan(eidx, compiled) {
                                n_ab += 1;
                                if self.proc_depth > 0 {
                                    self.note_comb_ran_in_process(eidx, &entries[eidx]);
                                }
                            } else {
                                {
                                    if self.trace_comb_paths {
                                        self.note_comb_path(eidx, 2);
                                        #[cfg(feature = "jit")]
                                        if std::env::var("XEZIM_JIT_BAIL_TRACE").is_ok() {
                                            use std::cell::RefCell;
                                            thread_local! {
                                                static SEEN: RefCell<std::collections::HashSet<usize>> =
                                                    RefCell::new(std::collections::HashSet::new());
                                            }
                                            SEEN.with(|m| {
                                    if m.borrow_mut().insert(eidx) {
                                        eprintln!(
                                            "[JITNORUN] eidx={} slot_none={:?} fns_len={} strikes={:?}",
                                            eidx,
                                            self.comb_jit_fns.get(eidx).map(|f| f.is_none()),
                                            self.comb_jit_fns.len(),
                                            self.comb_jit_strikes.get(eidx)
                                        );
                                    }
                                });
                                        }
                                    }
                                    // Bytecode path: BlockingAssign/NbaAssign insns mark
                                    // dirty automatically; no pre/post value snapshot needed.
                                    if self.vm_regs.len() < compiled.num_regs as usize {
                                        self.vm_regs
                                            .resize(compiled.num_regs as usize, Value::zero(1));
                                    }
                                    let insns = unsafe {
                                        std::slice::from_raw_parts(
                                            compiled.instructions.as_ptr(),
                                            compiled.instructions.len(),
                                        )
                                    };
                                    // …and `%m` in that fallback names the BLOCK's instance.
                                    self.set_m_block_scope(
                                        entries[eidx].cold.scope_hint.as_deref(),
                                    );
                                    // A StmtFallback insn re-enters the AST interpreter,
                                    // which resolves bare names through the hint — without
                                    // it a `foreach (m[i]) m[i] = v;` in a SUBMODULE
                                    // resolved the bare array name, found nothing, and
                                    // dropped every write. Pure-bytecode blocks pre-resolve
                                    // their ids, so this costs them one bool test.
                                    // has_fallback counts statement fallbacks only. Comb blocks
                                    // have no expression fallbacks (only edge blocks enable
                                    // them), so without statement fallbacks this block never
                                    // re-enters the interpreter here.
                                    let saved_hint = if compiled.has_fallback {
                                        let prev = self.name_resolve_hint.borrow().clone();
                                        *self.name_resolve_hint.borrow_mut() = entries[eidx].cold.scope_hint.clone();
                                        Some((prev, self.enter_comb_scope(&entries[eidx])))
                                    } else {
                                        None
                                    };
                                    let saved_vm_ts = compiled.has_fallback.then(|| {
                                        self.timescale_scope_override.replace(
                                            entries[eidx]
                                                .cold
                                                .scope_hint
                                                .clone()
                                                .unwrap_or_default(),
                                        )
                                    });
                                    self.exec_insns(insns);
                                    if let Some(prev) = saved_vm_ts {
                                        self.timescale_scope_override = prev;
                                    }
                                    if let Some((prev, prev_act)) = saved_hint {
                                        *self.name_resolve_hint.borrow_mut() = prev;
                                        *self.activation_scope.borrow_mut() = prev_act;
                                    }
                                    n_ab += 1;
                                    if self.proc_depth > 0 {
                                        self.note_comb_ran_in_process(eidx, &entries[eidx]);
                                    }
                                }
                            }
                            if let Some(p) = saved_pid {
                                self.current_pid = p;
                            }
                            #[cfg(feature = "jit")]
                            if let Some(saved_ts) = saved_ts {
                                self.timescale_scope_override = saved_ts;
                            }
                            if !self.case_ctl.is_empty() {
                                self.case_ctl_update(eidx, &mut dep_edges);
                            }
                        }
                        // The three fused arms are the settle loop's highest-volume
                        // shapes on RTL netlists (c906: 57.8% / 5.8% / 0.02% of all
                        // entry evaluations). They are expanded here rather than
                        // calling `exec_fused_*` so a changed destination triggers
                        // its dependents through `trigger_deps!` directly, skipping
                        // the `mark_dirty_id` -> `dirty_list` -> post-entry rescan
                        // round trip. Same reads, same writes, same trigger set.
                        CombItem::GateRegion { gates } => {
                            // One worklist dispatch executes the whole coact
                            // cluster in topo member order via the SAME per-gate
                            // evaluator; internal links are dropped from the
                            // region's read set at formation, so their writes
                            // trigger nothing spurious.
                            let sdf_any = !self.sdf_delays.is_empty();
                            for op in gates.iter() {
                                let (dst, new_bit) = self.fused_gate_eval(op);
                                if self.fused_bit_commit(dst, new_bit, sdf_any) {
                                    let id = dst.sig_id as usize;
                                    if capture_churn {
                                        churn.push((id, eidx));
                                    }
                                    note_toggle!(id);
                                    trigger_deps!(id, eidx, self.bit_chg_mask(dst.sig_id, dst.bit));
                                }
                            }
                        }
                        CombItem::FusedGate { op } => {
                            let (dst, new_bit) = self.fused_gate_eval(op);
                            let sdf_any = !self.sdf_delays.is_empty();
                            if self.fused_bit_commit(dst, new_bit, sdf_any) {
                                let id = dst.sig_id as usize;
                                if capture_churn {
                                    churn.push((id, eidx));
                                }
                                note_toggle!(id);
                                trigger_deps!(id, eidx, self.bit_chg_mask(dst.sig_id, dst.bit));
                            }
                            n_dc += 1;
                        }
                        // Out of line; a changed bit is recorded like a
                        // two-state store and propagated by the shared
                        // post-entry walk below (keeps this arm small).
                        CombItem::CtlGate { slot } => {
                            if let Some(dst) = self.ctl_gate_exec(*slot, &mut dep_edges, true) {
                                note_toggle!(dst.sig_id as usize);
                            }
                            n_dc += 1;
                        }
                        CombItem::VectorGate { op } => {
                            let (dst, width, val, xz) = self.vector_gate_eval(op);
                            let sdf_any = !self.sdf_delays.is_empty();
                            if self.fused_vector_commit(dst, width, val, xz, sdf_any) {
                                let id = dst.sig_id as usize;
                                if capture_churn {
                                    churn.push((id, eidx));
                                }
                                note_toggle!(id);
                                trigger_deps!(
                                    id,
                                    eidx,
                                    self.span_chg_mask(dst.sig_id, dst.lo, width as u32)
                                );
                            }
                            n_dc += width as u64;
                        }
                        CombItem::ScatterGate { op } => {
                            let (val, xz) = self.scatter_gate_eval(op);
                            let dsts = match op {
                                ScatterGate::Buf { dsts, .. } | ScatterGate::Bin { dsts, .. } => {
                                    dsts
                                }
                            };
                            let sdf_any = !self.sdf_delays.is_empty();
                            if let Some((edge_active, armed_active)) =
                                self.fused_batch_commit_state()
                            {
                                for (lane, &id) in dsts.iter().enumerate() {
                                    let bit =
                                        (((val >> lane) & 1) | (((xz >> lane) & 1) << 1)) as u8;
                                    if self.fused_scalar_commit_planned(
                                        id,
                                        bit,
                                        sdf_any,
                                        edge_active,
                                        armed_active,
                                    ) {
                                        let id = id as usize;
                                        if capture_churn {
                                            churn.push((id, eidx));
                                        }
                                        note_toggle!(id);
                                        trigger_deps!(id, eidx, self.bit_chg_mask(id as u32, 0));
                                    }
                                }
                            } else {
                                for (lane, &id) in dsts.iter().enumerate() {
                                    let bit =
                                        (((val >> lane) & 1) | (((xz >> lane) & 1) << 1)) as u8;
                                    if self.fused_bit_commit(
                                        BitRef { sig_id: id, bit: 0 },
                                        bit,
                                        sdf_any,
                                    ) {
                                        let id = id as usize;
                                        if capture_churn {
                                            churn.push((id, eidx));
                                        }
                                        note_toggle!(id);
                                        trigger_deps!(id, eidx, self.bit_chg_mask(id as u32, 0));
                                    }
                                }
                            }
                            n_dc += dsts.len() as u64;
                        }
                        CombItem::FusedBufFanout { src, dsts, invert } => {
                            let new_bit = self.fused_buf_src_bit(*src, *invert);
                            let sdf_any = !self.sdf_delays.is_empty();
                            // The §28.4 z->x rule can only bite when the (single,
                            // loop-invariant) source bit is z on a non-inverting
                            // group — hoist that test so the common group pays
                            // nothing per destination.
                            let z_check = !*invert && new_bit == 3;
                            for &dst in dsts.iter() {
                                let bit = if z_check {
                                    self.fused_buf_dst_bit(dst, new_bit, *invert)
                                } else {
                                    new_bit
                                };
                                if self.fused_bit_commit(dst, bit, sdf_any) {
                                    let id = dst.sig_id as usize;
                                    if capture_churn {
                                        churn.push((id, eidx));
                                    }
                                    note_toggle!(id);
                                    trigger_deps!(id, eidx, self.bit_chg_mask(dst.sig_id, dst.bit));
                                }
                            }
                            n_dc += dsts.len() as u64;
                        }
                        CombItem::FusedAndFanout {
                            common,
                            branches,
                            invert,
                        } => {
                            let common_code = self.signal_table[common.sig_id as usize]
                                .get_bit_code(common.bit as usize);
                            let sdf_any = !self.sdf_delays.is_empty();
                            for branch in branches.iter() {
                                let bit = self.fused_and_branch_bit(common_code, branch, *invert);
                                if self.fused_bit_commit(branch.dst, bit, sdf_any) {
                                    let id = branch.dst.sig_id as usize;
                                    if capture_churn {
                                        churn.push((id, eidx));
                                    }
                                    note_toggle!(id);
                                    trigger_deps!(
                                        id,
                                        eidx,
                                        self.bit_chg_mask(branch.dst.sig_id, branch.dst.bit)
                                    );
                                }
                            }
                            n_dc += branches.len() as u64;
                        }
                        CombItem::Udp { idx } => {
                            let idx = *idx;
                            self.eval_udp(idx);
                            n_dc += 1;
                        }
                        CombItem::UdpBatch { event_ref, indices } => {
                            self.eval_udp_batch(*event_ref, indices);
                            n_dc += indices.len() as u64;
                        }
                        CombItem::TimingCheck { idx } => {
                            let idx = *idx;
                            self.eval_timing_watch(idx);
                            n_dc += 1;
                        }
                        CombItem::BulkArrayCopy { runs } => {
                            self.exec_bulk_array_copy(runs);
                            n_dc += 1;
                        }
                    }
                }

                // Worklist propagation: any signals newly dirtied by this
                // entry's evaluation trigger their dependents, which are
                // appended to `settle_triggered_list` if not already fired.
                // Topo-ordered entries → most dependents sit at higher tidx
                // and will be reached before the outer iter boundary. A
                // two-state entry's stores come first, each record with its
                // changed bits (`ts_direct_dirty`); every other write claims
                // the whole signal.
                let net_chg =
                    |sig_id: usize, chg: u64, table: &[Value], widths: &[u32], reals: &[bool]| -> u64 {
                        if net_snap.is_empty() {
                            return chg;
                        }
                        let Some((_, old)) = net_snap.iter().find(|(id, _)| *id == sig_id) else {
                            return chg;
                        };
                        let cur = &table[sig_id];
                        if cur == old {
                            return 0;
                        }
                        if widths[sig_id] <= 64
                            && !reals[sig_id]
                            && old.width <= 64
                            && cur.width <= 64
                        {
                            let (ov, ox) = old.raw_bits();
                            let (nv, nx) = cur.raw_bits();
                            let net_mask = (ov ^ nv) | (ox ^ nx);
                            if net_mask != 0 {
                                return chg & net_mask;
                            }
                        }
                        chg
                    };
                let n_recs = self.ts_rec_n;
                if n_recs != 0 {
                    if let Some(sc) = sens.as_mut()
                        && entries[eidx].cold.write_signal_ids.is_empty()
                    {
                        sc.learn_ts_writes(eidx, self.ts_rec0.0, n_recs, &self.ts_recs);
                    }
                    let (sig_id, chg) = self.ts_rec0;
                    let eff = net_chg(
                        sig_id,
                        chg,
                        &self.signal_table,
                        &self.signal_widths,
                        &self.signal_real,
                    );
                    if eff != 0 {
                        if capture_churn {
                            churn.push((sig_id, eidx));
                        }
                        trigger_deps!(sig_id, eidx, eff);
                    }
                    if n_recs > 1 {
                        for ri in 0..self.ts_recs.len() {
                            let (sig_id, chg) = self.ts_recs[ri];
                            let eff = net_chg(
                                sig_id,
                                chg,
                                &self.signal_table,
                                &self.signal_widths,
                                &self.signal_real,
                            );
                            if eff != 0 {
                                if capture_churn {
                                    churn.push((sig_id, eidx));
                                }
                                trigger_deps!(sig_id, eidx, eff);
                            }
                        }
                        self.ts_recs.clear();
                    }
                    self.ts_rec_n = 0;
                }
                let dirty_after = self.dirty_list.len();
                if dirty_after > dirty_before {
                    if let Some(sc) = sens.as_mut()
                        && entries[eidx].cold.write_signal_ids.is_empty()
                    {
                        sc.learn_writes(eidx, &self.dirty_list[dirty_before..dirty_after]);
                    }
                    for di in dirty_before..dirty_after {
                        let sig_id = self.dirty_list[di];
                        // Consume the dirty flag — we're propagating it now.
                        // If the signal gets dirtied again later, it'll be
                        // re-pushed to dirty_list with a fresh flag. A
                        // two-state entry never set the flag (direct
                        // writes), so it skips the clear.
                        if !ts_fast {
                            self.dirty_signals[sig_id] = false;
                        }
                        let mut eff = net_chg(
                            sig_id,
                            u64::MAX,
                            &self.signal_table,
                            &self.signal_widths,
                            &self.signal_real,
                        );
                        // An output kept in `vm_snap` reports the chunks that
                        // differ from before the evaluation, however many
                        // stores moved it. If no bit differs (a store changed
                        // only, say, the signedness), it keeps the mask above.
                        if eff != 0
                            && !ts_fast
                            && let Some(&(_, off)) = vm_snap.iter().find(|(id, _)| *id == sig_id)
                        {
                            let d = Self::snap_chg_mask(
                                self.signal_widths[sig_id],
                                &vm_buf[off as usize..],
                                &self.signal_table[sig_id],
                            );
                            if d != 0 {
                                eff &= d;
                            }
                        }
                        if eff != 0 {
                            if capture_churn {
                                churn.push((sig_id, eidx));
                            }
                            trigger_deps!(sig_id, eidx, eff);
                        }
                    }
                }
                if !defer_mode && !self.dirty_packed_segs.is_empty() {
                    let dirty_segs = std::mem::take(&mut self.dirty_packed_segs);
                    for seg in dirty_segs {
                        if seg < self.packed_seg_dirty.len() {
                            self.packed_seg_dirty[seg] = false;
                        }
                        if let Some(deps) = self.packed_seg_deps.get(seg) {
                            for &dep_u32 in deps {
                                let dep = dep_u32 as usize;
                                if dep == eidx {
                                    continue;
                                }
                                if !triggered[dep] {
                                    triggered[dep] = true;
                                    if dep > eidx {
                                        unsafe {
                                            *inject_bits.get_unchecked_mut(dep >> 6) |=
                                                1u64 << (dep & 63);
                                            *inject_sum.get_unchecked_mut(dep >> 12) |=
                                                1u64 << ((dep >> 6) & 63);
                                        }
                                        if dep < next_inject {
                                            next_inject = dep;
                                        }
                                    } else {
                                        next_list.push(dep);
                                    }
                                }
                            }
                        }
                    }
                    for &dep in self.comb_unresolved_idx.iter() {
                        if dep != eidx && dep < num_entries && !triggered[dep] {
                            triggered[dep] = true;
                            if dep > eidx {
                                unsafe {
                                    *inject_bits.get_unchecked_mut(dep >> 6) |=
                                        1u64 << (dep & 63);
                                    *inject_sum.get_unchecked_mut(dep >> 12) |=
                                        1u64 << ((dep >> 6) & 63);
                                }
                                if dep < next_inject {
                                    next_inject = dep;
                                }
                            } else {
                                next_list.push(dep);
                            }
                        }
                    }
                }
            }

            // Gate lane: the fused gates queued during this pass, in one
            // tight loop. None of them feeds a comb entry, so nothing here
            // can trigger further work in this pass.
            if !gate_queue.is_empty() {
                let slow = self.gate_lane_slow();
                for qi in 0..gate_queue.len() {
                    let g = gate_queue[qi] as usize;
                    gate_queued[g] = false;
                    let (dst, new_bit) = self.fused_gate_eval(&self.gate_ops[g]);
                    let obs = self.gate_obs[g];
                    // XEZIM_SENS_CHECK's extra run: a gate that a mask
                    // skipped must not change its output.
                    let sens_old = if sens_verifying {
                        self.signal_table.get(dst.sig_id as usize).cloned()
                    } else {
                        None
                    };
                    if self.gate_lane_commit(dst, new_bit, obs, slow) {
                        n_writes += 1;
                        if let (Some(old), Some(sc)) = (sens_old, sens.as_mut()) {
                            self.sens_check_gate_fail(
                                sc,
                                &entries,
                                g as u32,
                                dst.sig_id as usize,
                                &old,
                            );
                        }
                    }
                }
                n_evals += gate_queue.len() as u64;
                n_dc += gate_queue.len() as u64;
                if sens_verifying && let Some(sc) = sens.as_mut() {
                    sc.evals += gate_queue.len() as u64;
                }
                gate_queue.clear();
            }
            if let Some(sc) = sens.as_mut() {
                if sens_verifying {
                    sens_verifying = false;
                    self.sens_check_compare(sc, &entries);
                }
                // Converged: run every dependent a mask skipped once more
                // (after a stale value the run is ending: stop checking).
                if sc.fails == 0
                    && !sc.pending.is_empty()
                    && next_list.is_empty()
                    && held_obs.is_empty()
                {
                    sc.queue(
                        lane_on,
                        &mut triggered,
                        &mut next_list,
                        &mut gate_queue,
                        &mut gate_queued,
                    );
                    sens_verifying = true;
                    sens_verify_next = true;
                    self.dirty_list.clear();
                    self.dirty_any = false;
                    cur_list.clear();
                    continue;
                }
            }
            // The rest has converged: the held observers run alone.
            if !held_obs.is_empty() && next_list.is_empty() {
                next_list.append(&mut held_obs);
                obs_pass_next = true;
                self.dirty_list.clear();
                self.dirty_any = false;
                cur_list.clear();
                continue;
            }
            // After one full topo scan: if no entry was evaluated, fixpoint.
            if !evaluated_any {
                converged = true;
                break;
            }
            // Reset dirty bookkeeping for the next scan. (We already consumed
            // the per-signal flags via the propagation loop; clear the list.)
            self.dirty_list.clear();
            self.dirty_any = false;
            // Prepare cur_list for next pass reuse (it'll be swapped in).
            cur_list.clear();
            if next_list.is_empty() && gate_queue.is_empty() {
                converged = true;
                break;
            }
        }

        // An observer still held when the budget ran out stays triggered for
        // the next settle, as an entry left in `next_list` does.
        next_list.append(&mut held_obs);
        self.comb_observer = observer;
        if let Some(sc) = sens.as_mut() {
            // An unconverged settle leaves its skips to the entries it left
            // triggered.
            sc.pending.clear();
            sc.snap.clear();
            sc.verify.clear();
            sc.verify_gates.clear();
            // Evaluations the check added, left out of the counters.
            n_evals = n_evals.saturating_sub(std::mem::take(&mut sc.evals));
        }
        self.sens_check = sens;
        self.entry_evals += n_evals;
        self.prof_settle_dc_count += n_dc;
        self.prof_settle_ab_count += n_ab;
        self.prof_settle_repass_evals += n_repass;
        self.prof_mux_skipped += mux_skipped;
        self.prof_settle_writes += n_writes;
        self.prof_settle_dep_edges += n_dep_edges;
        self.settle_entries_view = (std::ptr::null(), 0);
        self.comb_entries = entries;
        self.comb_dep_offsets = dep_offsets;
        self.comb_dep_entries = dep_entries;
        self.comb_dep_edges = dep_edges;
        self.sig_range_deps = sig_range_deps;
        self.is_clock_tree_signal = tree_sig;
        self.is_clock_tree_entry = tree_entry;
        self.settle_inject_bits = inject_bits;
        self.settle_inject_sum = inject_sum;
        self.settle_triggered = triggered;
        self.settle_triggered_list = next_list;
        self.defer_changed = defer_changed;
        if self.profile_report {
            self.prof_cur.store(
                crate::compiler::prof_sampler::KIND_OTHER,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        self.gate_queue = gate_queue;
        self.gate_queued = gate_queued;
        self.settle_dirty_ids = cur_list;
        self.settle_iters += total_iters;
        // Unconverged = the loop exhausted its budget with entries still
        // queued for the next pass. (The old `self.dirty_any` test here
        // was dead: every pass ends with `dirty_any = false`, so the
        // warning never actually fired even on a hard oscillator.)
        //
        // Diagnosability (§5): a design that hits the cap REPEATEDLY (the
        // customer's does, from t=151,310) used to warn once — the
        // max_settle_iters ratchet swallowed every later hit. Report the
        // first three hits verbosely, then every 1000th with the running
        // count; `finish_diagnostics` prints a final total.
        if total_iters >= limit && !converged && !self.settle_triggered_list.is_empty() {
            self.note_settle_limit(limit, &churn, CHURN_TAIL);
        }
        if total_iters > self.max_settle_iters {
            self.max_settle_iters = total_iters;
        }
        self.leave_private_regs(caller_regs);
        self.fast_quiet_obs = false;
        if has_self_latch && !defer_mode {
            self.self_latch.end_settle();
        }
        self.settling = false;
    }

    /// Count a settle that ran out of its `limit` iterations, and warn for
    /// the first three and every 1000th, naming the signals in `churn` that
    /// were still changing in its last `tail` iterations.
    pub(super) fn note_settle_limit(&mut self, limit: u64, churn: &[(usize, usize)], tail: u64) {
        self.settle_limit_hits += 1;
        self.settle_limit_last_time = self.time;
        if self.settle_limit_hits <= 3 || self.settle_limit_hits % 1000 == 0 {
            eprintln!(
                "[WARN] settle limit hit ({} iters) at time {} — signals may not have converged (hit #{}) . Use --settle-limit to increase.",
                limit, self.time, self.settle_limit_hits
            );
            self.report_settle_churn(churn, tail);
        }
    }

    /// Attribution for the settle-limit warning: name the signals that were
    /// still CHANGING in the final settle iterations — current value, change
    /// count, and (when resolvable) the driving cont-assign / comb block's
    /// file:line and instance scope. Degrades gracefully: entries without a
    /// span print name + value only.
    pub(super) fn report_settle_churn(&self, churn: &[(usize, usize)], tail: u64) {
        if churn.is_empty() {
            return;
        }
        // (signal -> (change count, last writing entry)).
        let mut counts: HashMap<usize, (u64, usize)> = HashMap::default();
        for &(sig, eidx) in churn {
            let e = counts.entry(sig).or_insert((0, eidx));
            e.0 += 1;
            e.1 = eidx;
        }
        let total = counts.len();
        let mut top: Vec<(usize, u64, usize)> =
            counts.into_iter().map(|(s, (c, e))| (s, c, e)).collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(5);
        eprintln!(
            "       Still changing in the last {} iterations ({} of {} signals shown) — likely a zero-delay combinational loop through:",
            tail,
            top.len(),
            total
        );
        for (sig, cnt, eidx) in top {
            let name = self.name_for_id(sig);
            let width = self.signal_widths.get(sig).copied().unwrap_or(1);
            let val = match self.signal_table.get(sig) {
                Some(v) if width > 16 => format!("'h{}", v.to_hex_string()),
                Some(v) => format!("'b{}", v.to_bin()),
                None => "?".to_string(),
            };
            let mut line = format!("         {} = {} — changed {}x", name, val, cnt);
            if let Some(entry) = self.comb_entries.get(eidx) {
                let kind = match &entry.item {
                    CombItem::AlwaysBlock { is_always_comb, .. }
                    | CombItem::CompiledAlwaysBlock { is_always_comb, .. } => {
                        if *is_always_comb {
                            "always_comb block"
                        } else {
                            "always block"
                        }
                    }
                    _ => "cont-assign",
                };
                line.push_str(" — driven by ");
                line.push_str(kind);
                let src_file = self.scope_src_file(entry.cold.scope_hint.as_deref());
                if let Some(loc) = self.span_file_line_in(entry.cold.span, src_file) {
                    line.push_str(" at ");
                    line.push_str(&loc);
                }
                if let Some(scope) = entry.cold.scope_hint.as_deref().filter(|s| !s.is_empty()) {
                    match self.scope_def_module(Some(scope)) {
                        Some(m) if m != self.module.name => {
                            line.push_str(&format!(" ({}, module {})", scope, m));
                        }
                        _ => line.push_str(&format!(" ({})", scope)),
                    }
                }
            }
            eprintln!("{}", line);
        }
    }
}
