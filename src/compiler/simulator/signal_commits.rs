//! Simulator signal commits.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    #[inline(always)]
    pub(super) fn exec_vector_gate(&mut self, op: &VectorGate) {
        let (dst, width, val, xz) = self.vector_gate_eval(op);
        let sdf_any = !self.sdf_delays.is_empty();
        if self.fused_vector_commit(dst, width, val, xz, sdf_any) {
            self.mark_dirty_id(dst.sig_id as usize);
        }
    }

    #[inline(always)]
    pub(super) fn scatter_gate_eval(&self, op: &ScatterGate) -> (u64, u64) {
        match op {
            ScatterGate::Buf {
                src, width, invert, ..
            } => {
                let (v, x) = self.vector_ref_bits(*src, *width);
                let mask = if *width == 64 {
                    u64::MAX
                } else {
                    (1u64 << *width) - 1
                };
                (if *invert { (!v) & !x & mask } else { v }, x)
            }
            ScatterGate::Bin {
                a,
                b,
                width,
                op,
                invert,
                ..
            } => {
                let (av, ax) = self.vector_ref_bits(*a, *width);
                let (bv, bx) = self.vector_ref_bits(*b, *width);
                let mask = if *width == 64 {
                    u64::MAX
                } else {
                    (1u64 << *width) - 1
                };
                let (rv, rx) = match op {
                    GateBin::And => {
                        let one = (av & !ax) & (bv & !bx);
                        let zero = (!av & !ax) | (!bv & !bx);
                        (one & mask, (!(one | zero)) & mask)
                    }
                    GateBin::Or => {
                        let one = (av & !ax) | (bv & !bx);
                        let zero = (!av & !ax) & (!bv & !bx);
                        (one & mask, (!(one | zero)) & mask)
                    }
                    GateBin::Xor => {
                        let unknown = (ax | bx) & mask;
                        ((av ^ bv) & !unknown & mask, unknown)
                    }
                };
                (if *invert { (!rv) & !rx & mask } else { rv }, rx)
            }
        }
    }

    #[inline]
    pub(super) fn exec_scatter_gate(&mut self, op: &ScatterGate) {
        let (val, xz) = self.scatter_gate_eval(op);
        let dsts = match op {
            ScatterGate::Buf { dsts, .. } | ScatterGate::Bin { dsts, .. } => dsts,
        };
        let sdf_any = !self.sdf_delays.is_empty();
        if let Some((edge_active, armed_active)) = self.fused_batch_commit_state() {
            for (lane, &id) in dsts.iter().enumerate() {
                let bit = (((val >> lane) & 1) | (((xz >> lane) & 1) << 1)) as u8;
                if self.fused_scalar_commit_planned(id, bit, sdf_any, edge_active, armed_active) {
                    self.mark_dirty_id(id as usize);
                }
            }
        } else {
            for (lane, &id) in dsts.iter().enumerate() {
                let bit = (((val >> lane) & 1) | (((xz >> lane) & 1) << 1)) as u8;
                if self.fused_bit_commit(BitRef { sig_id: id, bit: 0 }, bit, sdf_any) {
                    self.mark_dirty_id(id as usize);
                }
            }
        }
    }

    #[inline(always)]
    pub(super) fn fused_batch_commit_state(&self) -> Option<(bool, bool)> {
        // Active force/proc-assign overrides no longer deopt this batch: the
        // fast scalar commit both (a) restores a forced destination's forced
        // value via the per-id `forced_signals` guard and (b) bumps the
        // `active_force_signal_epochs` / `force_epoch_gen` counters so
        // expression-backed override refreshes still fire. The common
        // no-override case pays nothing further.
        if self.signal_commit_plan.is_empty()
            || self.value_trace_ids.is_some()
            || self.dump_dirty_active
            || !self.signal_inline_bits.is_empty()
            || (self.event_measure && !self.armed_edge)
        {
            None
        } else {
            Some((
                self.dirty_edge
                    || self.dirty_edge_shadow
                    || self.in_edge_block
                    || self.in_edge_cont
                    || self.event_waiters.has_cond_watchers(),
                self.armed_edge,
            ))
        }
    }

    #[inline(always)]
    pub(super) fn fused_scalar_commit_planned(
        &mut self,
        signal_id: u32,
        new_bit: u8,
        sdf_any: bool,
        edge_active: bool,
        armed_active: bool,
    ) -> bool {
        let id = signal_id as usize;
        if sdf_any && self.sdf_delays.get(id).copied().unwrap_or(0) > 0 && self.time > 0 {
            // §28.16 inertial delay, as for a delayed continuous assignment.
            if self.signal_table[id].get_bit_code(0) != new_bit {
                let mut value = self.signal_table[id].clone();
                value.set_scalar_code(new_bit);
                if !self.delayed_update_pending_is(id, &value) {
                    self.schedule_delayed(id, value);
                }
            } else {
                self.cancel_delayed(id);
            }
            return false;
        }
        if !self.signal_table[id].set_scalar_code(new_bit) {
            return false;
        }
        // §10.6.2: a forced net keeps its forced value against its gate
        // driver. Per-destination, checked only on a change off the common
        // path; the is_empty() short-circuit avoids hashing when no force is
        // active. Restoring and returning false mirrors `fused_bit_commit`.
        if !self.forced_signals.is_empty()
            && let Some(fv) = self.forced_signals.get(&id)
        {
            let code = fv.get_bit_code(0);
            self.signal_table[id].set_scalar_code(code);
            return false;
        }
        self.table_modified = true;
        // Generation bump for expression-backed force/assign refreshes, mirroring
        // `after_signal_write_observed` (§10.6.1/§10.6.2 re-evaluation on driver
        // change). Only a committed write reaches here; the forced guard above
        // returned before this. is_empty() short-circuits in the common case.
        if (!self.active_force_exprs.is_empty() || !self.proc_assign_exprs.is_empty())
            && id < self.active_force_signal_epochs.len()
        {
            self.active_force_signal_epochs[id] =
                self.active_force_signal_epochs[id].wrapping_add(1);
            self.force_epoch_gen = self.force_epoch_gen.wrapping_add(1);
        }
        let plan = self.signal_commit_plan.get(id).copied().unwrap_or(3);
        if armed_active && plan & 2 != 0 {
            self.note_armed_write_masked(id, 1);
        }
        if edge_active && plan & 1 != 0 {
            self.note_edge_write(id);
        }
        true
    }

    /// Commit one 4-state bit to a fused-gate destination. Shared by every
    /// fused evaluator (single gate, buffer fanout, AND fanout) and by the
    /// settle loop, which needs the *outcome* of the write so it can trigger
    /// the destination's dependents inline instead of routing them through
    /// `dirty_list`. Returns true when `signal_table` actually changed; an
    /// SDF-delayed destination reschedules and reports false (the change
    /// lands later, via the delay queue's own dirty marking).
    ///
    /// `sdf_any` is `!self.sdf_delays.is_empty()`, hoisted by the caller out
    /// of its per-destination loop — SDF annotation cannot change while a
    /// fanout group is being written.
    #[inline(always)]
    /// Gate-lane commit for a ≤64-bit destination (always inline storage):
    /// direct plane update, and only the write notes the destination needs
    /// (`obs` bits from `build_gate_lane`). Falls back to the generic commit
    /// when any global observer is active.

    /// Whether a gate-lane commit must take the full `fused_bit_commit`
    /// path because a global observer is active. Nothing a lane commit does
    /// changes any of these, so the lane tests it once per drain.
    pub(super) fn gate_lane_slow(&self) -> bool {
        self.value_trace_ids.is_some()
            || self.dump_dirty_active
            || !self.signal_inline_bits.is_empty()
            || (self.event_measure && !self.armed_edge)
            || !self.sdf_delays.is_empty()
            || !self.signal_commit_plan.is_empty()
    }

    /// `obs`: bit 0 armed input, bit 1 edge signal, bit 2 destination wider
    /// than 64 bits (`build_gate_lane`); `slow` is `gate_lane_slow()`.
    pub(super) fn gate_lane_commit(
        &mut self,
        dst: BitRef,
        new_bit: u8,
        obs: u8,
        slow: bool,
    ) -> bool {
        let id = dst.sig_id as usize;
        if slow || obs & 4 != 0 {
            let sdf_any = !self.sdf_delays.is_empty();
            return self.fused_bit_commit(dst, new_bit, sdf_any);
        }
        let entry = &mut self.signal_table[id];
        let (v, x) = entry.raw_bits_fast();
        let bit = dst.bit as usize;
        let m = 1u64 << bit;
        let cur = ((((x >> bit) & 1) << 1) | ((v >> bit) & 1)) as u8;
        if cur == new_bit {
            return false;
        }
        // §10.6.2: a forced net keeps its forced value against its gate
        // driver. Route the forced destination through `fused_bit_commit`, which
        // restores the forced bit and drops the write. Checked only on a change;
        // the is_empty() short-circuit avoids hashing when no force is active.
        // Forcing the source of a 1-bit `assign`, `buf` or output port connection
        // wakes this lane, so the write could land on a forced net; the full commit
        // restores the forced bit and respects any SDF delay.
        if !self.forced_signals.is_empty() && self.forced_signals.contains_key(&id) {
            let sdf_any = !self.sdf_delays.is_empty();
            return self.fused_bit_commit(dst, new_bit, sdf_any);
        }
        let nv = if new_bit & 1 != 0 { v | m } else { v & !m };
        let nx = if new_bit & 2 != 0 { x | m } else { x & !m };
        if !entry.set_inline_bits(nv, nx) {
            let sdf_any = !self.sdf_delays.is_empty();
            return self.fused_bit_commit(dst, new_bit, sdf_any);
        }
        self.table_modified = true;
        // Generation bump for expression-backed override refreshes (§10.6.x),
        // mirroring `after_signal_write_observed`. Only this inline lane reaches
        // here; forced destinations were routed to `fused_bit_commit` above.
        if (!self.active_force_exprs.is_empty() || !self.proc_assign_exprs.is_empty())
            && id < self.active_force_signal_epochs.len()
        {
            self.active_force_signal_epochs[id] =
                self.active_force_signal_epochs[id].wrapping_add(1);
            self.force_epoch_gen = self.force_epoch_gen.wrapping_add(1);
        }
        if obs & 1 != 0 {
            self.note_armed_write_masked(id, m);
        }
        if obs & 2 != 0 {
            self.note_edge_write(id);
        }
        true
    }

    pub(super) fn fused_bit_commit(&mut self, dst: BitRef, new_bit: u8, sdf_any: bool) -> bool {
        let id = dst.sig_id as usize;
        // Late (runtime $sdf_annotate or vpi_put_delays) delay on a fused
        // destination: the bit joins the net's pending update instead of
        // being written now. Build-time (CLI --sdf) annotation never fuses a
        // delayed destination, so on that path sdf_delays is either empty
        // (no SDF at all — the hoisted bool) or zero for every fused dst (one
        // Vec index).
        if sdf_any && self.sdf_delays.get(id).copied().unwrap_or(0) > 0 && self.time > 0 {
            let mut bit = Value::new(1);
            bit.set_bit_code(0, new_bit);
            self.schedule_delayed_bits(id, dst.bit, 1, &bit, 0, None, None, false);
            return false;
        }
        if self.signal_table[id].set_bit_code(dst.bit as usize, new_bit) {
            // §10.6.2: a forced net keeps its forced value against its gate
            // driver. Checked only on a change, off the common path.
            if !self.forced_signals.is_empty() {
                if let Some(fv) = self.forced_signals.get(&id) {
                    let code = fv.get_bit_code(dst.bit as usize);
                    self.signal_table[id].set_bit_code(dst.bit as usize, code);
                    return false;
                }
            }
            self.sync_mirror(id);
            self.table_modified = true;
            // sync_mirror just refreshed the mirror — skip the repack
            // `after_signal_write` would redo (367M commits/run on c906).
            self.after_signal_write_premirrored_masked(id, self.bit_chg_mask(dst.sig_id, dst.bit));
            true
        } else {
            false
        }
    }

    /// Source bit of a fused buffer fanout, with the group's inversion applied.
    #[inline(always)]
    pub(super) fn fused_buf_src_bit(&self, src: BitRef, invert: bool) -> u8 {
        let source = self.signal_table[src.sig_id as usize].get_bit_code(src.bit as usize);
        if invert {
            match source {
                0 => 1,
                1 => 0,
                _ => 2,
            }
        } else {
            source
        }
    }

    /// §28.4 vs §10.3 — decided per destination: a fanout group can mix
    /// a gate-driven net with a plain assign's target.
    #[inline(always)]
    pub(super) fn fused_buf_dst_bit(&self, dst: BitRef, new_bit: u8, invert: bool) -> u8 {
        if !invert
            && new_bit == 3
            && self
                .signal_gate_driven
                .get(dst.sig_id as usize)
                .copied()
                .unwrap_or(false)
        {
            2
        } else {
            new_bit
        }
    }

    /// Execute a group of fused 1-bit buffers that share one source bit.
    #[inline]
    pub(super) fn exec_fused_buf_fanout(&mut self, src: BitRef, dsts: &[BitRef], invert: bool) {
        let new_bit = self.fused_buf_src_bit(src, invert);
        let sdf_any = !self.sdf_delays.is_empty();
        for &dst in dsts {
            let bit = self.fused_buf_dst_bit(dst, new_bit, invert);
            if self.fused_bit_commit(dst, bit, sdf_any) {
                self.mark_dirty_id(dst.sig_id as usize);
            }
        }
    }

    /// Result bit of one branch of a fused AND/NAND fanout.
    #[inline(always)]
    pub(super) fn fused_and_branch_bit(
        &self,
        common_code: u8,
        branch: &FusedAndBranch,
        invert: bool,
    ) -> u8 {
        // A known zero masks every private input in this fanout.
        if common_code == 0 {
            return u8::from(invert);
        }
        let other =
            self.signal_table[branch.other.sig_id as usize].get_bit_code(branch.other.bit as usize);
        let and = if other == 0 {
            0
        } else if common_code == 1 && other == 1 {
            1
        } else {
            2
        };
        if invert {
            match and {
                0 => 1,
                1 => 0,
                _ => 2,
            }
        } else {
            and
        }
    }

    /// Execute fused one-bit AND/NAND gates that share one operand.
    #[inline]
    pub(super) fn exec_fused_and_fanout(
        &mut self,
        common: BitRef,
        branches: &[FusedAndBranch],
        invert: bool,
    ) {
        let common_code =
            self.signal_table[common.sig_id as usize].get_bit_code(common.bit as usize);
        let sdf_any = !self.sdf_delays.is_empty();
        for branch in branches {
            let new_bit = self.fused_and_branch_bit(common_code, branch, invert);
            if self.fused_bit_commit(branch.dst, new_bit, sdf_any) {
                self.mark_dirty_id(branch.dst.sig_id as usize);
            }
        }
    }

    /// Read-only half of `exec_fused_gate`: fetch the operand bits and compute
    /// the 4-state result. Split out so the settle loop can decide what to do
    /// with a successful write (trigger dependents inline) without duplicating
    /// the gate algebra.
    #[inline(always)]
    pub(super) fn fused_gate_eval(&self, op: &FusedGate) -> (BitRef, u8) {
        #[inline(always)]
        fn and4(a: u8, b: u8) -> u8 {
            if a == 0 || b == 0 {
                0
            } else if a == 1 && b == 1 {
                1
            } else {
                2
            }
        }
        #[inline(always)]
        fn or4(a: u8, b: u8) -> u8 {
            if a == 1 || b == 1 {
                1
            } else if a == 0 && b == 0 {
                0
            } else {
                2
            }
        }
        #[inline(always)]
        fn xor4(a: u8, b: u8) -> u8 {
            match (a, b) {
                (0, 0) | (1, 1) => 0,
                (0, 1) | (1, 0) => 1,
                _ => 2,
            }
        }
        #[inline(always)]
        fn not4(a: u8) -> u8 {
            match a {
                0 => 1,
                1 => 0,
                _ => 2,
            }
        }
        let (dst, new_bit) = match op {
            FusedGate::Buf1 { dst, src, invert } => {
                let s = self.signal_table[src.sig_id as usize].get_bit_code(src.bit as usize);
                // §28.4 `buf` primitive: a z input drives x. §10.3 continuous
                // assign: the value passes through, z included. The two rules
                // only ever DIFFER when the source bit is z, so test that
                // first — `signal_gate_driven` is one bool per signal (35M on
                // c906) and probing it on every buffer evaluation was a
                // guaranteed miss for a decision that is almost always "no
                // change". Same result for all four (invert, gate_driven,
                // s) combinations.
                let v = if *invert {
                    not4(s)
                } else if s == 3
                    && self
                        .signal_gate_driven
                        .get(dst.sig_id as usize)
                        .copied()
                        .unwrap_or(false)
                {
                    2
                } else {
                    s
                };
                (dst, v)
            }
            FusedGate::Bin2 {
                dst,
                a,
                b,
                op: gop,
                invert,
            } => {
                let va = self.signal_table[a.sig_id as usize].get_bit_code(a.bit as usize);
                let vb = self.signal_table[b.sig_id as usize].get_bit_code(b.bit as usize);
                let r = match gop {
                    GateBin::And => and4(va, vb),
                    GateBin::Or => or4(va, vb),
                    GateBin::Xor => xor4(va, vb),
                };
                (dst, if *invert { not4(r) } else { r })
            }
            FusedGate::Mux2 { dst, s, t, e } => {
                let vs = self.signal_table[s.sig_id as usize].get_bit_code(s.bit as usize);
                // Select on the two-state control path while preserving the
                // complete four-state code of the chosen data bit.
                let read =
                    |r: &BitRef| self.signal_table[r.sig_id as usize].get_bit_code(r.bit as usize);
                let v = if vs < 2 {
                    read(if vs == 1 { t } else { e })
                } else {
                    let vt = read(t);
                    let ve = read(e);
                    if vt == ve && vt < 2 { vt } else { 2 }
                };
                (dst, v)
            }
            FusedGate::UdpLut3 {
                dst,
                inputs,
                input_count,
                table,
            } => {
                let mut lut_idx = 0usize;
                let mut place = 1usize;
                for input in inputs.iter().take(*input_count as usize) {
                    let code =
                        self.signal_table[input.sig_id as usize].get_bit_code(input.bit as usize);
                    lut_idx += usize::from(code.min(2)) * place;
                    place *= 3;
                }
                (dst, ((table >> (lut_idx * 2)) & 3) as u8)
            }
            FusedGate::UdpCombLut {
                dst,
                inputs,
                table,
            } => {
                let mut lut_idx = 0usize;
                let mut place = 1usize;
                for input in inputs.iter() {
                    let code =
                        self.signal_table[input.sig_id as usize].get_bit_code(input.bit as usize);
                    lut_idx += usize::from(code.min(2)) * place;
                    place *= 3;
                }
                (dst, table[lut_idx])
            }
        };
        (*dst, new_bit)
    }

    /// Execute a fused 1-bit gate. Reads operand bits from signal_table,
    /// computes 4-state result, writes single bit back if changed.
    #[inline(always)]
    pub(super) fn exec_fused_gate(&mut self, op: &FusedGate) {
        let (dst, new_bit) = self.fused_gate_eval(op);
        let sdf_any = !self.sdf_delays.is_empty();
        if self.fused_bit_commit(dst, new_bit, sdf_any) {
            self.mark_dirty_id(dst.sig_id as usize);
        }
    }

    /// Batch-sync signal_table → signals HashMap.
    /// Called lazily before any code that reads from the HashMap.
    pub(super) fn sync_table_to_hashmap(&mut self) {
        if !self.table_modified {
            return;
        }
        for (id, name) in self.id_to_name.iter() {
            // Dynamic arrays and queues keep their first backing cells in
            // `signal_table` and elements past those in `self.signals`'s
            // element run. Mirroring the backing cells into `self.signals`
            // shifts the run's start down to 0 and disables `queue_shift_fast`
            // (#1647).
            if let Some((base, _)) = split_elem_key(name)
                && self.module.dynamic_arrays.contains(base)
            {
                continue;
            }
            if let Some(v) = self.signal_table.get(id) {
                self.signals.insert(name.to_string(), v.clone());
            }
        }
        // Elements of virtual-name arrays (see `NameMap`) were registered
        // names too; mirror them the same way.
        let mut elems: Vec<(String, usize)> = Vec::new();
        for (base, first, lo, hi) in self.signal_name_to_id.virtual_arrays() {
            if self.module.dynamic_arrays.contains(base.as_ref()) {
                continue;
            }
            for idx in lo..=hi {
                elems.push((format!("{}[{}]", base, idx), first + (idx - lo) as usize));
            }
        }
        for (name, id) in elems {
            if let Some(v) = self.signal_table.get(id) {
                self.sig_insert(name, v.clone());
            }
        }
        self.table_modified = false;
    }

    /// Mark a signal as dirty by name (for settle_combinatorial)
    #[inline]
    pub(super) fn mark_dirty(&mut self, name: &str) {
        if let Some(&id) = self.signal_name_to_id.get(name) {
            let has_comb_deps = id + 1 >= self.comb_dep_offsets.len()
                || self.comb_dep_offsets[id] != self.comb_dep_offsets[id + 1]
                || self.has_sig_range_dep(id);
            if has_comb_deps {
                if self.ts_direct_writes {
                    self.ts_direct_dirty(id, u64::MAX);
                } else if !self.dirty_signals[id] {
                    self.dirty_signals[id] = true;
                    self.dirty_list.push(id);
                }
                if !self.ts_direct_writes {
                    self.dirty_any = true;
                }
            }
        }
    }

    /// Dirty-driven edge detect: record a write to signal `id` so check_edges
    /// can later scan only changed edge-sensitive positions. No-op (one bool
    /// load) unless XEZIM_DIRTY_EDGE / _SHADOW is active.
    pub(super) fn rebuild_signal_commit_plans(&mut self) {
        self.signal_commit_plan.clear();
        if std::env::var("XEZIM_COMMIT_PLAN").ok().as_deref() != Some("1") {
            return;
        }
        self.signal_commit_plan.resize(self.signal_table.len(), 0);
        for id in 0..self.signal_commit_plan.len() {
            if self.waiter_signal_hooked(id) {
                self.signal_commit_plan[id] |= 1;
            }
            if self.armed_input_set(id) {
                self.signal_commit_plan[id] |= 2;
            }
        }
    }

    /// Record a blocking write to edge position `p` made while an edge
    /// block or an edge continuation ran (§9.2 rescan), with its writer.
    #[inline(always)]
    pub(super) fn note_edge_exec_write(&mut self, p: usize) {
        if !self.edge_exec_seen[p] {
            self.edge_exec_seen[p] = true;
            self.edge_exec_wrote.push(p);
            let pid = if self.edge_exec_no_writer {
                EDGE_EXEC_WRITER_MANY
            } else {
                self.current_pid
            };
            if let Some(w) = self.edge_exec_writer.get_mut(p) {
                *w = pid;
            }
        } else if let Some(w) = self.edge_exec_writer.get_mut(p) {
            if self.edge_exec_no_writer || *w != self.current_pid {
                *w = EDGE_EXEC_WRITER_MANY;
            }
        }
    }

    #[inline(always)]
    pub(super) fn note_edge_write(&mut self, id: usize) {
        // Parked-waiter index — see the write_sig! twin. The in-place write
        // paths end here without the old value, so every write is noted.
        self.event_waiters.check_and_note_write(id);
        // §9.2 re-trigger recording (always on) — see the write_sig! twin.
        if self.in_edge_block || self.in_edge_cont {
            if let Some(&p) = self.sig_to_edge_pos.get(id) {
                if p >= 0 {
                    self.note_edge_exec_write(p as usize);
                }
            }
        }
        if !self.dirty_edge && !self.dirty_edge_shadow {
            return;
        }
        if let Some(&p) = self.sig_to_edge_pos.get(id) {
            if p >= 0 {
                let p = p as usize;
                if !self.edge_pos_seen[p] {
                    self.edge_pos_seen[p] = true;
                    self.changed_edge_pos.push(p);
                }
            }
        }
    }

    #[inline(always)]
    pub(super) fn armed_input_set(&self, id: usize) -> bool {
        match self.armed_input_bitmap.get(id >> 6) {
            Some(w) => (w >> (id & 63)) & 1 != 0,
            None => false,
        }
    }

    #[inline(always)]
    pub(super) fn note_armed_write(&mut self, id: usize) {
        self.note_armed_write_masked(id, u64::MAX);
    }

    #[inline(always)]
    fn note_armed_write_masked(&mut self, id: usize, changed: u64) {
        if self.arm_census.is_some()
            && self.armed_edge
            && self.armed_input_set(id)
            && let Some(c) = &mut self.arm_census
        {
            let (lo, hi, _) = self.armed_input_ranges[id];
            if c.len() <= id {
                c.resize(id + 1, (0, 0));
            }
            c[id].0 += 1;
            c[id].1 += (hi - lo) as u64;
        }
        arm_edge_readers!(self, id, changed);
    }

    #[inline]
    pub(super) fn arm_masked_edge_readers(
        armed: &mut [u8],
        blocks: &[u32],
        masks: &[u64],
        changed: u64,
    ) {
        debug_assert_eq!(blocks.len(), masks.len());
        for (&block, &mask) in blocks.iter().zip(masks) {
            if mask & changed != 0 {
                armed[block as usize] |= EDGE_ARMED;
            }
        }
    }

    /// Change mask in the same bit/chunk coordinates as `sig_span_mask`.
    /// Both planes contribute, so a transition such as 0 -> X or X -> Z
    /// arms a reader even if one of the two planes is unchanged.
    #[inline(always)]
    pub(super) fn edge_input_delta(old: &Value, new: &Value) -> u64 {
        if old.width != new.width
            || old.is_real
            || new.is_real
            || old.is_signed != new.is_signed
            || old.is_fill
            || new.is_fill
        {
            return u64::MAX;
        }
        if old.width <= 64
            && let (Some((ov, ox)), Some((nv, nx))) = (old.inline_planes(), new.inline_planes())
        {
            let changed = (ov ^ nv) | (ox ^ nx);
            return if changed == 0 { u64::MAX } else { changed };
        }
        Self::wide_edge_input_delta(old, new)
    }

    fn wide_edge_input_delta(old: &Value, new: &Value) -> u64 {
        if !(65..=128).contains(&old.width) {
            return u64::MAX;
        }
        let (ov, ox) = old.bits128();
        let (nv, nx) = new.bits128();
        let changed = (ov ^ nv) | (ox ^ nx);
        if changed == 0 {
            return u64::MAX;
        }
        let lo = changed.trailing_zeros();
        let hi = 127 - changed.leading_zeros();
        super::bytecode::sig_span_mask(old.width, lo, hi - lo + 1)
    }

    /// Canonical post-write hook for in-place `signal_table[id]` mutations.
    /// It intentionally leaves `signal_has_xz` stale-conservative; tightening
    /// that hint can enable JIT paths that do not yet support every X/Z case.
    /// `--warn-x`: a write is putting an x bit into `id` that was not x
    /// before. Reports once per signal, with the instance/module it lives in
    /// and every driver that can write it.
    ///
    /// X after time 0 is the classic gate-level/RTL-integration failure —
    /// an unconnected port, a register never reset, a bus with no active
    /// driver — and a waveform only shows WHERE it surfaced, not what drove
    /// it there. Reporting the driver list at the moment the bit turns x
    /// points straight at the cause.
    /// Record a fresh x on `id` from raw (val, xz) bit pairs. Takes `&self`
    /// and records through `RefCell`s, so it can be called from the comb-settle
    /// fast paths (which write `signal_table` directly and never reach
    /// `write_sig!`) and from the `&self` isolated evaluators.
    #[inline]
    pub(super) fn warn_x_note_bits(&self, id: usize, ov: u64, ox: u64, nv: u64, nx: u64) {
        let _ = ov;
        // x is (nx & !nv). Only a VALID 0/1 bit (old xz clear) going x is
        // reported — see the write_sig! macro's twin check.
        let fresh = (nx & !nv) & !ox;
        if fresh == 0 {
            return;
        }
        if !self.warn_x_seen.borrow_mut().insert(id) {
            return;
        }
        let w = self.signal_widths.get(id).copied().unwrap_or(64).max(1);
        let mut v = Value::zero(w);
        // Only the low 64 bits are available here; the report caps its own
        // rendering at 64 bits anyway.
        let _ = v.set_inline_bits(nv, nx);
        self.warn_x_pending
            .borrow_mut()
            .push((id, self.time, v, self.current_pid, None));
    }

    /// Record a fresh x on a value stored by NAME rather than by signal id —
    /// an associative-array element, and anything else kept in the untyped
    /// `signals` map. Those never pass through `write_sig!` or the raw-bit
    /// fast paths, so without this an x landing in `aa["k"]` went unreported
    /// while the very same x in a queue element (which does have an id) was
    /// reported — an inconsistency more confusing than silence.
    pub(super) fn warn_x_note_named(&self, name: &str, old: Option<&Value>, new: &Value) {
        // Fresh only when the bit previously held a VALID 0/1: a value born x
        // (no prior element, or an x/z bit) is not a corruption to report.
        let has_new_x = (0..new.width as usize).any(|b| {
            new.get_bit(b) == LogicBit::X
                && old.is_some_and(|o| {
                    b < o.width as usize && matches!(o.get_bit(b), LogicBit::Zero | LogicBit::One)
                })
        });
        if !has_new_x {
            return;
        }
        if !self.warn_x_seen_named.borrow_mut().insert(name.to_string()) {
            return;
        }
        self.warn_x_pending.borrow_mut().push((
            usize::MAX,
            self.time,
            new.clone(),
            self.current_pid,
            Some(name.to_string()),
        ));
    }

    pub fn drain_warn_x(&mut self) {
        if !self.warn_x {
            return;
        }
        let pending: Vec<(usize, u64, Value, usize, Option<String>)> =
            std::mem::take(&mut *self.warn_x_pending.borrow_mut());
        for (id, t, val, pid, named) in pending {
            self.report_x_one(id, t, &val, pid, named);
        }
    }

    pub(super) fn report_x_one(
        &mut self,
        id: usize,
        when: u64,
        new_val: &Value,
        pid: usize,
        named: Option<String>,
    ) {
        if named.is_none() && id >= self.signal_table.len() {
            return;
        }
        let lim = warn_x_limit();
        if lim != 0 && self.warn_x_count >= lim {
            return;
        }
        let w = new_val.width.max(1) as usize;
        let mut fresh_x: Vec<usize> = Vec::new();
        for b in 0..w {
            if new_val.get_bit(b) == LogicBit::X {
                fresh_x.push(b);
            }
        }
        if fresh_x.is_empty() {
            return;
        }
        self.warn_x_count += 1;

        let name = match &named {
            Some(n) => n.clone(),
            None => self.name_for_id(id).to_string(),
        };
        // `aa[key]` / `q[3]`: the instance path is what precedes the element
        // name, so strip the subscript before splitting off the scope.
        let name_for_scope = name
            .split_once('[')
            .map(|(base, _)| base.to_string())
            .unwrap_or_else(|| name.clone());
        // `a.b.c.sig` -> instance path `a.b.c`; empty for a top-level signal.
        let inst = name_for_scope.rsplit_once('.').map(|(p, _)| p.to_string());
        let module = self
            .scope_def_module(inst.as_deref())
            .unwrap_or_else(|| self.module.name.clone());
        let where_ = match &inst {
            Some(p) if !p.is_empty() => format!("instance {} (module {})", p, module),
            _ => format!("module {}", module),
        };

        let bits = if fresh_x.len() == w {
            "all bits".to_string()
        } else if fresh_x.len() == 1 {
            format!("bit {}", fresh_x[0])
        } else {
            let hi = fresh_x.iter().copied().max().unwrap_or(0);
            let lo = fresh_x.iter().copied().min().unwrap_or(0);
            if fresh_x.len() == hi - lo + 1 {
                format!("bits [{}:{}]", hi, lo)
            } else {
                format!("{} bits, highest {}", fresh_x.len(), hi)
            }
        };

        eprintln!(
            "[xezim][warning] X on '{}' at time {} — {} x ({})",
            name,
            when,
            bits,
            self.warn_x_bin(new_val, w)
        );
        eprintln!("                 in {}", where_);
        let drivers = if named.is_some() {
            Vec::new()
        } else {
            self.warn_x_driver_lines(id)
        };
        if drivers.is_empty() {
            // No continuous/comb/edge driver. Either a procedural process wrote
            // it — `process_origin` knows which, and that is the useful answer —
            // or nothing drives it at all, which is its own diagnosis.
            let by_proc = self.process_origin.get(&pid).map(|&(span, kind)| {
                let loc = self
                    .span_file_line_in(span, self.stall_pid_src_file(pid))
                    .map(|l| format!(" at {}", l))
                    .unwrap_or_default();
                format!("{}{}", kind, loc)
            });
            match by_proc {
                Some(d) => {
                    eprintln!("                 written by:");
                    eprintln!("                   - {} (procedural)", d);
                }
                None => eprintln!(
                    "                 drivers: NONE FOUND — nothing drives this signal, so it \
                     reads x; check for an unconnected port or a missing assignment"
                ),
            }
        } else {
            eprintln!("                 driven by:");
            for d in drivers {
                eprintln!("                   - {}", d);
            }
        }
        if lim != 0 && self.warn_x_count == lim {
            eprintln!(
                "[xezim][warning] --warn-x limit of {} reached; further X reports suppressed \
                 (raise with --warn-x-limit N, 0 = unlimited)",
                lim
            );
        }
    }

    /// Per-bit rendering, capped so a 4096-bit bus does not fill the terminal.
    pub(super) fn warn_x_bin(&self, v: &Value, w: usize) -> String {
        let shown = w.min(64);
        let mut out = String::with_capacity(shown + 8);
        if shown < w {
            out.push_str("low 64 bits: ");
        }
        for b in (0..shown).rev() {
            out.push(match v.get_bit(b) {
                LogicBit::Zero => '0',
                LogicBit::One => '1',
                LogicBit::X => 'x',
                LogicBit::Z => 'z',
            });
        }
        out
    }

    /// One line per thing that can write `id`. Built once, from the comb
    /// entries (continuous assigns, always_comb, fused gates) and the edge
    /// blocks (always_ff / always @(posedge …)).
    pub(super) fn warn_x_driver_lines(&mut self, id: usize) -> Vec<String> {
        if self.warn_x_drivers.is_none() {
            let mut map: HashMap<usize, Vec<String>> = HashMap::default();
            for e in self.comb_entries.iter() {
                let kind = match &e.item {
                    CombItem::ContAssign { .. }
                    | CombItem::CompiledContAssign { .. }
                    | CombItem::NetDelay { .. } => "continuous assign",
                    CombItem::AlwaysBlock { is_always_comb, .. }
                    | CombItem::CompiledAlwaysBlock { is_always_comb, .. } => {
                        if *is_always_comb {
                            "always_comb"
                        } else {
                            "always @(*)"
                        }
                    }
                    CombItem::FusedGate { .. }
                    | CombItem::CtlGate { .. }
                    | CombItem::FusedBufFanout { .. }
                    | CombItem::FusedAndFanout { .. }
                    | CombItem::GateRegion { .. }
                    | CombItem::VectorGate { .. }
                    | CombItem::ScatterGate { .. } => "gate primitive",
                    CombItem::Udp { .. } | CombItem::UdpBatch { .. } => "UDP",
                    CombItem::TimingCheck { .. } => "timing check",
                    CombItem::DirectCopy { .. }
                    | CombItem::FastDirectCopy { .. }
                    | CombItem::FastDirectFanout { .. }
                    | CombItem::BulkArrayCopy { .. } => "continuous assign (copy)",
                    CombItem::Noop => continue,
                };
                let src_file = e
                    .cold
                    .scope_hint
                    .as_deref()
                    .and_then(|sc| self.scope_def_module(Some(sc)))
                    .and_then(|m| self.module.src_file_of_module.get(&m).copied());
                let at = self
                    .span_file_line_in(e.cold.span, src_file)
                    .map(|l| format!(" at {}", l))
                    .unwrap_or_default();
                let scope = match e.cold.scope_hint.as_deref() {
                    Some(sc) if !sc.is_empty() => format!(" [in {}]", sc),
                    _ => String::new(),
                };
                let line = format!("{}{}{}", kind, at, scope);
                for &wid in e.cold.write_signal_ids.iter() {
                    map.entry(wid as usize).or_default().push(line.clone());
                }
            }
            // Edge blocks keep no resolved write set, so derive one.
            let blocks = Arc::clone(&self.edge_blocks);
            for b in blocks.iter() {
                let mut reads: HashSet<String> = HashSet::default();
                let mut writes: HashSet<String> = HashSet::default();
                Self::collect_stmt_reads(&b.stmt, &self.module, &mut reads, &mut writes);
                let kind = match b.kind {
                    AlwaysKind::AlwaysFf => "always_ff",
                    AlwaysKind::AlwaysLatch => "always_latch",
                    AlwaysKind::AlwaysComb => "always_comb",
                    AlwaysKind::Always => "always @(edge)",
                };
                let src_file = (!b.scope.is_empty())
                    .then(|| self.scope_def_module(Some(b.scope.as_str())))
                    .flatten()
                    .and_then(|m| self.module.src_file_of_module.get(&m).copied());
                let at = self
                    .span_file_line_in(b.stmt.span, src_file)
                    .map(|l| format!(" at {}", l))
                    .unwrap_or_default();
                let scope = if b.scope.is_empty() {
                    String::new()
                } else {
                    format!(" [in {}]", b.scope)
                };
                let line = format!("{}{}{}", kind, at, scope);
                for wname in writes.iter() {
                    let mut ids: Vec<usize> = Vec::new();
                    if let Some(&i) = self.signal_name_to_id.get(wname.as_str()) {
                        ids.push(i);
                    }
                    if !b.scope.is_empty() {
                        if let Some(&i) = self
                            .signal_name_to_id
                            .get(format!("{}.{}", b.scope, wname).as_str())
                        {
                            ids.push(i);
                        }
                    }
                    for i in ids {
                        map.entry(i).or_default().push(line.clone());
                    }
                }
            }
            // Procedural blocks. Without these a signal a testbench drives
            // from an `initial` was reported as having NO driver, which reads
            // as "unconnected port" — the opposite of the truth.
            let procs: Vec<(&'static str, Statement, String)> = self
                .module
                .initial_blocks
                .iter()
                .map(|ib| ("initial block", ib.stmt.clone(), ib.scope.clone()))
                .chain(
                    self.module
                        .final_blocks
                        .iter()
                        .map(|fb| ("final block", fb.stmt.clone(), fb.scope.clone())),
                )
                .collect();
            for (kind, stmt, scope) in procs {
                let mut reads: HashSet<String> = HashSet::default();
                let mut writes: HashSet<String> = HashSet::default();
                Self::collect_stmt_reads(&stmt, &self.module, &mut reads, &mut writes);
                let src_file = (!scope.is_empty())
                    .then(|| self.scope_def_module(Some(scope.as_str())))
                    .flatten()
                    .and_then(|m| self.module.src_file_of_module.get(&m).copied());
                let at = self
                    .span_file_line_in(stmt.span, src_file)
                    .map(|l| format!(" at {}", l))
                    .unwrap_or_default();
                let where_ = if scope.is_empty() {
                    String::new()
                } else {
                    format!(" [in {}]", scope)
                };
                let line = format!("{}{}{}", kind, at, where_);
                for wname in writes.iter() {
                    let mut ids: Vec<usize> = Vec::new();
                    if let Some(&i) = self.signal_name_to_id.get(wname.as_str()) {
                        ids.push(i);
                    }
                    if !scope.is_empty() {
                        if let Some(&i) = self
                            .signal_name_to_id
                            .get(format!("{}.{}", scope, wname).as_str())
                        {
                            ids.push(i);
                        }
                    }
                    for i in ids {
                        map.entry(i).or_default().push(line.clone());
                    }
                }
            }
            for v in map.values_mut() {
                v.sort();
                v.dedup();
            }
            self.warn_x_drivers = Some(map);
        }
        self.warn_x_drivers
            .as_ref()
            .and_then(|m| m.get(&id))
            .cloned()
            .unwrap_or_default()
    }

    /// Drain queued value-trace hits (see `value_trace_pending`).
    pub fn drain_value_trace(&mut self) {
        if self.value_trace_ids.is_none() {
            return;
        }
        let pending: Vec<(usize, u64, Value, Value, usize, &'static str)> =
            std::mem::take(&mut *self.value_trace_pending.borrow_mut());
        for (id, t, old, new, pid, phase) in pending {
            if self.value_trace_emitted > self.value_trace_limit {
                return;
            }
            if self.value_trace_emitted == self.value_trace_limit {
                self.value_trace_emitted += 1;
                eprintln!(
                    "[value-trace] output limit reached ({} lines) — raise XEZIM_VALUE_TRACE_LIMIT",
                    self.value_trace_limit
                );
                return;
            }
            self.value_trace_emitted += 1;
            let name = self.name_for_id(id).to_string();
            let render = |v: &Value| {
                let s = if v.width <= 8 {
                    v.to_bin()
                } else {
                    format!("'h{}", v.to_hex())
                };
                if s.len() > 80 {
                    format!("{}…", &s[..80])
                } else {
                    s
                }
            };
            let who = if phase == "nba" {
                "nba commit".to_string()
            } else {
                self.process_origin
                    .get(&pid)
                    .map(|(sp, kind)| {
                        let loc = self
                            .span_file_line_in(*sp, None)
                            .unwrap_or_else(|| "?".to_string());
                        format!("{} at {}", kind, loc)
                    })
                    .unwrap_or_else(|| "settle/elab".to_string())
            };
            // In-place mutation paths (bit/part-select, inline-bits fast
            // paths) can't capture the pre-write value; they queue old==new
            // and get the arrowless form.
            if old == new {
                eprintln!(
                    "[value-trace] t={} {} = {} ({}; {})",
                    t,
                    name,
                    render(&new),
                    phase,
                    who
                );
            } else {
                eprintln!(
                    "[value-trace] t={} {} {} -> {} ({}; {})",
                    t,
                    name,
                    render(&old),
                    render(&new),
                    phase,
                    who
                );
            }
        }
    }

    /// Resolve XEZIM_VALUE_TRACE patterns to signal ids (post-construction,
    /// when the name table exists). Prints the resolved watch set so a
    /// misspelled pattern is visible immediately instead of silently
    /// matching nothing.
    pub(super) fn init_value_trace(&mut self) {
        let Ok(pats) = std::env::var("XEZIM_VALUE_TRACE") else {
            return;
        };
        let pats: Vec<&str> = pats
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if pats.is_empty() {
            return;
        }
        let mut ids = std::collections::HashSet::new();
        for pat in &pats {
            let mut hits = 0;
            self.signal_name_to_id.for_each_name(|n, id| {
                if n.contains(&pat[..]) {
                    ids.insert(id);
                    hits += 1;
                }
                true
            });
            if hits == 0 {
                eprintln!("[value-trace] pattern '{}' matched no signal", pat);
            } else {
                eprintln!("[value-trace] pattern '{}' matched {} signal(s)", pat, hits);
            }
        }
        if ids.len() > 256 {
            eprintln!(
                "[value-trace] {} signals watched — narrow the patterns if the output drowns",
                ids.len()
            );
        }
        self.value_trace_ids = Some(ids);
    }

    #[inline(always)]
    pub(super) fn after_signal_write(&mut self, id: usize) {
        self.after_signal_write_inner(id, false, u64::MAX)
    }

    /// `after_signal_write` for callers that have ALREADY refreshed the
    /// `signal_inline_bits` mirror for `id` — skips the raw_bits repack
    /// (a 64-LogicBit walk on every wide signal).
    #[inline(always)]
    pub(super) fn after_signal_write_premirrored(&mut self, id: usize) {
        self.after_signal_write_inner(id, true, u64::MAX)
    }

    /// The caller has retained the changed bits or a conservative span of
    /// them, and already refreshed the inline value mirror.
    #[inline(always)]
    pub(super) fn after_signal_write_premirrored_masked(&mut self, id: usize, changed: u64) {
        self.after_signal_write_inner(id, true, changed)
    }

    /// `XEZIM_DEPOSIT_STICKY` (§38.34): re-fill the `z` bits a driver put on a
    /// pad with the deposited level, so the pad holds what the testbench drove
    /// on the bits the design leaves tri-stated. Strong 0/1 driver bits always
    /// win. Runs on the stored value because every commit path — whole-vector
    /// `write_sig!`, gate lanes, fused bit writes, inline-bits — ends here,
    /// and one `is_empty` branch is all the default build pays.
    #[inline(always)]
    fn apply_sticky_deposit_to_signal(&mut self, id: usize) -> bool {
        if self.sticky_net_deposits.is_empty() {
            return false;
        }
        let Some(dep) = self.sticky_net_deposits.get(&id) else {
            return false;
        };
        let current = &self.signal_table[id];
        if dep.is_real || current.is_real || self.forced_signals.contains_key(&id) {
            return false;
        }
        let merged = current.wire_resolve_pull(dep);
        if merged == *current {
            return false;
        }
        if self.sticky_dbg {
            eprintln!(
                "[sticky-merge] id={} driver={} deposit={} -> {} t={}",
                id, current, dep, merged, self.time
            );
        }
        self.signal_table[id] = merged;
        self.sync_mirror(id);
        true
    }

    /// §10.6.2: put back the forced bits of `id` after a store that wrote
    /// the table directly, past `write_sig!` (the interpreter's bit,
    /// part-select and element stores, which report here). A signal a
    /// force holds only in part keeps the store on its other bits; any
    /// other forced signal keeps its forced value. One `is_empty` branch
    /// while nothing is forced.
    #[inline(always)]
    fn reapply_force_to_signal(&mut self, id: usize) {
        if !self.forced_signals.is_empty() {
            self.reapply_force_slow(id);
        }
    }

    #[inline(never)]
    fn reapply_force_slow(&mut self, id: usize) {
        // A net forced in part keeps its drivers' value on its other bits
        // too.
        let partly = self.partial_forces.contains_key(&id)
            && !self.force_active_ids.contains(&id)
            && !self.proc_assign_signals.contains_key(&id);
        let Some(fv) = self.forced_signals.get_mut(&id) else {
            return;
        };
        let cur = &mut self.signal_table[id];
        if partly {
            if let Some(pf) = self.partial_forces.get_mut(&id) {
                pf.note_direct_store(cur, fv);
                pf.pin(cur, fv);
            }
            if *fv == *cur {
                return;
            }
            fv.clone_from(cur);
        } else if *cur != *fv {
            cur.clone_from(fv);
        } else {
            return;
        }
        if let Some(h) = self.signal_has_xz.get_mut(id) {
            *h = u8::from(self.signal_table[id].has_xz());
        }
        self.sync_mirror(id);
    }

    #[inline(always)]
    fn after_signal_write_inner(&mut self, id: usize, premirrored: bool, changed: u64) {
        if id >= self.signal_table.len() {
            return;
        }
        self.reapply_force_to_signal(id);
        arm_edge_writers!(self, id);
        let changed = if self.apply_sticky_deposit_to_signal(id) { u64::MAX } else { changed };
        if self.fast_quiet_obs
            && self.active_force_exprs.is_empty()
            && self.proc_assign_exprs.is_empty()
            && !self.dump_dirty_active
        {
            // During clean settle, check quiet bits and the compact waiter list.
            self.refresh_mirror_entry(id, premirrored);
            if (self.quiet_bits[id >> 6] >> (id & 63)) & 1 != 0 {
                return;
            }
            arm_edge_readers!(self, id, changed);
            self.event_waiters.check_and_note_write(id);
            return;
        }
        let (edge_sidecar, armed_sidecar) = if self.signal_commit_plan.is_empty() {
            // Quiet signal (no armed / edge readers): nothing below applies
            // unless a global observer is active.
            if self.quiet_valid
                && (self.quiet_bits[id >> 6] >> (id & 63)) & 1 != 0
                && self.value_trace_ids.is_none()
                && !self.dump_dirty_active
                && self.active_force_exprs.is_empty()
                && self.proc_assign_exprs.is_empty()
                && !(self.event_measure && !self.armed_edge)
            {
                // The plane mirror (native code reads it) is the only
                // observer a quiet signal has.
                self.refresh_mirror_entry(id, premirrored);
                if self.profile_report {
                    self.prof_quiet_stores += 1;
                }
                return;
            }
            if self.profile_report {
                self.prof_observed_stores += 1;
            }
            (true, true)
        } else {
            let plan = self.signal_commit_plan.get(id).copied().unwrap_or(3);
            let edge = plan & 1 != 0
                && (self.dirty_edge
                    || self.dirty_edge_shadow
                    || self.in_edge_block
                    || self.in_edge_cont
                    || self.event_waiters.has_cond_watchers());
            let armed = plan & 2 != 0 && self.armed_edge;
            let global = self.value_trace_ids.is_some()
                || self.dump_dirty_active
                || !self.active_force_exprs.is_empty()
                || !self.proc_assign_exprs.is_empty()
                || (self.event_measure && !self.armed_edge);
            if !edge && !armed && !global {
                self.refresh_mirror_entry(id, premirrored);
                return;
            }
            (edge, armed)
        };
        self.after_signal_write_observed(id, premirrored, edge_sidecar, armed_sidecar, changed);
    }

    /// Bring the signal's `signal_inline_bits` entry up to date after a
    /// write that did not (`premirrored` false); nothing without a mirror.
    #[inline(always)]
    fn refresh_mirror_entry(&mut self, id: usize, premirrored: bool) {
        if !premirrored && id < self.signal_inline_bits.len() {
            let (v, x) = self.signal_table[id].raw_bits();
            self.signal_inline_bits[id] = [v, x];
        }
    }

    #[inline]
    fn after_signal_write_observed(
        &mut self,
        id: usize,
        premirrored: bool,
        edge_sidecar: bool,
        armed_sidecar: bool,
        changed: u64,
    ) {
        // XEZIM_VALUE_TRACE: this hook covers the write paths that mutate
        // signal_table in place (bit/part-select, inline-bits, parallel-NBA
        // raw pointers) and so never expand write_sig!. The pre-write value
        // is gone here; queue old==new for the arrowless print form.
        if let Some(vt_ids) = &self.value_trace_ids {
            if vt_ids.contains(&id) && id < self.signal_table.len() {
                let v = self.signal_table[id].clone();
                self.value_trace_pending.borrow_mut().push((
                    id,
                    self.time,
                    v.clone(),
                    v,
                    self.current_pid,
                    self.edge_dispatch_phase,
                ));
            }
        }
        if armed_sidecar {
            self.note_armed_write_masked(id, changed);
        }
        if edge_sidecar {
            self.note_edge_write(id);
        }
        // Incremental VCD: this is the post-write hook for the direct
        // signal_table writes (bit/part-select, struct/array element) and the
        // NBA/vpi fast paths, so mark the id dirty here too. Superset-safe.
        vcd_mark!(self, id);
        // Direct/in-place write paths reach this hook after the old value is
        // gone. Treat the write as a generation change while an expression-
        // backed override is active. A redundant wakeup is conservative; the
        // dependency filter still avoids all unrelated RHS evaluations.
        if (!self.active_force_exprs.is_empty() || !self.proc_assign_exprs.is_empty())
            && id < self.active_force_signal_epochs.len()
        {
            self.active_force_signal_epochs[id] =
                self.active_force_signal_epochs[id].wrapping_add(1);
            self.force_epoch_gen = self.force_epoch_gen.wrapping_add(1);
        }
        // `raw_bits()` is NOT free: its `Wide` arm (any signal over 64 bits)
        // re-packs up to 64 `LogicBit` bytes one at a time. Its ONLY consumer
        // here is the compact `signal_inline_bits` mirror, which is allocated
        // solely under XEZIM_INLINE_BITS=1 and is EMPTY otherwise — so
        // computing it before the length test ran that repack loop on every
        // wide signal write and then threw the answer away. (LLVM cannot sink
        // it itself: the mirror's length is a runtime value.) Moving the call
        // inside the guard makes the disabled case a single load+compare.
        // Callers that already refreshed the mirror themselves use
        // `after_signal_write_premirrored` to skip this repack.
        if !premirrored && id < self.signal_inline_bits.len() {
            let (new_v, new_x) = self.signal_table[id].raw_bits_fast();
            self.signal_inline_bits[id] = [new_v, new_x];
        }
        // O1 measurement: stamp fast-path (set_inline_bits) writes too.
        if self.event_measure && !self.armed_edge && id < self.sig_last_change.len() {
            self.sig_last_change[id] = self.event_phase;
        }
        // Value-change callback dispatch lives in the write_sig! macro
        // so every write path sees it. after_signal_write is only
        // invoked from NBA writeback / vpi_put_value paths that have
        // already passed through write_sig! — firing here would cause
        // double-counting on those paths.
    }

    /// O1 (event-driven-edge) MEASUREMENT setup. Builds per-edge-block static
    /// data-read sets (LoadSignal sids minus the block's edge sensitivity),
    /// marks blocks with dynamic reads non-gateable, and picks the main clock
    /// (the posedge edge-signal with the most flop fanout). No behavior change.
    /// (v, x) raw bits of a `w`-bit slice of `signal_table[sid]` starting at
    /// bit `lo`. For narrow signals this is a shift of `raw_bits`; for wide
    /// ones the (<=64) bits are gathered individually — only slice entries of
    /// gateable blocks ever take that path, and they are 1-few bits wide.
    #[inline]
    pub(super) fn raw_bits_slice(v: &Value, lo: u16, w: u16) -> (u64, u64) {
        let lo = lo as usize;
        let w = w as usize;
        if v.width as usize <= 64 {
            let (rv, rx) = v.raw_bits_fast();
            let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
            ((rv >> lo) & mask, (rx >> lo) & mask)
        } else {
            // SWAR-chunked in core (out-of-range bits read 0/0, matching the
            // get_bit loop this replaces: get_bit past the width is Zero).
            v.slice_bits_swar(lo, w)
        }
    }

    pub(super) fn build_event_measure_state(&mut self) {
        use super::bytecode::Insn;
        let nb = self.compiled_edge_blocks.len();
        // §9.2: unchanged inputs do not imply an unchanged output when another
        // edge process drives it. Count per-block writers, not instructions:
        // several conditional assignments in one process are still one owner.
        let mut block_writes = vec![HashSet::default(); nb];
        // Which BITS of each destination a block claims. Two blocks writing
        // one register are only two drivers of the same thing where their
        // slices overlap: a generate that gives `entry_expt[0]` its own arm
        // beside one for `entry_expt[6:1]` has each bit driven once, and both
        // arms may still skip an idle edge. Counting the signal was enough to
        // reject 832 blocks on a C910 SoC. Bit 1 of `q[2:1]` and `q[1:0]`, on
        // the other hand, has two drivers, and neither of those may skip — so
        // the test is overlap, not whether the write is partial. A slice whose
        // bounds are only known at run time claims the whole signal.
        let mut block_spans: Vec<Vec<(usize, u32, u32)>> = vec![Vec::new(); nb];
        // A whole-array write is kept as its element RANGE. Expanding it to
        // ids cost 19M hash inserts on a c906 SoC (1.8 s, ~400 MB) only to
        // ask "does anything else write this"; the counter below answers that
        // from a byte per signal, and the ranges are scanned in place.
        let mut block_arrays: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nb];
        // Saturating at two: the only question asked of it is `> 1`.
        let mut writer_counts = vec![0u8; self.signal_widths.len()];
        let whole_hi = |widths: &[u32], id: usize| -> u32 {
            widths.get(id).copied().unwrap_or(1).saturating_sub(1)
        };
        let bump = |counts: &mut Vec<u8>, id: usize| {
            if let Some(c) = counts.get_mut(id) {
                *c = c.saturating_add(1);
            }
        };
        let top_prefix = format!("{}.", self.module.name);
        let retired: Vec<bool> = {
            let mut v = self.edge_block_retired.clone();
            v.resize(nb, false);
            v
        };
        for (bi, block) in self.edge_blocks.iter().enumerate().take(nb) {
            if retired[bi] {
                // Folded into a merged block, which already carries these
                // writes; counting them again would give every merged output
                // a second driver.
                continue;
            }
            let mut needs_ast = self.compiled_edge_blocks[bi].is_none();
            if let Some(cb) = &self.compiled_edge_blocks[bi] {
                for insn in &cb.instructions {
                    match insn {
                        Insn::NbaAssign(id, ..) => {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        }, Insn::NbaAssignConst(b_nba_assign_const) => { let (id, _, _) = (&b_nba_assign_const.signal_id, &b_nba_assign_const.val, &b_nba_assign_const.width); {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        } }, Insn::NbaAssignArrayRead(b_nba_assign_array_read) => { let (id, _, _, _) = (&b_nba_assign_array_read.dst_sig, &b_nba_assign_array_read.array, &b_nba_assign_array_read.idx_sig, &b_nba_assign_array_read.width); {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        } }, Insn::BlockingAssign(id, ..) => {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn) => { let (id, _, _, _) = (&b_nba_assign_range_dyn.signal_id, &b_nba_assign_range_dyn.hi_reg, &b_nba_assign_range_dyn.lo_reg, &b_nba_assign_range_dyn.value_reg); {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        } }, Insn::NbaAssignBitDyn(id, ..) => {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn) => { let (id, _, _, _) = (&b_blocking_assign_range_dyn.signal_id, &b_blocking_assign_range_dyn.hi_reg, &b_blocking_assign_range_dyn.lo_reg, &b_blocking_assign_range_dyn.value_reg); {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        } }, Insn::BlockingAssignBitDyn(id, ..) => {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        }
                        Insn::NbaAssignRange(b_nba_assign_range) => { let (id, hi, lo, _) = (&b_nba_assign_range.signal_id, &b_nba_assign_range.hi, &b_nba_assign_range.lo, &b_nba_assign_range.value_reg); {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, *lo.min(hi), *lo.max(hi)));
                        } }, Insn::BlockingAssignRange(b_blocking_assign_range) => { let (id, hi, lo, _) = (&b_blocking_assign_range.signal_id, &b_blocking_assign_range.hi, &b_blocking_assign_range.lo, &b_blocking_assign_range.value_reg); {
                            let id = *id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, *lo.min(hi), *lo.max(hi)));
                        } }
                        // §9.4.5: a delayed NBA writes its whole target, as
                        // the statement fallback it replaces did through the
                        // AST census.
                        Insn::NbaAssignDelayedReg(d) => {
                            let id = d.signal_id as usize;
                            block_writes[bi].insert(id);
                            block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                        }
                        Insn::StmtFallback(..)
                        | Insn::EvalExprFallback(..)
                        | Insn::QueuePop(..)
                        | Insn::StoreDynElem(..)
                        | Insn::NbaAssignArray(..)
                        | Insn::BlockingAssignArray(..)
                        | Insn::NbaAssignArrayRange(..)
                        | Insn::BlockingAssignArrayRange(..) => {
                            needs_ast = true;
                        }
                        _ => {}
                    }
                }
            }
            // Compiled signal ids avoid another hierarchical AST walk for
            // ordinary flops. Keep interpreted writers in the census too.
            if needs_ast {
                // Only the WRITE set is used here, and a whole-array write is
                // a contiguous id range: collecting element names (and read
                // names that are then dropped) cost 33 s on a c906 SoC, all of
                // it in `String` building and hashing for the SRAM models.
                let mut writes = HashSet::default();
                let mut arrays: HashSet<String> = HashSet::default();
                Self::collect_stmt_rw(
                    &block.stmt,
                    &self.module,
                    None,
                    &mut writes,
                    Some(&mut arrays),
                );
                for name in writes {
                    if let Some(id) = self.resolve_read_name(&name, &top_prefix) {
                        block_writes[bi].insert(id);
                        // A name carries no slice, so it claims every bit.
                        block_spans[bi].push((id, 0, whole_hi(&self.signal_widths, id)));
                    }
                }
                for name in arrays {
                    let ids = self
                        .array_first_id
                        .get(name.as_str())
                        .or_else(|| {
                            self.array_first_id
                                .get(format!("{}{}", top_prefix, name).as_str())
                        })
                        .copied();
                    match ids {
                        Some((first, lo, hi)) => {
                            let len = ((hi - lo).max(0) as usize).saturating_add(1);
                            block_arrays[bi].push((first, len));
                        }
                        // Not a dense array after all: fall back to the
                        // per-element names, which is what this path did
                        // before, so the writer census stays exact.
                        None => {
                            if let Some((lo, hi, _)) = self.array_bounds_opt(&name) {
                                for i in lo..=hi {
                                    if let Some(id) = self
                                        .resolve_read_name(&format!("{}[{}]", name, i), &top_prefix)
                                    {
                                        block_writes[bi].insert(id);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for &id in &block_writes[bi] {
                bump(&mut writer_counts, id);
            }
            for &(first, len) in &block_arrays[bi] {
                let end = first.saturating_add(len).min(writer_counts.len());
                for c in &mut writer_counts[first.min(end)..end] {
                    *c = c.saturating_add(1);
                }
            }
        }
        for entry in &self.comb_entries {
            for &id in &entry.cold.write_signal_ids {
                bump(&mut writer_counts, id as usize);
            }
        }
        // Who else claims the bits of a multiply driven signal. Only those
        // signals can conflict, so a design where every register has one
        // driver — the ordinary case — builds an empty index.
        let mut spans_by_sig: HashMap<usize, Vec<(usize, u32, u32)>> = HashMap::default();
        for (bi, spans) in block_spans.iter().enumerate() {
            for &(id, lo, hi) in spans {
                if writer_counts.get(id).is_some_and(|&c| c > 1) {
                    spans_by_sig.entry(id).or_default().push((bi, lo, hi));
                }
            }
        }
        // A settle-region writer drives the whole signal and is never one of
        // the edge blocks, so it conflicts with every span of it.
        for entry in &self.comb_entries {
            for &id in &entry.cold.write_signal_ids {
                let id = id as usize;
                if let Some(v) = spans_by_sig.get_mut(&id) {
                    v.push((usize::MAX, 0, whole_hi(&self.signal_widths, id)));
                }
            }
        }
        // A whole-array claim covers every element id in its range; it is
        // kept as the range rather than expanded (see `block_arrays`), so the
        // span test below scans these for an element another block writes
        // by constant index. A `mem[0] <= x` beside a `mem[p] <= y` must not
        // skip: once p reaches 0, its element depends on which block ran
        // last.
        let array_claims: Vec<(usize, usize, usize)> = block_arrays
            .iter()
            .enumerate()
            .flat_map(|(bj, v)| {
                v.iter()
                    .map(move |&(first, len)| (bj, first, first.saturating_add(len)))
            })
            .collect();
        let mut data_reads: Vec<Vec<u32>> = vec![Vec::new(); nb];
        let mut data_metas: Vec<Vec<(u16, u16)>> = vec![Vec::new(); nb];
        let mut gateable: Vec<bool> = vec![false; nb];
        // Census of non-gateable reasons (XEZIM_EVENT_EDGE_CENSUS=1):
        // 0 uncompiled, 1 range-oob, 2 LoadArrayElem, 3 NbaAssignArrayRead,
        // 4 array write, 5 opaque (StmtFallback), 6 wide-without-armed,
        // 7 another block claims the same bits, 8 another block claims the
        // same array.
        let mut gate_census = [0usize; 10];
        let mut arm_extra: Vec<Vec<u32>> = vec![Vec::new(); nb];
        let mut arm_only: Vec<bool> = vec![false; nb];
        let mut wide_read: Vec<bool> = vec![false; nb];
        // Subtract ONLY true clock-generator signals (they toggle every cycle,
        // so they'd never let a flop skip). Keep reset/enable/gated-clock
        // reads in the change-check: a reset or enable CHANGE must ungate the
        // flop (correctness), and a gated clock toggling fires it (safe — it
        // just means gated-clock flops don't skip).
        let clock_sids: HashSet<u32> = self
            .clock_generators
            .iter()
            .map(|c| c.signal_id as u32)
            .collect();
        for bi in 0..nb {
            if retired[bi] {
                continue;
            }
            let Some(cb) = self.compiled_edge_blocks[bi].as_ref() else {
                gate_census[0] += 1;
                continue;
            };
            let mut reads: Vec<u32> = Vec::new();
            let mut metas: Vec<(u16, u16)> = Vec::new();
            let mut seen: HashSet<(u32, u16, u16)> = HashSet::default();
            let mut dynamic = false;
            let mut dyn_kind = 0usize;
            let mut arm_extra_b: Vec<u32> = Vec::new();
            let mut arm_only_b = false;
            let mut arm_seen: HashSet<usize> = HashSet::default();
            let mut arm_seen_elems: HashSet<usize> = HashSet::default();
            let armed = self.armed_edge;
            // Index registers holding one constant for the whole block: a
            // `q[3] <= d` or `x = m[7]` touches that element alone, so only
            // it arms the block. Arming every element of the array made N
            // blocks that each write one element of a shared array (a
            // generate loop of flops) mark N blocks per element write,
            // N^2 per clock. A register written once, by `LoadConst`, holds
            // that constant on every path; an opaque instruction may write
            // registers this scan does not see, so such a block keeps the
            // whole-array arming.
            let const_idx: HashMap<super::bytecode::RegId, i64> = {
                use super::bytecode::BytecodeCompiler as Bc;
                let mut m: HashMap<super::bytecode::RegId, (u32, Option<i64>)> = HashMap::default();
                let mut opaque_any = false;
                for insn in &cb.instructions {
                    if Bc::is_opaque_insn(insn) {
                        opaque_any = true;
                        break;
                    }
                    let k = match insn {
                        Insn::LoadConst(_, v) if !v.is_real && !v.has_xz() => v.to_i64(),
                        _ => None,
                    };
                    if let Some(r) = Bc::dest_reg(insn).or_else(|| Bc::in_place_reg(insn)) {
                        let e = m.entry(r).or_insert((0, None));
                        e.0 += 1;
                        e.1 = k;
                    }
                }
                if opaque_any {
                    HashMap::default()
                } else {
                    m.into_iter()
                        .filter_map(|(r, (n, k))| (n == 1).then_some((r, k?)))
                        .collect()
                }
            };
            let arm_elems = |arr: &super::bytecode::ArrayOperand,
                             idx: &super::bytecode::RegId,
                             out: &mut Vec<u32>,
                             seen: &mut HashSet<usize>,
                             seen_elems: &mut HashSet<usize>|
             -> bool {
                if let Some(&k) = const_idx.get(idx)
                    && Self::arm_array_elem(arr, k, armed, out, seen_elems)
                {
                    return true;
                }
                Self::arm_array_elems(arr, armed, out, seen)
            };
            // A block that escapes to the AST interpreter (`StmtFallback`, e.g.
            // its only effect is `$display`/`$monitor`) has side effects and
            // reads the bytecode can't see. Gating it on "no tracked data-input
            // change" would drop every fire after the first (its read set is
            // empty), so such a block must never be gateable.
            let mut opaque = false;
            for insn in &cb.instructions {
                match insn {
                    // A counted block must run on every edge, and so must one
                    // whose static local carries a value between fires, or
                    // that reads the time (§20.3).
                    Insn::StmtFallback(..)
                    | Insn::EvalExprFallback(..)
                    | Insn::TimeRead(..)
                    | Insn::RealMath(..)
                    | Insn::NbaAssignDelayedReg(..)
                    | Insn::FormatWrite(..)
                    | Insn::LoadDynElem(..)
                    | Insn::QueuePop(..)
                    | Insn::StoreDynElem(..)
                    | Insn::LoadStaticLocal(..)
                    | Insn::StoreStaticLocal(..)
                    | Insn::MethodStaticUnset(..)
                    | Insn::LoadMethodStatic(..)
                    | Insn::StoreMethodStatic(..)
                    | Insn::CovHit(..)
                    | Insn::AssertImm(..) => opaque = true,
                    // Constant bit/part selects record only the SLICE they
                    // read (see `edge_block_reads_meta`); everything else is
                    // a full-signal read.
                    Insn::LoadSignalBit(_, s, idx) if *idx <= u16::MAX as u32 => {
                        if seen.insert((*s as u32, *idx as u16, 1)) {
                            reads.push(*s as u32);
                            metas.push((*idx as u16, 1));
                        }
                    }
                    Insn::LoadSignalRange(b_load_signal_range) => {let (_, s, l, r) = (&b_load_signal_range.dest, &b_load_signal_range.signal_id, &b_load_signal_range.left, &b_load_signal_range.right);
                        let lo = (*l).min(*r);
                        let w = (*l).max(*r) - lo + 1;
                        if lo <= u16::MAX as u32 && w <= u16::MAX as u32 {
                            if seen.insert((*s as u32, lo as u16, w as u16)) {
                                reads.push(*s as u32);
                                metas.push((lo as u16, w as u16));
                            }
                        } else {
                            dynamic = true;
                            dyn_kind = 1;
                        }
                    }
                    // A dynamic-offset load (`addr_i[i]` under a loop, the
                    // fused peephole form) reads SOME slice of `s`: arm on the
                    // whole signal. Left out, a flop whose only changing input
                    // came in this way was never re-armed and skipped edges
                    // (CVA6's SRAM model never latched a new read address).
                    Insn::LoadSignal(_, s) => {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    }, Insn::LoadSignalSigned(_, s) => {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    }, Insn::LoadSignalBit(_, s, _) => {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    }, Insn::LoadSignalRangeDyn(b_load_signal_range_dyn) => { let (_, s, _, _) = (&b_load_signal_range_dyn.dest, &b_load_signal_range_dyn.signal_id, &b_load_signal_range_dyn.lo_reg, &b_load_signal_range_dyn.width); {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    } }, Insn::BranchIfSignalFalse(s, _, _) => {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    }
                    // Partial (read-modify-write) assigns read the destination
                    // signal's current value as base, but NOT via a LoadSignal —
                    // so the preserved bits are an implicit input. Treat the dest
                    // as a read, else a change to the kept bits (e.g. another
                    // driver) would be false-skipped.
                    Insn::NbaAssignRange(b_nba_assign_range1) => { let (s, _, _, _) = (&b_nba_assign_range1.signal_id, &b_nba_assign_range1.hi, &b_nba_assign_range1.lo, &b_nba_assign_range1.value_reg); {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    } }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn1) => { let (s, _, _, _) = (&b_nba_assign_range_dyn1.signal_id, &b_nba_assign_range_dyn1.hi_reg, &b_nba_assign_range_dyn1.lo_reg, &b_nba_assign_range_dyn1.value_reg); {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    } }, Insn::NbaAssignBitDyn(s, ..) => {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    }, Insn::BlockingAssignRange(b_blocking_assign_range1) => { let (s, _, _, _) = (&b_blocking_assign_range1.signal_id, &b_blocking_assign_range1.hi, &b_blocking_assign_range1.lo, &b_blocking_assign_range1.value_reg); {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    } }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn1) => { let (s, _, _, _) = (&b_blocking_assign_range_dyn1.signal_id, &b_blocking_assign_range_dyn1.hi_reg, &b_blocking_assign_range_dyn1.lo_reg, &b_blocking_assign_range_dyn1.value_reg); {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    } }, Insn::BlockingAssignBitDyn(s, ..) => {
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                    }
                    Insn::LoadArrayElem(b_load_array_elem) => {let (_, arr, idx) = (&b_load_array_elem.dest, &b_load_array_elem.array, &b_load_array_elem.index_reg);
                        if arm_elems(
                            arr,
                            idx,
                            &mut arm_extra_b,
                            &mut arm_seen,
                            &mut arm_seen_elems,
                        ) {
                            arm_only_b = true;
                        } else {
                            dynamic = true;
                            dyn_kind = 2;
                        }
                    }
                    // Fused `LoadSignal ; LoadArrayElem ; NbaAssign`. It READS
                    // the index signal (register it exactly as the LoadSignal
                    // it replaced would have) and WRITES the destination
                    // whole-width (so, exactly like plain `NbaAssign`, the
                    // destination is NOT an implicit read). The element read is
                    // dynamically addressed, so — as for the `LoadArrayElem` it
                    // replaced — the block must stay non-gateable.
                    Insn::NbaAssignArrayRead(b_nba_assign_array_read1) => {let (_, arr, s, _) = (&b_nba_assign_array_read1.dst_sig, &b_nba_assign_array_read1.array, &b_nba_assign_array_read1.idx_sig, &b_nba_assign_array_read1.width);
                        let w = self.signal_widths[*s as usize].min(u16::MAX as u32) as u16;
                        if seen.insert((*s as u32, 0, w)) {
                            reads.push(*s as u32);
                            metas.push((0, w));
                        }
                        if Self::arm_array_elems(arr, armed, &mut arm_extra_b, &mut arm_seen) {
                            arm_only_b = true;
                        } else {
                            dynamic = true;
                            dyn_kind = 3;
                        }
                    }
                    // Array-element NBA/blocking writes (memory) use a dynamic
                    // index; conservatively make such blocks non-gateable.
                    Insn::NbaAssignArray(b_nba_assign_array) => { let (arr, idx, _, _) = (&b_nba_assign_array.array, &b_nba_assign_array.index_reg, &b_nba_assign_array.value_reg, &b_nba_assign_array.width); {
                        if arm_elems(
                            arr,
                            idx,
                            &mut arm_extra_b,
                            &mut arm_seen,
                            &mut arm_seen_elems,
                        ) {
                            arm_only_b = true;
                        } else {
                            dynamic = true;
                            dyn_kind = 4;
                        }
                    } }, Insn::NbaAssignArrayRange(b_nba_assign_array_range) => { let (arr, idx, _, _, _) = (&b_nba_assign_array_range.array, &b_nba_assign_array_range.index_reg, &b_nba_assign_array_range.hi_reg, &b_nba_assign_array_range.lo_reg, &b_nba_assign_array_range.value_reg); {
                        if arm_elems(
                            arr,
                            idx,
                            &mut arm_extra_b,
                            &mut arm_seen,
                            &mut arm_seen_elems,
                        ) {
                            arm_only_b = true;
                        } else {
                            dynamic = true;
                            dyn_kind = 4;
                        }
                    } }, Insn::BlockingAssignArray(b_blocking_assign_array) => { let (arr, idx, _, _) = (&b_blocking_assign_array.array, &b_blocking_assign_array.index_reg, &b_blocking_assign_array.value_reg, &b_blocking_assign_array.width); {
                        if arm_elems(
                            arr,
                            idx,
                            &mut arm_extra_b,
                            &mut arm_seen,
                            &mut arm_seen_elems,
                        ) {
                            arm_only_b = true;
                        } else {
                            dynamic = true;
                            dyn_kind = 4;
                        }
                    } }, Insn::BlockingAssignArrayRange(b_blocking_assign_array_range) => { let (arr, idx, _, _, _) = (&b_blocking_assign_array_range.array, &b_blocking_assign_array_range.index_reg, &b_blocking_assign_array_range.hi_reg, &b_blocking_assign_array_range.lo_reg, &b_blocking_assign_array_range.value_reg); {
                        if arm_elems(
                            arr,
                            idx,
                            &mut arm_extra_b,
                            &mut arm_seen,
                            &mut arm_seen_elems,
                        ) {
                            arm_only_b = true;
                        } else {
                            dynamic = true;
                            dyn_kind = 4;
                        }
                    } }
                    _ => {}
                }
            }
            if dynamic {
                gate_census[dyn_kind] += 1;
            }
            arm_extra[bi] = arm_extra_b;
            arm_only[bi] = arm_only_b;
            if opaque {
                gate_census[5] += 1;
            }
            // Drop only true clock signals; keep reset/enable/data.
            //
            // A clock still has to be *seen* here before it is dropped. A
            // free-running clock toggles every cycle, so leaving it in the
            // change-check would never let a flop skip — that is why it is
            // removed. But a block that reads the clock as DATA (typically
            // `always @(a or clk)` with `if (clk === 1'b1 && ...)` in the
            // body) is not a pure flop: its outcome depends on the clock's
            // LEVEL, and the level differs between a fire caused by `a` and
            // the following clock edge even when every data input is
            // unchanged. Gating such a block on "no tracked data-input
            // change" drops the clocked fire and with it any write the body
            // performs (a memory write, for example). Keep it non-gateable.
            let mut reads_clock_as_data = false;
            {
                let mut i = 0;
                while i < reads.len() {
                    if clock_sids.contains(&reads[i]) {
                        reads_clock_as_data = true;
                        reads.swap_remove(i);
                        metas.swap_remove(i);
                    } else {
                        i += 1;
                    }
                }
            }
            if reads_clock_as_data {
                gate_census[9] += 1;
            }
            // Wide values cannot use the compact snapshot. Write-armed mode
            // can still gate them safely: no input write permits a skip, and
            // any input write forces execution without a value comparison.
            let has_wide = metas.iter().any(|&(_, w)| w > 64);
            if has_wide && !self.armed_edge {
                gate_census[6] += 1;
            }
            // Another driver of the same BITS, rather than merely of the same
            // signal. An overlap makes this block's output depend on when the
            // other one last ran, so it must fire on every edge.
            let span_shared = block_spans[bi].iter().any(|&(id, lo, hi)| {
                spans_by_sig.get(&id).is_some_and(|others| {
                    others
                        .iter()
                        .any(|&(bj, olo, ohi)| bj != bi && lo <= ohi && olo <= hi)
                }) || (writer_counts.get(id).is_some_and(|&c| c > 1)
                    && array_claims
                        .iter()
                        .any(|&(bj, first, end)| bj != bi && first <= id && id < end))
            });
            let array_shared = block_arrays[bi].iter().any(|&(first, len)| {
                let end = first.saturating_add(len).min(writer_counts.len());
                writer_counts[first.min(end)..end].iter().any(|&c| c > 1)
            });
            if span_shared {
                gate_census[7] += 1;
            } else if array_shared {
                gate_census[8] += 1;
            }
            let shared_output = span_shared || array_shared;
            gateable[bi] = !dynamic
                && !opaque
                && !shared_output
                && !reads_clock_as_data
                && (!has_wide || self.armed_edge);
            wide_read[bi] = has_wide;
            data_reads[bi] = reads;
            data_metas[bi] = metas;
        }
        for bi in 0..nb {
            if !gateable[bi] {
                arm_only[bi] = false;
                arm_extra[bi].clear();
                wide_read[bi] = false;
            }
        }
        self.edge_block_gateable = gateable;
        self.edge_block_arm_only = arm_only;
        self.edge_block_wide_read = wide_read;
        // Sorted (written_sig, block_idx) pairs for gateable blocks, so a
        // §10.6.2 `release` of a flop output can re-arm the block that writes
        // it without flooding every block.
        self.edge_block_write_pairs = if self.event_skip {
            let mut pairs: Vec<(u32, u32)> = Vec::new();
            for (bi, gw) in self.edge_block_gateable.iter().enumerate() {
                if *gw {
                    for &w in &block_writes[bi] {
                        if let Ok(w32) = u32::try_from(w) {
                            pairs.push((w32, bi as u32));
                        }
                    }
                }
            }
            pairs.sort_unstable();
            pairs.dedup();
            pairs
        } else {
            Vec::new()
        };
        if std::env::var_os("XEZIM_EVENT_EDGE_CENSUS").is_some() {
            let arm_only_n = self.edge_block_arm_only.iter().filter(|&&a| a).count();
            let arm_elems: usize = arm_extra.iter().map(|v| v.len()).sum();
            let wide_n = self.edge_block_wide_read.iter().filter(|&&a| a).count();
            eprintln!(
                "[EVENT-EDGE-CENSUS] non-gateable: uncompiled={} range_oob={} load_array_elem={} nba_array_read={} array_write={} opaque={} wide_unarmed={} shared_bits={} shared_array={} clock_read_as_data={}; arm-only blocks={} (element inputs={}); gateable wide-read blocks={}",
                gate_census[0],
                gate_census[1],
                gate_census[2],
                gate_census[3],
                gate_census[4],
                gate_census[5],
                gate_census[6],
                gate_census[7],
                gate_census[8],
                gate_census[9],
                arm_only_n,
                arm_elems,
                wide_n
            );
        }
        let tracked_signal_len = if self.armed_edge {
            0
        } else {
            (0..nb)
                .filter(|&bi| self.edge_block_gateable[bi])
                .flat_map(|bi| data_reads[bi].iter().copied())
                .max()
                .map_or(0, |sid| sid as usize + 1)
        };
        self.sig_last_change = vec![0u64; tracked_signal_len];
        self.flop_last_fire = if self.armed_edge {
            Vec::new()
        } else {
            vec![0u64; nb]
        };
        let gateable_n = self.edge_block_gateable.iter().filter(|&&g| g).count();
        let empty_reads = (0..nb)
            .filter(|&bi| self.edge_block_gateable[bi] && data_reads[bi].is_empty())
            .count();
        let total_reads: usize = (0..nb)
            .filter(|&bi| self.edge_block_gateable[bi])
            .map(|bi| data_reads[bi].len())
            .sum();
        if self.event_skip {
            // Flatten gateable per-block reads into a CSR for cache locality.
            // Non-gateable blocks contribute zero entries (offsets equal).
            let mut off: Vec<u32> = Vec::with_capacity(nb + 1);
            let mut flat_reads: Vec<u32> = Vec::new();
            let mut flat_metas: Vec<(u16, u16)> = Vec::new();
            off.push(0);
            for bi in 0..nb {
                if self.edge_block_gateable[bi] {
                    flat_reads.extend_from_slice(&data_reads[bi]);
                    flat_metas.extend_from_slice(&data_metas[bi]);
                }
                off.push(flat_reads.len() as u32);
            }
            let total = flat_reads.len();
            self.edge_block_off = off;
            self.edge_block_reads_flat = flat_reads;
            self.edge_block_reads_meta = flat_metas;
            self.edge_block_snap_flat = vec![(0u64, 0u64); total];
            self.edge_block_snap_valid = vec![false; nb];
            self.edge_block_change_streak = vec![0; nb];
            self.edge_block_epoch_probe_left = vec![0; nb];
            self.edge_block_skip_streak = vec![0; nb];
            self.event_heal = std::env::var("XEZIM_EVENT_EDGE_HEAL")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(16);
            // The timestamp-only measurement path needs the nested read sets;
            // normal skip mode uses only the compact CSR above.
            self.edge_block_data_reads = Vec::new();
        } else {
            self.edge_block_data_reads = data_reads;
            self.edge_block_off = Vec::new();
            self.edge_block_reads_flat = Vec::new();
            self.edge_block_reads_meta = Vec::new();
            self.edge_block_snap_flat = Vec::new();
            self.edge_block_snap_valid = Vec::new();
            self.edge_block_change_streak = Vec::new();
            self.edge_block_epoch_probe_left = Vec::new();
            self.edge_block_skip_streak = Vec::new();
        }
        self.build_armed_edge_state(&arm_extra);
        self.rebuild_signal_commit_plans();
        chatter!(
            "[EVENT-EDGE] measure (timestamp): {} edge blocks, {} gateable, {} gateable-with-EMPTY-data-reads, avg data-reads/gateable={:.2}",
            nb,
            gateable_n,
            empty_reads,
            if gateable_n > 0 {
                total_reads as f64 / gateable_n as f64
            } else {
                0.0
            },
        );
    }

    /// Register every element of a dense unpacked array as an arm-only input
    /// of the block (see `edge_block_arm_only`). Returns false when the block
    /// must stay non-gateable: write-arming off, a name-resolved (non-dense)
    /// array, a packed-arena array (its element writes bypass `write_sig!`),
    /// or an array too large to fan out per element.
    pub(super) fn arm_array_elems(
        arr: &super::bytecode::ArrayOperand,
        armed: bool,
        out: &mut Vec<u32>,
        seen: &mut HashSet<usize>,
    ) -> bool {
        const MAX_ARM_ELEMS: i64 = 1 << 16;
        if !armed {
            return false;
        }
        match arr {
            super::bytecode::ArrayOperand::Dense {
                first_id, lo, hi, ..
            } => {
                let count = *hi - *lo + 1;
                if is_packed_id(*first_id) || count <= 0 || count > MAX_ARM_ELEMS {
                    return false;
                }
                if seen.insert(*first_id) {
                    out.extend((*first_id..*first_id + count as usize).map(|i| i as u32));
                }
                true
            }
            super::bytecode::ArrayOperand::Named(_) => false,
        }
    }

    /// Register one element of a dense unpacked array, selected by the
    /// constant index `k`, as an arm-only input of the block. False when the
    /// index is outside the array or the array is not dense (the caller then
    /// arms the whole array, as before).
    pub(super) fn arm_array_elem(
        arr: &super::bytecode::ArrayOperand,
        k: i64,
        armed: bool,
        out: &mut Vec<u32>,
        seen: &mut HashSet<usize>,
    ) -> bool {
        if !armed {
            return false;
        }
        match arr {
            super::bytecode::ArrayOperand::Dense {
                first_id, lo, hi, ..
            } if *lo <= k && k <= *hi && !is_packed_id(*first_id) => {
                let id = *first_id + (k - *lo) as usize;
                if seen.insert(id) {
                    out.push(id as u32);
                }
                true
            }
            _ => false,
        }
    }
    /// §4.9.4: attribute the stores and queued NBAs that follow to gateable
    /// block `bi`, about to run, so its own writes to its outputs leave it
    /// asleep (`arm_edge_writers!`). The previous attribution, for
    /// `end_own_writes`; `None` when nothing is attributed.
    #[inline(always)]
    pub(super) fn begin_own_writes(&mut self, bi: usize) -> Option<(u32, u32)> {
        if self.armed_output_bitmap.is_empty()
            || !self.edge_block_gateable.get(bi).copied().unwrap_or(false)
        {
            return None;
        }
        let prev = (self.arm_own_block, self.nba_own_cur_start);
        self.arm_own_block = bi as u32;
        self.nba_own_cur_start = self.nba_fast.len() as u32;
        Some(prev)
    }

    /// End `begin_own_writes`: record the NBAs the block queued.
    #[inline(always)]
    pub(super) fn end_own_writes(&mut self, prev: Option<(u32, u32)>) {
        let Some(prev) = prev else {
            return;
        };
        let (start, end) = (self.nba_own_cur_start, self.nba_fast.len() as u32);
        if end > start {
            self.nba_own_ranges.push((start, end, self.arm_own_block));
        }
        (self.arm_own_block, self.nba_own_cur_start) = prev;
    }

    /// Record `nba_fast[idx]`, merged from a parallel chunk, as queued by
    /// block `bi`.
    #[inline(always)]
    pub(super) fn note_own_nba(&mut self, idx: usize, bi: u32) {
        if self.armed_output_bitmap.is_empty()
            || !self
                .edge_block_gateable
                .get(bi as usize)
                .copied()
                .unwrap_or(false)
        {
            return;
        }
        let idx = idx as u32;
        if let Some(last) = self.nba_own_ranges.last_mut()
            && last.2 == bi
            && last.1 == idx
        {
            last.1 += 1;
            return;
        }
        self.nba_own_ranges.push((idx, idx + 1, bi));
    }

    /// The `nba_fast` entry queued for `id` in this window, which the
    /// caller merges an NBA into. An entry a gateable block queued, merged
    /// into by anyone else, commits as nobody's own (`nba_own_taint`).
    #[inline(always)]
    pub(super) fn nba_slot(&mut self, id: usize) -> Option<usize> {
        let slot = self.nba_fast_index.get(id);
        if let Some(i) = slot
            && (i as u32) < self.nba_own_cur_start
            && !self.nba_own_ranges.is_empty()
        {
            self.nba_own_taint.push(i as u32);
        }
        slot
    }

    /// `nba_slot` for the last entry queued for `id`, whatever was queued
    /// since (`NbaFastIndex::latest`).
    #[inline(always)]
    pub(super) fn nba_latest_slot(&mut self, id: usize) -> Option<usize> {
        let slot = self.nba_fast_index.latest(id);
        if let Some(i) = slot
            && (i as u32) < self.nba_own_cur_start
            && !self.nba_own_ranges.is_empty()
        {
            self.nba_own_taint.push(i as u32);
        }
        slot
    }

    pub(super) fn build_armed_edge_state(&mut self, arm_extra: &[Vec<u32>]) {
        self.armed_input_bitmap.clear();
        self.armed_input_ranges.clear();
        self.armed_input_blocks.clear();
        self.armed_input_masks.clear();
        self.armed_output_bitmap.clear();
        self.armed_output_ranges.clear();
        self.armed_output_blocks.clear();
        self.edge_block_armed.clear();
        // The writers of each signal, from the sorted (signal, block) pairs
        // of the gateable blocks: a store from another process wakes them
        // in every mode that skips edges (`arm_edge_writers!`).
        if let Some(&(last, _)) = self.edge_block_write_pairs.last() {
            let len = last as usize + 1;
            self.armed_output_bitmap = vec![0u64; len.div_ceil(64)];
            self.armed_output_ranges = vec![(0, 0); len];
            self.armed_output_blocks
                .reserve(self.edge_block_write_pairs.len());
            for writers in self.edge_block_write_pairs.chunk_by(|a, b| a.0 == b.0) {
                let sid = writers[0].0 as usize;
                let lo = self.armed_output_blocks.len() as u32;
                self.armed_output_blocks
                    .extend(writers.iter().map(|&(_, bi)| bi));
                self.armed_output_ranges[sid] = (lo, self.armed_output_blocks.len() as u32);
                self.armed_output_bitmap[sid >> 6] |= 1u64 << (sid & 63);
            }
        }
        if !self.armed_edge || !self.event_skip {
            return;
        }

        let masks_enabled = std::env::var("XEZIM_ARMED_EDGE_MASKS").as_deref() == Ok("1");
        let nb = self.edge_block_gateable.len();
        let mut readers = Vec::with_capacity(self.edge_block_reads_flat.len());
        for bi in 0..nb {
            if !self.edge_block_gateable[bi] {
                continue;
            }
            let lo = self.edge_block_off[bi] as usize;
            let hi = self.edge_block_off[bi + 1] as usize;
            let maskable = masks_enabled
                && self.compiled_edge_blocks[bi].as_ref().is_some_and(|cb| {
                    !cb.instructions
                        .iter()
                        .any(super::bytecode::BytecodeCompiler::is_opaque_insn)
                });
            for k in lo..hi {
                let sid = self.edge_block_reads_flat[k];
                let mask = if maskable {
                    let (lo, width) = self.edge_block_reads_meta[k];
                    self.edge_input_read_mask(sid as usize, u32::from(lo), u32::from(width))
                } else {
                    u64::MAX
                };
                readers.push((sid, bi as u32, mask));
            }
            if let Some(extra) = arm_extra.get(bi) {
                for &eid in extra {
                    readers.push((eid, bi as u32, u64::MAX));
                }
            }
        }
        readers.sort_unstable_by_key(|&(sid, bi, _)| (sid, bi));
        // One block may read multiple disjoint slices of the same signal.
        readers.dedup_by(|later, first| {
            if (later.0, later.1) == (first.0, first.1) {
                first.2 |= later.2;
                true
            } else {
                false
            }
        });

        let bitmap_len = readers.last().map_or(0, |&(sid, _, _)| sid as usize + 1);
        self.armed_input_bitmap = vec![0u64; bitmap_len.div_ceil(64)];
        self.quiet_valid = false;
        self.gate_lane_valid = false;
        self.armed_input_ranges = vec![(0, 0, u32::MAX); bitmap_len];
        self.armed_input_blocks.reserve(readers.len());
        let mut input_count = 0usize;
        let mut masked_inputs = 0usize;
        for fanout in readers.chunk_by(|a, b| a.0 == b.0) {
            let sid = fanout[0].0;
            let lo = self.armed_input_blocks.len() as u32;
            self.armed_input_blocks.extend(fanout.iter().map(|&(_, bi, _)| bi));
            let hi = self.armed_input_blocks.len() as u32;
            let mask_base = if fanout.len() > 1 && fanout.iter().any(|&(_, _, m)| m != u64::MAX) {
                let base = self.armed_input_masks.len() as u32;
                self.armed_input_masks
                    .extend(fanout.iter().map(|&(_, _, m)| m));
                masked_inputs += 1;
                base
            } else {
                u32::MAX
            };
            self.armed_input_bitmap[(sid as usize) >> 6] |= 1u64 << (sid & 63);
            self.armed_input_ranges[sid as usize] = (lo, hi, mask_base);
            input_count += 1;
        }
        self.edge_block_armed = self
            .edge_block_gateable
            .iter()
            .enumerate()
            .map(|(bi, &gateable)| {
                if !gateable {
                    EDGE_HOLD
                } else if self.edge_block_wide_read.get(bi).copied().unwrap_or(false) {
                    EDGE_ARMED
                } else {
                    EDGE_ARMED | EDGE_HOLD
                }
            })
            .collect();
        chatter!(
            "[EVENT-EDGE] ARMED mode ON: {} input signals, {} fanout edges{}",
            input_count,
            self.armed_input_blocks.len(),
            if self.armed_edge_shadow {
                " (shadow validation)"
            } else {
                ""
            }
        );
        if masks_enabled {
            chatter!("[EVENT-EDGE] bit-selective arm fanouts={masked_inputs}");
        }
    }

    fn edge_input_read_mask(&self, id: usize, lo: u32, count: u32) -> u64 {
        let width = self.signal_widths[id];
        if count == 0
            || count >= width
            || lo.saturating_add(count) > width
            || self.signal_table[id].is_real
        {
            return u64::MAX;
        }
        super::bytecode::sig_span_mask(width, lo, count)
    }

    /// JIT-redesign Stage 1 invariant: walk every sid where
    /// `signal_inline_bits` is populated and verify it matches the
    /// canonical `signal_table[sid].raw_bits()`.  Returns the number
    /// of mismatched ids (0 = healthy).  Called by `event_loop_singlethread`
    /// when `XEZIM_VERIFY_INLINE_BITS=1` to detect missed write-site
    /// instrumentation.  Cost: O(num_signals), ~10 ms on c910 per call.
    pub(super) fn verify_inline_bits_invariant(&self, iter: u64) -> usize {
        if self.signal_inline_bits.is_empty() {
            return 0;
        }
        let n = self.signal_inline_bits.len().min(self.signal_table.len());
        let mut mismatches = 0usize;
        for id in 0..n {
            let (v, x) = self.signal_table[id].raw_bits_fast();
            let [iv, ix] = self.signal_inline_bits[id];
            if iv != v || ix != x {
                mismatches += 1;
                if mismatches <= 5 {
                    eprintln!(
                        "[INLINE_BITS_MISMATCH] iter={} sid={} table=(v={:#x}, x={:#x}) inline=(v={:#x}, x={:#x})",
                        iter, id, v, x, iv, ix
                    );
                }
            }
        }
        if mismatches > 0 {
            eprintln!(
                "[INLINE_BITS_MISMATCH] iter={} total_mismatches={}/{}",
                iter, mismatches, n
            );
        }
        mismatches
    }

    /// Read a cell by id, transparently across the signal table and the
    /// packed arena (see `PackedMem`).
    #[inline]
    pub(super) fn cell_read(&self, id: usize) -> Value {
        if is_packed_id(id) {
            self.packed.read(id)
        } else {
            self.signal_table[id].clone()
        }
    }

    /// Store raw bits into a packed-arena cell; true when it changed. A
    /// packed cell has no comb dependents of its own (admission requires an
    /// unnamed bulk array), so the only readers to wake are the comb entries
    /// that re-evaluate on every settle (`comb_unresolved_idx`) — the way a
    /// memory read through a dynamic index is tracked.
    #[inline]
    pub(super) fn note_packed_seg_dirty(&mut self, id: usize) {
        let seg = packed_seg_idx(id);
        if !self.late_gate_segs.is_empty() {
            self.note_late_gate_seg(seg);
        }
        if seg < self.packed_seg_deps.len() && !self.packed_seg_deps[seg].is_empty() {
            if seg < self.packed_seg_dirty.len() && !self.packed_seg_dirty[seg] {
                self.packed_seg_dirty[seg] = true;
                self.dirty_packed_segs.push(seg);
            }
            self.dirty_any = true;
        } else if !self.comb_unresolved_idx.is_empty() {
            self.dirty_any = true;
        }
    }

    #[inline]
    pub(super) fn packed_store(&mut self, id: usize, v: u64, x: u64) -> bool {
        let changed = self.packed.set_raw(id, v, x);
        if changed {
            self.table_modified = true;
            self.note_packed_seg_dirty(id);
        }
        changed
    }

    /// `packed_store` of a whole `Value` (resized to the element width; supports wide cells).
    #[inline]
    pub(super) fn packed_store_value(&mut self, id: usize, val: &Value) -> bool {
        if self.packed.is_wide(id) {
            let changed = self.packed.write(id, val);
            if changed {
                self.table_modified = true;
                self.note_packed_seg_dirty(id);
            }
            return changed;
        }
        let w = self.packed.width(id);
        let (v, x) = if val.width == w && !val.is_real && !val.is_fill {
            val.raw_bits_fast()
        } else {
            val.resize(w).raw_bits_fast()
        };
        self.packed_store(id, v, x)
    }

    /// §10.6.2: pin cell `id` at its current (just-assigned) value. `v` is
    /// the forced expression's value, recorded as-is only where the table
    /// holds no resized copy of it.
    pub(super) fn force_cell(&mut self, id: usize, v: Value) {
        if is_packed_id(id) {
            let cur = self.packed.read(id);
            self.packed.force_value(id, &cur);
            self.note_packed_seg_dirty(id);
            return;
        }
        // Record the value as stored (post-resize), so the map mirrors the
        // signal table.
        let stored = self.signal_table.get(id).cloned().unwrap_or(v);
        self.ctl_note_external_write(id);
        self.forced_signals.insert(id, stored);
    }

    /// IEEE 1800-2023 §23.3.3 / §10.3: an input port is a continuous
    /// assignment from its actual, so the actual's time-0 value reaches the
    /// port as an update event at time 0 — also when the actual got it from
    /// its declaration initializer, which by itself is no event (§6.8). A
    /// level-sensitive `always @(...)` / `always @*` in the instance that
    /// reads such a port therefore runs once at time 0 instead of waiting for
    /// the first later change. The instance body reads the actual itself
    /// (the elaborator renames input ports), so the ports come from
    /// `input_port_actuals`. An actual still all x/z (0 for 2-state) made no
    /// change.
    pub(super) fn fire_time0_input_port_blocks(&mut self) {
        let t0_deferred_ran = std::mem::take(&mut self.t0_deferred_ran);
        if (self.module.input_port_actuals.is_empty() && self.collapsed_port_children.is_empty())
            || self.comb_entries.is_empty()
        {
            return;
        }
        let top = format!("{}.", self.module.name);
        let mut has_child_cands = false;
        let mut has_alias_cands = false;
        let cands: Vec<(usize, Option<String>)> = self
            .comb_entries
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                e.defer_at_time0
                    && !t0_deferred_ran.contains(i)
                    && matches!(
                        e.item,
                        CombItem::AlwaysBlock {
                            is_always_comb: false,
                            ..
                        } | CombItem::CompiledAlwaysBlock {
                            is_always_comb: false,
                            ..
                        }
                    )
            })
            .map(|(i, e)| {
                if e.cold.alias_t0_reads.is_some() {
                    has_alias_cands = true;
                }
                let sc = e
                    .cold
                    .scope_hint
                    .as_deref()
                    .map(|s| s.strip_prefix(top.as_str()).unwrap_or(s))
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if sc.is_some() {
                    has_child_cands = true;
                }
                (i, sc)
            })
            .filter(|(i, sc)| sc.is_some() || self.comb_entries[*i].cold.alias_t0_reads.is_some())
            .collect();
        if cands.is_empty() {
            return;
        }
        let mut port_ids: HashMap<String, HashSet<usize>> = HashMap::default();
        let mut const_port_changed = vec![false; self.module.input_port_actuals.len()];
        if has_child_cands && !self.module.input_port_actuals.is_empty() {
            let scopes: HashSet<&str> = cands.iter().filter_map(|(_, s)| s.as_deref()).collect();
            let mut needed_const_ports = HashSet::default();
            for (i, _) in &cands {
                if let Some(ports) = &self.comb_entries[*i].cold.time0_const_port_reads {
                    needed_const_ports.extend(ports.iter().map(|&port_idx| port_idx as usize));
                }
            }
            let actuals: Vec<(usize, String, Expression, bool)> = self
                .module
                .input_port_actuals
                .iter()
                .enumerate()
                .filter(|(_, port)| scopes.contains(Self::port_formal_inst(port.formal())))
                .map(|(port_idx, port)| {
                    (
                        port_idx,
                        Self::port_formal_inst(port.formal()).to_string(),
                        port.actual().clone(),
                        port.two_state(),
                    )
                })
                .collect();
            for (port_idx, inst, actual, formal_two_state) in &actuals {
                let mut reads: HashSet<String> = HashSet::default();
                Self::collect_expr_reads(actual, &self.module, &mut reads);
                let ids: Vec<usize> = reads
                    .iter()
                    .filter_map(|r| self.resolve_read_name(r, &top))
                    .collect();
                if ids.is_empty() && !needed_const_ports.contains(port_idx) {
                    continue;
                }
                let v = self.eval_expr(actual);
                let two_state = if ids.is_empty() {
                    *formal_two_state
                } else {
                    ids.iter()
                        .all(|&id| self.signal_two_state.get(id).copied().unwrap_or(false))
                };
                let changed = if two_state || v.is_real {
                    v.is_nonzero().unwrap_or(false)
                } else {
                    Self::value_has_non_x(&v)
                };
                if ids.is_empty() {
                    const_port_changed[*port_idx] = changed;
                    continue;
                }
                if changed {
                    port_ids.entry(inst.clone()).or_default().extend(ids);
                }
            }
        }
        let mut alias_changed_cache: HashMap<(usize, u8), bool> = HashMap::default();
        let mut fire: Vec<usize> = Vec::new();
        for (i, sc) in &cands {
            let entry = &self.comb_entries[*i];
            let port_hit = sc.as_ref().is_some_and(|scope| {
                port_ids
                    .get(scope)
                    .is_some_and(|ids| entry.cold.read_signal_ids.iter().any(|&r| ids.contains(&(r as usize))))
            });
            let const_port_hit = entry.cold.time0_const_port_reads.as_ref().is_some_and(|ports| {
                ports.iter().any(|&port_idx| {
                    const_port_changed
                        .get(port_idx as usize)
                        .copied()
                        .unwrap_or(false)
                })
            });
            let alias_hit = !port_hit
                && !const_port_hit
                && has_alias_cands
                && entry.cold.alias_t0_reads.as_ref().is_some_and(|pairs| {
                    pairs.iter().any(|&(id, kind)| {
                        *alias_changed_cache.entry((id, kind)).or_insert_with(|| {
                            if id >= self.signal_table.len() {
                                return false;
                            }
                            let v = &self.signal_table[id];
                            if kind == 2 {
                                v.is_nonzero().unwrap_or(false)
                            } else {
                                Self::value_has_non_x(v)
                            }
                        })
                    })
                });
            if port_hit || const_port_hit || alias_hit {
                fire.push(*i);
            }
        }
        if fire.is_empty() {
            return;
        }
        let saved_hint = self.name_resolve_hint.borrow().clone();
        for eidx in fire {
            let entry = self.comb_entries[eidx].clone();
            *self.name_resolve_hint.borrow_mut() = entry.cold.scope_hint.clone();
            self.eval_comb_entry_full(&entry);
        }
        *self.name_resolve_hint.borrow_mut() = saved_hint;
        if self.dirty_any {
            self.comb_time0_fired = true;
            self.settle_combinatorial();
        }
    }

    fn value_has_non_x(v: &Value) -> bool {
        if !v.is_real && v.width > 0 && v.width <= 64 {
            let (vv, xx) = v.raw_bits_fast();
            let mask = if v.width >= 64 {
                u64::MAX
            } else {
                (1u64 << v.width) - 1
            };
            vv != 0 || xx != mask
        } else {
            (0..v.width as usize).any(|b| v.get_bit(b) != LogicBit::X)
        }
    }

    /// The instance an `input_port_actuals` formal path belongs to.
    pub(super) fn port_formal_inst(formal: &str) -> &str {
        formal.rsplit_once('.').map_or("", |(inst, _)| inst)
    }

    /// §23.3.3, §10.3.3: how a term written with `name`, resolved to `id`,
    /// starts at time 0 (see `SensitivityId::alias_t0`): 0 unless the name
    /// is a port formal or an identity net (`assign y = x`) collapsed onto
    /// its source's id, 1 for such a 4-state alias (from x), 2 for a 2-state
    /// one (from 0). A formal's state comes from the elaborator (its own net
    /// is gone); an identity net shares its source's, the collapse requires
    /// that. `name` is spelled as the key that resolved it.
    fn has_implicit_time0_driver(&self, name: &str) -> bool {
        use super::elaborate::ResolvedNetKind;
        matches!(
            self.module.resolved_net_kinds.get(name),
            Some(ResolvedNetKind::Supply0 | ResolvedNetKind::Supply1
                | ResolvedNetKind::Tri0 | ResolvedNetKind::Tri1)
        )
    }

    /// §6.6.3: does an input port start time 0 at 0, not x? The elaborator
    /// takes a port whose starting value has no x for a 2-state one, and a
    /// `tri0`/`tri1` net starts at its pull value.
    pub(super) fn port_starts_at_zero(&self, port: &super::elaborate::InputPortActual) -> bool {
        let formal = port.formal();
        let top = self.module.name.as_str();
        let name = formal.strip_prefix(top).and_then(|f| f.strip_prefix('.'));
        port.two_state()
            && !self.has_implicit_time0_driver(formal)
            && !name.is_some_and(|n| self.has_implicit_time0_driver(n))
    }

    pub(super) fn alias_t0_kind(&self, name: &str, id: usize) -> u8 {
        let kind = self.alias_t0_kind_4state(name, id);
        // A real-valued net (`wreal`, a `real` port) has no X or Z: before its
        // time-0 update it holds 0.0, whose bits are all zero, which is the
        // 2-state prior. Tagged as X or Z, an update to 0.0 read as a change
        // and woke its readers with no change of value (§9.4.2).
        if kind != 0 && self.signal_real.get(id).copied().unwrap_or(false) {
            return 2;
        }
        kind
    }

    fn alias_t0_kind_4state(&self, name: &str, id: usize) -> u8 {
        if self.time == 0
            && self.name_opt(id).is_some_and(|name| self.has_implicit_time0_driver(name))
        {
            return 3;
        }
        if self.collapsed_port_children.is_empty() || !self.collapsed_port_children.contains(name) {
            return 0;
        }
        let two_state = match self.port_formal_two_state.get(name) {
            Some(&ts) => ts,
            None => self.signal_two_state.get(id).copied().unwrap_or(false),
        };
        if two_state { 2 } else { 1 }
    }

    /// The value an alias of kind `kind` (see `alias_t0_kind`) holds before
    /// its time-0 update, for a `w`-bit signal (raw v, x).
    fn alias_t0_prev(kind: u8, w: u32) -> (u64, u64) {
        let mask = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
        match kind {
            2 => (0, 0),
            3 => Value::all_z(w).raw_bits_fast(),
            _ => (0, mask),
        }
    }

    fn alias_t0_prev_wide(kind: u8, w: u32) -> Value {
        match kind {
            2 => Value::zero(w),
            3 => Value::all_z(w),
            _ => Value::all_x(w),
        }
    }

    /// §14.13, §6.8: the level each clocking block's clock has before time 0,
    /// which its first change is judged against. A declaration's initializer
    /// (`bit clk`, `logic clk = 1`) is no event, so the block takes no sample
    /// for it. An input port or a net renamed to its source starts from its
    /// own value, as at an `@` on it (`record_time0_port_edges`). Runs before
    /// the time-0 settle.
    pub(super) fn capture_clocking_levels(&mut self) {
        if self.clocking_meta.is_empty() {
            return;
        }
        let top = format!("{}.", self.module.name);
        let ports: Vec<(&str, usize, u8)> = self
            .module
            .input_port_actuals
            .iter()
            .filter_map(|port| {
                let ExprKind::Ident(h) = &port.actual().kind else {
                    return None;
                };
                // Resolve a copy. The node is shared with the port map, whose
                // actuals `p.member` of a later expanded body is built from:
                // a name memoized here would stay on `p.member`, and an
                // assertion would read the whole struct (§23.3.3).
                let h = h.clone();
                let id = self.resolve_read_name(&self.resolve_hier_name(&h), &top)?;
                let real = self.signal_real.get(id).copied().unwrap_or(false);
                let kind = if real || self.port_starts_at_zero(port) { 2 } else { 1 };
                let inst = Self::port_formal_inst(port.formal());
                Some((inst.strip_prefix(top.as_str()).unwrap_or(inst), id, kind))
            })
            .collect();
        let mut levels = Vec::with_capacity(self.clocking_meta.len());
        for (cb, (clk, _)) in &self.clocking_meta {
            let Some(&id) = self.signal_name_to_id.get(clk.as_str()) else {
                continue;
            };
            let block = match &self.default_clocking_cb {
                Some(named) if cb.starts_with("__xz_default_clocking") => named,
                _ => cb,
            };
            let inst = block
                .rsplit_once('.')
                .and_then(|(scope, _)| self.scopes_to_instance(scope).last())
                .unwrap_or_default();
            let kind = ports
                .iter()
                .find(|(i, p, _)| *p == id && *i == inst)
                .map_or_else(|| self.alias_t0_kind(clk, id), |(_, _, kind)| *kind);
            let level = match kind {
                0 => Self::clocking_level(&self.signal_table[id]),
                kind => Self::clocking_level(&Self::alias_t0_prev_wide(kind, 1)),
            };
            levels.push((cb.clone(), level));
        }
        self.clocking_prev_clock.extend(levels);
    }

    /// §23.3.3, §10.3.3, §9.4.2: note the time-0 update of each input port
    /// whose reads were renamed to a whole actual signal, and of each name
    /// collapsed onto another signal's id, and wake the edge blocks that
    /// watch one, for `deliver_time0_port_edges`. The port or alias takes
    /// the source's value at time 0, from x for a 4-state one and from 0
    /// for a 2-state one, so the `0` of `logic clk = 0` is a negedge at a
    /// child's `@(negedge clk)` or at `@(negedge w)` after `assign w = clk`
    /// although `clk` itself never changed: an initializer is no event
    /// (§6.8). A source the settle changed already delivers its own edge
    /// to every reader.
    pub(super) fn record_time0_port_edges(&mut self) {
        if self.module.input_port_actuals.is_empty()
            && self.collapsed_port_children.is_empty()
            && self.module.resolved_net_kinds.is_empty()
        {
            return;
        }
        let top = format!("{}.", self.module.name);
        let narrow_settled = |sim: &Self, id: usize, w: u32| -> Option<(u64, u64)> {
            if w == 0 || w > 64 {
                return None;
            }
            let cur = sim.term_raw_bits(id);
            ((sim.prev_val.get(id), sim.prev_xz.get(id)) == (Some(&cur.0), Some(&cur.1)))
                .then_some(cur)
        };
        let wide_settled = |sim: &Self, id: usize, w: u32| -> Option<Value> {
            if w <= 64 || is_packed_id(id) || id >= sim.signal_table.len() {
                return None;
            }
            let base = Self::wide_edge_baseline(&sim.prev_wide, id, w);
            (*base == sim.signal_table[id]).then(|| sim.signal_table[id].clone())
        };
        let mut ports = Vec::new();
        let mut wide_ports = Vec::new();
        let mut concats = Vec::new();
        for port in &self.module.input_port_actuals {
            let (formal, actual) = (port.formal(), port.actual());
            let two_state = self.port_starts_at_zero(port);
            if matches!(
                actual.kind,
                ExprKind::Concatenation(_) | ExprKind::Replication { .. }
            ) {
                let inst = Self::port_formal_inst(formal);
                let inst = inst.strip_prefix(top.as_str()).unwrap_or(inst);
                concats.push((inst.to_string(), actual.clone(), two_state));
                continue;
            }
            let ExprKind::Ident(h) = &actual.kind else {
                continue;
            };
            if h.path.iter().any(|s| !s.selects.is_empty()) {
                continue;
            }
            let mut reads: HashSet<String> = HashSet::default();
            Self::collect_expr_reads(actual, &self.module, &mut reads);
            let [read] = reads.iter().collect::<Vec<_>>()[..] else {
                continue;
            };
            let Some(id) = self.resolve_read_name(read, &top) else {
                continue;
            };
            let w = self.signal_widths.get(id).copied().unwrap_or(0);
            if w == 0 {
                continue;
            }
            // A real-valued actual starts at 0.0 (all-zero bits), never X.
            let real = self.signal_real.get(id).copied().unwrap_or(false);
            let kind = if two_state || real { 2 } else { 1 };
            let inst = Self::port_formal_inst(formal);
            let inst = inst.strip_prefix(top.as_str()).unwrap_or(inst);
            if w <= 64 {
                let Some(cur) = narrow_settled(self, id, w) else {
                    continue;
                };
                let prev = Self::alias_t0_prev(kind, w);
                if prev != cur {
                    ports.push((inst.to_string(), id, prev, cur));
                }
            } else {
                let Some(cur_w) = wide_settled(self, id, w) else {
                    continue;
                };
                let prev_w = Self::alias_t0_prev_wide(kind, w);
                if prev_w != cur_w {
                    wide_ports.push((inst.to_string(), id, prev_w, cur_w));
                }
            }
        }
        for (inst, actual, two_state) in concats {
            let cur = self.eval_expr(&actual);
            let prev = if two_state {
                Value::zero(cur.width)
            } else {
                Value::all_x(cur.width)
            };
            if prev != cur {
                let event = (inst, actual, prev, cur);
                self.time0_expr_port_events.push(event);
            }
        }
        let mut aliases: Vec<(usize, (u64, u64))> = Vec::new();
        let mut wide_aliases: Vec<(usize, Value)> = Vec::new();
        let mut seen_alias_ids: HashSet<usize> = HashSet::default();
        // §6.6.3, §6.6.5: pull and supply nets already hold the implicit
        // driver's value in the initial signal table. Deliver their first
        // drive to listeners in the same slot as other structural updates.
        let implicit = self.module.resolved_net_kinds.keys()
            .filter(|name| self.has_implicit_time0_driver(name))
            .map(|name| (name, true));
        let collapsed = self.collapsed_port_children.iter().map(|name| (name, false));
        for (name, implicit_drive) in implicit.chain(collapsed) {
            let Some(&id) = self.signal_name_to_id.get(name.as_str()) else {
                continue;
            };
            if !seen_alias_ids.insert(id) {
                continue;
            }
            let w = self.signal_widths.get(id).copied().unwrap_or(0);
            if w == 0 {
                continue;
            }
            // A signal watched only by a suspendable process may have no
            // edge-block snapshot. Its implicit driver still has a defined
            // first transition from high impedance.
            if w <= 64 {
                let value = if implicit_drive {
                    Some(self.term_raw_bits(id))
                } else {
                    narrow_settled(self, id, w)
                };
                if let Some(cur) = value {
                    aliases.push((id, cur));
                }
            } else {
                let value = if implicit_drive {
                    self.term_wide_value(id)
                } else {
                    wide_settled(self, id, w)
                };
                if let Some(cur) = value {
                    wide_aliases.push((id, cur));
                }
            }
        }
        if ports.is_empty()
            && aliases.is_empty()
            && wide_ports.is_empty()
            && wide_aliases.is_empty()
        {
            return;
        }
        let mut pending = Vec::new();
        if !self.edge_blocks.is_empty() {
            let settled_alias_ids: HashSet<usize> =
                if aliases.len() + wide_aliases.len() == seen_alias_ids.len() {
                    seen_alias_ids
                } else {
                    aliases
                        .iter()
                        .map(|&(id, _)| id)
                        .chain(wide_aliases.iter().map(|&(id, _)| id))
                        .collect()
                };
            let mut narrow_port_prev: HashMap<(usize, &str), (u64, u64)> = HashMap::default();
            for (inst, id, prev, _) in &ports {
                narrow_port_prev.entry((*id, inst.as_str())).or_insert(*prev);
            }
            let mut wide_port_prev: HashMap<(usize, &str), &Value> = HashMap::default();
            for (inst, id, prev_w, _) in &wide_ports {
                wide_port_prev
                    .entry((*id, inst.as_str()))
                    .or_insert(prev_w);
            }
            // The edge blocks the updates wake, found now against the settled
            // values: a process that writes the source at time 0 moves them
            // before `deliver_time0_port_edges` runs.
            let blocks = Arc::clone(&self.edge_blocks);
            for (bi, b) in blocks.iter().enumerate() {
                let scope = b.scope.strip_prefix(top.as_str()).unwrap_or(&b.scope);
                if b.resolved_sensitivities.iter().any(|s| {
                    if s.iff.is_some() || s.value_of.is_some() {
                        return false;
                    }
                    let w = self.signal_widths.get(s.signal_id).copied().unwrap_or(0);
                    if s.alias_t0 != 0 && settled_alias_ids.contains(&s.signal_id) {
                        if w <= 64 {
                            let (pv, px) = Self::alias_t0_prev(s.alias_t0, w);
                            return self.term_fires(s, pv, px, None);
                        }
                        let pw = Self::alias_t0_prev_wide(s.alias_t0, w);
                        let (pv, px) = pw.raw_bits_fast();
                        return self.term_fires(s, pv, px, Some(&pw));
                    }
                    if let Some(&(pv, px)) = narrow_port_prev.get(&(s.signal_id, scope)) {
                        return self.term_fires(s, pv, px, None);
                    }
                    if let Some(&pw) = wide_port_prev.get(&(s.signal_id, scope)) {
                        let (pv, px) = pw.raw_bits_fast();
                        return self.term_fires(s, pv, px, Some(pw));
                    }
                    false
                }) {
                    pending.push(bi);
                }
            }
        }
        if std::env::var("XEZIM_DEBUG").is_ok() {
            eprintln!(
                "[T0-ALIAS] ports={} wide_ports={} aliases={} wide_aliases={} pending={:?}",
                ports.len(),
                wide_ports.len(),
                aliases.len(),
                wide_aliases.len(),
                pending
            );
        }
        self.time0_port_edges = ports;
        self.time0_wide_port_edges = wide_ports;
        self.time0_alias_edges = aliases;
        self.time0_wide_alias_edges = wide_aliases;
        self.edge_t0_pending = pending;
    }

    /// §23.3.3, §10.3.3, §9.4.2: deliver the time-0 updates
    /// `record_time0_port_edges` noted, once every process has started and
    /// parked. The edge blocks the updates woke that have not run since
    /// run now; the waiters of always procedures that watch an updated
    /// port or alias see the edge from the value before the update, as
    /// long as the source still holds its settled value. The source's own
    /// readers keep their baseline, and, as in the reference simulator, a
    /// term with an `iff` guard and an initial procedure's waiter take no
    /// update.
    pub(super) fn deliver_time0_port_edges(&mut self) {
        let fire = std::mem::take(&mut self.edge_t0_pending);
        let ports = std::mem::take(&mut self.time0_port_edges);
        let wide_ports = std::mem::take(&mut self.time0_wide_port_edges);
        let aliases = std::mem::take(&mut self.time0_alias_edges);
        let wide_aliases = std::mem::take(&mut self.time0_wide_alias_edges);

        let expr_ports = std::mem::take(&mut self.time0_expr_port_events);
        let has_expr_update = !expr_ports.is_empty() && self.rearm_time0_expr_ports(expr_ports);
        let mut rearm: Vec<(u64, usize, (u64, u64))> = Vec::new();
        let mut rearm_wide: Vec<(u64, usize, Value)> = Vec::new();
        let has_updates = !ports.is_empty()
            || !wide_ports.is_empty()
            || !aliases.is_empty()
            || !wide_aliases.is_empty();
        let has_always_waiter = has_updates
            && self.event_waiters.iter_seq().any(|(_, w)| {
                !w.is_clocking && self.process_origin.get(&w.pid).map(|o| o.1) == Some("always block")
            });
        if has_always_waiter {
            let top = format!("{}.", self.module.name);

            let narrow_alias_cur: HashMap<usize, (u64, u64)> = aliases.iter().copied().collect();
            let wide_alias_cur: HashMap<usize, &Value> =
                wide_aliases.iter().map(|(id, v)| (*id, v)).collect();
            let mut narrow_port_prev: HashMap<(usize, &str), (u64, u64)> = HashMap::default();
            let mut narrow_port_cur_by_id: HashMap<usize, (u64, u64)> = HashMap::default();
            for (inst, id, prev, cur) in &ports {
                narrow_port_prev.entry((*id, inst.as_str())).or_insert(*prev);
                narrow_port_cur_by_id.entry(*id).or_insert(*cur);
            }
            let mut wide_port_prev: HashMap<(usize, &str), &Value> = HashMap::default();
            let mut wide_port_cur_by_id: HashMap<usize, &Value> = HashMap::default();
            for (inst, id, prev_w, cur_w) in &wide_ports {
                wide_port_prev
                    .entry((*id, inst.as_str()))
                    .or_insert(prev_w);
                wide_port_cur_by_id.entry(*id).or_insert(cur_w);
            }

            for (wi, w) in self.event_waiters.iter_seq() {
                if w.is_clocking
                    || self.process_origin.get(&w.pid).map(|o| o.1) != Some("always block")
                {
                    continue;
                }
                let scope = self
                    .process_scope_hint
                    .get(&w.pid)
                    .map(|s| s.strip_prefix(top.as_str()).unwrap_or(s))
                    .unwrap_or("");
                for (k, s) in w.resolved_sensitivities.iter().enumerate() {
                    if s.iff.is_some() || s.value_of.is_some() {
                        continue;
                    }
                    let id = s.signal_id;
                    let width = self.signal_widths.get(id).copied().unwrap_or(0);
                    if width > 64 {
                        let prev_w = if s.alias_t0 != 0 && wide_alias_cur.contains_key(&id) {
                            Some(Self::alias_t0_prev_wide(s.alias_t0, width))
                        } else {
                            wide_port_prev.get(&(id, scope)).map(|&v| v.clone())
                        };
                        let Some(prev_w) = prev_w else {
                            continue;
                        };
                        let cur_w = wide_alias_cur
                            .get(&id)
                            .copied()
                            .or_else(|| wide_port_cur_by_id.get(&id).copied());
                        if id < self.signal_table.len() && cur_w == Some(&self.signal_table[id]) {
                            rearm_wide.push((wi, k, prev_w));
                        }
                    } else {
                        let prev = if s.alias_t0 != 0 && narrow_alias_cur.contains_key(&id) {
                            Some(Self::alias_t0_prev(s.alias_t0, width))
                        } else {
                            narrow_port_prev.get(&(id, scope)).copied()
                        };
                        let Some(prev) = prev else {
                            continue;
                        };
                        let cur = narrow_alias_cur
                            .get(&id)
                            .copied()
                            .or_else(|| narrow_port_cur_by_id.get(&id).copied());
                        if cur == Some(self.term_raw_bits(id)) {
                            rearm.push((wi, k, prev));
                        }
                    }
                }
            }
        }
        if fire.is_empty() && rearm.is_empty() && rearm_wide.is_empty() && !has_expr_update {
            return;
        }
        for (wi, k, prev) in rearm {
            self.event_waiters.set_captured_prev(wi, k, prev);
        }
        for (wi, k, prev_w) in rearm_wide {
            self.event_waiters
                .set_captured_prev(wi, k, prev_w.raw_bits_fast());
            self.event_waiters.set_captured_prev_wide(wi, k, prev_w);
        }
        self.edge_forced_fire = fire;
        self.check_edges();
        self.edge_forced_fire.clear();
    }

    /// §23.3.3, §9.4.2: the time-0 update of input ports connected to a
    /// concatenation. The elaborator writes the actual into the instance, so
    /// `@(a)` waits on the expression `{1'b1, k}` and `@(a[i])` on a select of
    /// it. Put the value before the update back as the baseline of such terms
    /// in always procedures, unless the sources have moved since. Returns
    /// whether any term changed.
    #[cold]
    fn rearm_time0_expr_ports(&mut self, ports: Vec<(String, Expression, Value, Value)>) -> bool {
        use super::elaborate::for_each_sub_expr_mut;
        let top = format!("{}.", self.module.name);
        let mut by_inst: HashMap<&str, Vec<(crate::ast::Span, &Value)>> = HashMap::default();
        for (inst, actual, prev, cur) in &ports {
            if self.eval_expr(actual) == *cur {
                let terms = by_inst.entry(inst.as_str()).or_default();
                terms.push((actual.span, prev));
            }
        }
        let mut rearm: Vec<(u64, usize, usize, Value)> = Vec::new();
        let mut waiting = Vec::new();
        for (wi, w) in self.event_waiters.iter_seq() {
            if w.is_clocking
                || w.value_ctx.is_none()
                || self.process_origin.get(&w.pid).map(|o| o.1) != Some("always block")
            {
                continue;
            }
            let Some(scope) = self.process_scope_hint.get(&w.pid) else {
                continue;
            };
            let scope = scope.strip_prefix(top.as_str()).unwrap_or(scope);
            let Some(terms) = by_inst.get(scope) else {
                continue;
            };
            for (k, s) in w.resolved_sensitivities.iter().enumerate() {
                let Some(e) = s.value_of.as_deref().filter(|_| s.iff.is_none()) else {
                    continue;
                };
                // `@(v[i])` selects from the actual: put the port's value
                // before the update in its place.
                let mut before = e.clone();
                let mut found = false;
                for_each_sub_expr_mut(&mut before, &mut |sub| {
                    if let Some((_, prev)) = terms.iter().find(|(span, _)| *span == sub.span) {
                        *sub = Self::literal_of(prev, sub.span);
                        found = true;
                    }
                });
                if found {
                    let scope = w.value_ctx.as_ref().and_then(|c| c.scope.clone());
                    waiting.push((wi, k, s.signal_id, scope, before, e.clone()));
                }
            }
        }
        for (wi, k, id, scope, before, now) in waiting {
            let hint = self.name_resolve_hint.replace(scope);
            let (prev, cur) = (self.eval_expr(&before), self.eval_expr(&now));
            self.name_resolve_hint.replace(hint);
            if prev != cur {
                rearm.push((wi, k, id, prev));
            }
        }
        let found = !rearm.is_empty();
        for (wi, k, id, prev) in rearm {
            // An expression term is judged only once an operand has moved.
            let (v, x) = self.term_raw_bits(id);
            self.event_waiters.set_captured_prev(wi, k, (v ^ 1, x));
            if self.signal_widths.get(id).is_some_and(|&w| w > 64) {
                let cur = self.term_wide_value(id);
                let moved = cur.map(|c| {
                    let x = Value::all_x(c.width);
                    if c == x { Value::zero(c.width) } else { x }
                });
                if let Some(moved) = moved {
                    self.event_waiters.set_captured_prev_wide(wi, k, moved);
                }
            }
            self.event_waiters.set_guard_prev(wi, k, prev);
        }
        found
    }

    /// Lift a force on cell `id`, part forces included, so a replacing
    /// force's own write lands and holds every bit (§10.6.2).
    pub(super) fn unforce_cell(&mut self, id: usize) {
        if is_packed_id(id) {
            self.packed.release_forced(id);
        } else {
            self.forced_signals.remove(&id);
            self.partial_forces.remove(&id);
            self.ctl_note_external_write(id);
        }
    }

    /// Write a cell by id; returns true when it changed. A packed cell has no
    /// comb dependents of its own (admission requires an unnamed bulk array),
    /// so only the table-modified flag needs updating.
    #[inline]
    pub(super) fn cell_write(&mut self, id: usize, val: &Value) -> bool {
        if is_packed_id(id) {
            return self.packed_store_value(id, val);
        }
        let w = self.signal_widths[id];
        let resized = val.resize(w);
        if self.signal_table[id] != resized {
            write_sig!(self, id, resized);
            self.mark_dirty_id(id);
            self.table_modified = true;
            return true;
        }
        false
    }

    /// A cell without a name (a bulk memory's) has no dependency edge: its
    /// readers are entries with unresolved reads, which re-evaluate on every
    /// settle — so its write must still make one run, as `packed_store` does
    /// for an arena cell.
    #[cold]
    #[inline(never)]
    pub(super) fn note_unnamed_cell_write(&mut self, id: usize) {
        if !self.ts_direct_writes && self.id_to_name.is_unnamed(id) {
            self.dirty_any = true;
        }
    }

    /// Lookup any whole-array range dependents covering signal `id` (#1716).
    #[inline(always)]
    pub(super) fn sig_range_deps_in<'a>(
        ranges: &'a [(usize, usize, Vec<u32>)],
        id: usize,
    ) -> Option<&'a [u32]> {
        if ranges.is_empty() {
            return None;
        }
        let pos = ranges.partition_point(|&(lo, _, _)| lo <= id);
        let idx = pos.checked_sub(1)?;
        let (_, hi, deps) = &ranges[idx];
        (id < *hi).then_some(deps.as_slice())
    }

    #[inline(always)]
    pub(super) fn has_sig_range_dep(&self, id: usize) -> bool {
        Self::sig_range_deps_in(&self.sig_range_deps, id).is_some()
    }

    /// Mark signal `id` dirty though its value did not change: it stands
    /// for data held elsewhere that changed (the size signal of a queue, a
    /// dynamic or an associative array whose element changed, the signal of
    /// a static class array whose cell changed), to wake the comb entries
    /// that read that data. A stopped zero-delay loop that reads it takes
    /// it as a change too (`note_late_gate_touch`, §4.4.2.2).
    #[inline]
    pub(super) fn mark_proxy_dirty(&mut self, id: usize) {
        self.mark_dirty_id(id);
        if !self.late_gates.is_empty() {
            self.note_late_gate_touch(id);
        }
    }

    /// Mark a signal as dirty by ID.
    #[inline]
    pub(super) fn mark_dirty_id(&mut self, id: usize) {
        let has_comb_deps = id + 1 >= self.comb_dep_offsets.len()
            || self.comb_dep_offsets[id] != self.comb_dep_offsets[id + 1]
            || self.has_sig_range_dep(id);
        if has_comb_deps {
            if self.ts_direct_writes {
                self.ts_direct_dirty(id, u64::MAX);
            } else if !self.dirty_signals[id] {
                self.dirty_signals[id] = true;
                self.dirty_list.push(id);
            }
            if !self.ts_direct_writes {
                self.dirty_any = true;
            }
        } else if !self.comb_unresolved_idx.is_empty() {
            self.note_unnamed_cell_write(id);
        }
        if self.activity_mon {
            if self.signal_toggle_counts.len() != self.signal_table.len() {
                self.signal_toggle_counts.resize(self.signal_table.len(), 0);
            }
            self.signal_toggle_counts[id] += 1;
        }
    }

    /// Return true if every signal touched by `cb`'s instructions has
    /// width ≤ 64. Used as a pre-JIT guard: blocks that read or write a
    /// wider signal cannot use the u64-only JIT bridges without silent
    /// truncation.
    /// Reason-reporting sibling of `block_signals_fit_u64` for the
    /// XEZIM_COMB_PATHS census: names the first disqualifying item.
    pub(super) fn block_fit_u64_reason(
        &self,
        cb: &super::bytecode::CompiledBlock,
    ) -> Option<String> {
        use super::bytecode::Insn;
        for insn in &cb.instructions {
            let sig_id = match insn {
                Insn::LoadSignal(_, id) => Some(*id), Insn::LoadSignalSigned(_, id) => Some(*id), Insn::NbaAssign(id, ..) => Some(*id), Insn::NbaAssignConst(b_nba_assign_const1) => { let (id, _, _) = (&b_nba_assign_const1.signal_id, &b_nba_assign_const1.val, &b_nba_assign_const1.width); Some(*id) }, Insn::BranchIfSignalFalse(id, _, _) => Some(*id), Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn2) => { let (id, _, _, _) = (&b_nba_assign_range_dyn2.signal_id, &b_nba_assign_range_dyn2.hi_reg, &b_nba_assign_range_dyn2.lo_reg, &b_nba_assign_range_dyn2.value_reg); Some(*id) }, Insn::NbaAssignBitDyn(id, ..) => Some(*id), Insn::BlockingAssign(id, ..) => Some(*id), Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn2) => { let (id, _, _, _) = (&b_blocking_assign_range_dyn2.signal_id, &b_blocking_assign_range_dyn2.hi_reg, &b_blocking_assign_range_dyn2.lo_reg, &b_blocking_assign_range_dyn2.value_reg); Some(*id) }, Insn::BlockingAssignBitDyn(id, ..) => Some(*id), Insn::NbaAssignArrayRead(b_nba_assign_array_read2) => { let (id, _, _, _) = (&b_nba_assign_array_read2.dst_sig, &b_nba_assign_array_read2.array, &b_nba_assign_array_read2.idx_sig, &b_nba_assign_array_read2.width); Some(*id) },
                Insn::LoadArrayElem(b_load_array_elem1) => { let (_, arr, _) = (&b_load_array_elem1.dest, &b_load_array_elem1.array, &b_load_array_elem1.index_reg); {
                    match arr.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                            if is_packed_id(*first_id) {
                                let pw = self.packed.width(*first_id);
                                if pw > 64 {
                                    return Some(format!(
                                        "wide packed array id{} ({pw} bits) via {}",
                                        *first_id,
                                        super::bytecode::insn_opcode_name(insn)
                                    ));
                                }
                                None
                            } else {
                                Some(*first_id as u32)
                            }
                        }
                        _ => None,
                    }
                } }, Insn::BlockingAssignArray(b_blocking_assign_array1) => { let (arr, _, _, _) = (&b_blocking_assign_array1.array, &b_blocking_assign_array1.index_reg, &b_blocking_assign_array1.value_reg, &b_blocking_assign_array1.width); {
                    match arr.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                            if is_packed_id(*first_id) {
                                let pw = self.packed.width(*first_id);
                                if pw > 64 {
                                    return Some(format!(
                                        "wide packed array id{} ({pw} bits) via {}",
                                        *first_id,
                                        super::bytecode::insn_opcode_name(insn)
                                    ));
                                }
                                None
                            } else {
                                Some(*first_id as u32)
                            }
                        }
                        _ => None,
                    }
                } }
                _ => None,
            };
            if let Some(id) = sig_id {
                let id = id as usize;
                if id < self.signal_widths.len() && self.signal_widths[id] > 64 {
                    return Some(format!(
                        "wide signal {} ({} bits) via {}",
                        self.name_opt(id)
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("id{id}")),
                        self.signal_widths[id],
                        super::bytecode::insn_opcode_name(insn)
                    ));
                }
                if self
                    .signal_table
                    .get(id)
                    .map(|v| v.is_real)
                    .unwrap_or(false)
                {
                    return Some(format!("real signal id{id}"));
                }
            }
            if let Insn::LoadConst(_, v) = insn {
                if v.is_fill {
                    return Some(format!("fill const width {}", v.width));
                }
                if v.is_real {
                    return Some("real const".to_string());
                }
                if v.width > 64 {
                    return Some(format!("wide const ({} bits)", v.width));
                }
            }
            if let Insn::BinOpConst(bx) = insn {
                if bx.val.is_fill || bx.val.is_real || bx.val.width > 64 {
                    return Some("fill/real/wide constant operand".to_string());
                }
            }
            if let Insn::CmpBranchConst(bx) = insn {
                if bx.val.is_fill || bx.val.is_real || bx.val.width > 64 {
                    return Some("fill/real/wide constant operand".to_string());
                }
            }
        }
        None
    }

    /// Why two-state lowering gave up AT this instruction, when the opcode
    /// itself is one the lowering handles. The closure census showed 76.4% of
    /// interpreter-bound evaluations sit in blocks whose opcodes are ALL
    /// supported — they fail on a GATE inside the arm — so naming the gate is
    /// what decides where the next mechanism goes. Pure diagnostics: reads the
    /// same signal tables the gates consult and never affects lowering.
    pub(super) fn ts_gate_reason(&self, insn: &super::bytecode::Insn) -> &'static str {
        use super::bytecode::Insn;
        // §5.7.1: any x/z bit in a literal is a hard stop — a two-state block
        // cannot represent it at all, so these blocks are permanently out of
        // reach rather than waiting on a mechanism.
        if let Insn::LoadConst(_, v) = insn {
            if v.has_xz() {
                return "x-const (unreachable)";
            }
            if v.is_real {
                return "real-const";
            }
        }
        let mut sigs: Vec<usize> = Vec::new();
        let push = |id: u32, out: &mut Vec<usize>| out.push(id as usize);
        match insn {
            Insn::LoadSignal(_, id) => push(*id, &mut sigs), Insn::LoadSignalSigned(_, id) => push(*id, &mut sigs), Insn::LoadSignalBit(_, id, _) => push(*id, &mut sigs), Insn::LoadSignalRange(b_load_signal_range1) => { let (_, id, _, _) = (&b_load_signal_range1.dest, &b_load_signal_range1.signal_id, &b_load_signal_range1.left, &b_load_signal_range1.right); push(*id, &mut sigs) }, Insn::BranchIfSignalFalse(id, _, _) => push(*id, &mut sigs), Insn::NbaAssign(id, ..) => push(*id, &mut sigs), Insn::NbaAssignConst(b_nba_assign_const2) => { let (id, _, _) = (&b_nba_assign_const2.signal_id, &b_nba_assign_const2.val, &b_nba_assign_const2.width); push(*id, &mut sigs) }, Insn::NbaAssignRange(b_nba_assign_range2) => { let (id, _, _, _) = (&b_nba_assign_range2.signal_id, &b_nba_assign_range2.hi, &b_nba_assign_range2.lo, &b_nba_assign_range2.value_reg); push(*id, &mut sigs) }, Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn3) => { let (id, _, _, _) = (&b_nba_assign_range_dyn3.signal_id, &b_nba_assign_range_dyn3.hi_reg, &b_nba_assign_range_dyn3.lo_reg, &b_nba_assign_range_dyn3.value_reg); push(*id, &mut sigs) }, Insn::NbaAssignBitDyn(id, ..) => push(*id, &mut sigs), Insn::BlockingAssign(id, ..) => push(*id, &mut sigs), Insn::BlockingAssignRange(b_blocking_assign_range2) => { let (id, _, _, _) = (&b_blocking_assign_range2.signal_id, &b_blocking_assign_range2.hi, &b_blocking_assign_range2.lo, &b_blocking_assign_range2.value_reg); push(*id, &mut sigs) }, Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn3) => { let (id, _, _, _) = (&b_blocking_assign_range_dyn3.signal_id, &b_blocking_assign_range_dyn3.hi_reg, &b_blocking_assign_range_dyn3.lo_reg, &b_blocking_assign_range_dyn3.value_reg); push(*id, &mut sigs) }, Insn::BlockingAssignBitDyn(id, ..) => push(*id, &mut sigs),
            Insn::NbaAssignArrayRead(b_nba_assign_array_read3) => {let (dst, arr, idx, _) = (&b_nba_assign_array_read3.dst_sig, &b_nba_assign_array_read3.array, &b_nba_assign_array_read3.idx_sig, &b_nba_assign_array_read3.width);
                push(*dst, &mut sigs);
                push(*idx, &mut sigs);
                if let super::bytecode::ArrayOperand::Dense { first_id, .. } = arr.as_ref() {
                    sigs.push(*first_id);
                }
            }
            Insn::LoadArrayElem(b_load_array_elem2) => { let (_, arr, _) = (&b_load_array_elem2.dest, &b_load_array_elem2.array, &b_load_array_elem2.index_reg); {
                if let super::bytecode::ArrayOperand::Dense { first_id, .. } = arr.as_ref() {
                    sigs.push(*first_id);
                }
            } }, Insn::NbaAssignArray(b_nba_assign_array1) => { let (arr, _, _, _) = (&b_nba_assign_array1.array, &b_nba_assign_array1.index_reg, &b_nba_assign_array1.value_reg, &b_nba_assign_array1.width); {
                if let super::bytecode::ArrayOperand::Dense { first_id, .. } = arr.as_ref() {
                    sigs.push(*first_id);
                }
            } }, Insn::BlockingAssignArray(b_blocking_assign_array2) => { let (arr, _, _, _) = (&b_blocking_assign_array2.array, &b_blocking_assign_array2.index_reg, &b_blocking_assign_array2.value_reg, &b_blocking_assign_array2.width); {
                if let super::bytecode::ArrayOperand::Dense { first_id, .. } = arr.as_ref() {
                    sigs.push(*first_id);
                }
            } }
            _ => {}
        }
        if sigs.is_empty() {
            return "register-only gate";
        }
        for &id in &sigs {
            if self.signal_real.get(id).copied().unwrap_or(false) {
                return "real-signal";
            }
        }
        for &id in &sigs {
            if self.signal_widths.get(id).copied().unwrap_or(0) > 128 {
                return "signal >128b";
            }
        }
        for &id in &sigs {
            let w = self.signal_widths.get(id).copied().unwrap_or(0);
            if w > 64 {
                return "signal 65..128b";
            }
        }
        for &id in &sigs {
            if self.signal_signed.get(id).copied().unwrap_or(false) {
                return "signed-signal";
            }
        }
        "other (reg width/shape)"
    }

    pub(super) fn block_signals_fit_u64(&self, cb: &super::bytecode::CompiledBlock) -> bool {
        self.block_signals_fit_u64_with(cb, false)
    }

    /// `block_signals_fit_u64` for a backend with real typing (the cranelift
    /// JIT, through `jit_real`): a real signal read or written whole, and a
    /// real constant, are left for that typing to accept or refuse instead
    /// of refusing the block here. Part-selects of a real, and every other
    /// rule, are unchanged.
    pub(super) fn block_signals_fit_u64_with(
        &self,
        cb: &super::bytecode::CompiledBlock,
        allow_real: bool,
    ) -> bool {
        use super::bytecode::Insn;
        // §PACKED_MEM pre-pass: cells of a PACKED array live in the arena
        // above `PACKED_BASE`. The JIT and AOT bridges now accept full 64-bit
        // signal IDs (`u64`) and dispatch `is_packed_id(id)` to `self.packed`,
        // so packed arrays whose element width fits in `u64` (`<= 64` bits) are
        // eligible for native compilation; wide (`> 64`-bit) packed arrays and
        // `BlockingAssignArrayRange` (not lowered in JIT/AOT) still fall back.
        for insn in &cb.instructions {
            if matches!(insn, Insn::BlockingAssignArrayRange(..)) {
                return false;
            }
            let arr = match insn {
                Insn::LoadArrayElem(b_load_array_elem3) => { let (_, a, _) = (&b_load_array_elem3.dest, &b_load_array_elem3.array, &b_load_array_elem3.index_reg); Some(a) }, Insn::NbaAssignArray(b_nba_assign_array2) => { let (a, _, _, _) = (&b_nba_assign_array2.array, &b_nba_assign_array2.index_reg, &b_nba_assign_array2.value_reg, &b_nba_assign_array2.width); Some(a) }, Insn::BlockingAssignArray(b_blocking_assign_array3) => { let (a, _, _, _) = (&b_blocking_assign_array3.array, &b_blocking_assign_array3.index_reg, &b_blocking_assign_array3.value_reg, &b_blocking_assign_array3.width); Some(a) }, Insn::NbaAssignArrayRange(b_nba_assign_array_range1) => { let (a, _, _, _, _) = (&b_nba_assign_array_range1.array, &b_nba_assign_array_range1.index_reg, &b_nba_assign_array_range1.hi_reg, &b_nba_assign_array_range1.lo_reg, &b_nba_assign_array_range1.value_reg); Some(a) }, Insn::NbaAssignArrayRead(b_nba_assign_array_read4) => { let (_, a, _, _) = (&b_nba_assign_array_read4.dst_sig, &b_nba_assign_array_read4.array, &b_nba_assign_array_read4.idx_sig, &b_nba_assign_array_read4.width); Some(a) },
                _ => None,
            };
            if let Some(a) = arr {
                if let super::bytecode::ArrayOperand::Dense { first_id, .. } = a.as_ref() {
                    if is_packed_id(*first_id) && self.packed.width(*first_id) > 64 {
                        return false;
                    }
                }
            }
        }
        for insn in &cb.instructions {
            let sig_id = match insn {
                Insn::LoadSignal(_, id) => Some(*id), Insn::LoadSignalSigned(_, id) => Some(*id), Insn::NbaAssign(id, ..) => Some(*id), Insn::NbaAssignConst(b_nba_assign_const3) => { let (id, _, _) = (&b_nba_assign_const3.signal_id, &b_nba_assign_const3.val, &b_nba_assign_const3.width); Some(*id) }, Insn::BranchIfSignalFalse(id, _, _) => Some(*id), Insn::NbaAssignRangeDyn(b_nba_assign_range_dyn4) => { let (id, _, _, _) = (&b_nba_assign_range_dyn4.signal_id, &b_nba_assign_range_dyn4.hi_reg, &b_nba_assign_range_dyn4.lo_reg, &b_nba_assign_range_dyn4.value_reg); Some(*id) }, Insn::BlockingAssign(id, ..) => Some(*id), Insn::BlockingAssignRangeDyn(b_blocking_assign_range_dyn4) => { let (id, _, _, _) = (&b_blocking_assign_range_dyn4.signal_id, &b_blocking_assign_range_dyn4.hi_reg, &b_blocking_assign_range_dyn4.lo_reg, &b_blocking_assign_range_dyn4.value_reg); Some(*id) }, Insn::NbaAssignArrayRead(b_nba_assign_array_read5) => { let (id, _, _, _) = (&b_nba_assign_array_read5.dst_sig, &b_nba_assign_array_read5.array, &b_nba_assign_array_read5.idx_sig, &b_nba_assign_array_read5.width); Some(*id) },
                // Single-bit accesses tolerate a wide signal. Reads: bits
                // < 64 come off the inline plane's low word (maintained for
                // ALL ids, wide included), bits >= 64 go through the slice
                // bridge. Writes: both BitDyn forms move exactly one bit
                // through the range/bit bridges, whose per-bit fallback
                // handles any width (dyn RANGE writes stay gated — a runtime
                // span over 64 bits cannot ride a u64 register).
                // Real-typed signals stay rejected (planes are ints).
                Insn::NbaAssignBitDyn(id, ..) => {
                    if self
                        .signal_table
                        .get(*id as usize)
                        .map(|v| v.is_real)
                        .unwrap_or(false)
                    {
                        return false;
                    }
                    None
                }, Insn::BlockingAssignBitDyn(id, ..) => {
                    if self
                        .signal_table
                        .get(*id as usize)
                        .map(|v| v.is_real)
                        .unwrap_or(false)
                    {
                        return false;
                    }
                    None
                }, Insn::LoadSignalBit(_, id, _) => {
                    if self
                        .signal_table
                        .get(*id as usize)
                        .map(|v| v.is_real)
                        .unwrap_or(false)
                    {
                        return false;
                    }
                    None
                }
                // Dense-array element access in the JIT computes the element
                // id arithmetically; the first element's decl stands for all,
                // so gating on it gates the whole span.
                Insn::LoadArrayElem(b_load_array_elem4) => { let (_, arr, _) = (&b_load_array_elem4.dest, &b_load_array_elem4.array, &b_load_array_elem4.index_reg); match arr.as_ref() {
                    super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                        if is_packed_id(*first_id) {
                            if self.packed.width(*first_id) > 64 {
                                return false;
                            }
                            None
                        } else {
                            Some(*first_id as u32)
                        }
                    }
                    _ => None,
                } }, Insn::BlockingAssignArray(b_blocking_assign_array4) => { let (arr, _, _, _) = (&b_blocking_assign_array4.array, &b_blocking_assign_array4.index_reg, &b_blocking_assign_array4.value_reg, &b_blocking_assign_array4.width); match arr.as_ref() {
                    super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                        if is_packed_id(*first_id) {
                            if self.packed.width(*first_id) > 64 {
                                return false;
                            }
                            None
                        } else {
                            Some(*first_id as u32)
                        }
                    }
                    _ => None,
                } }, Insn::NbaAssignArray(b_nba_assign_array3) => { let (arr, _, _, _) = (&b_nba_assign_array3.array, &b_nba_assign_array3.index_reg, &b_nba_assign_array3.value_reg, &b_nba_assign_array3.width); match arr.as_ref() {
                    super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                        if is_packed_id(*first_id) {
                            if self.packed.width(*first_id) > 64 {
                                return false;
                            }
                            None
                        } else {
                            Some(*first_id as u32)
                        }
                    }
                    _ => None,
                } },
                // STATIC-bound slice access tolerates a wide signal: the
                // slice bridges move only the addressed <= 64-bit window.
                // Whole-value and dynamic-bound forms above stay gated;
                // real-typed signals are still rejected (planes are ints).
                Insn::LoadSignalRange(b_load_signal_range2) => {let (_, id, l, r) = (&b_load_signal_range2.dest, &b_load_signal_range2.signal_id, &b_load_signal_range2.left, &b_load_signal_range2.right);
                    if l.abs_diff(*r) + 1 > 64
                        || self
                            .signal_table
                            .get(*id as usize)
                            .map(|v| v.is_real)
                            .unwrap_or(false)
                    {
                        return false;
                    }
                    None
                }
                Insn::BlockingAssignRange(b_blocking_assign_range3) => { let (id, hi, lo, _) = (&b_blocking_assign_range3.signal_id, &b_blocking_assign_range3.hi, &b_blocking_assign_range3.lo, &b_blocking_assign_range3.value_reg); {
                    if hi.abs_diff(*lo) + 1 > 64
                        || self
                            .signal_table
                            .get(*id as usize)
                            .map(|v| v.is_real)
                            .unwrap_or(false)
                    {
                        return false;
                    }
                    None
                } }, Insn::NbaAssignRange(b_nba_assign_range3) => { let (id, hi, lo, _) = (&b_nba_assign_range3.signal_id, &b_nba_assign_range3.hi, &b_nba_assign_range3.lo, &b_nba_assign_range3.value_reg); {
                    if hi.abs_diff(*lo) + 1 > 64
                        || self
                            .signal_table
                            .get(*id as usize)
                            .map(|v| v.is_real)
                            .unwrap_or(false)
                    {
                        return false;
                    }
                    None
                } }
                _ => None,
            };
            if let Some(id) = sig_id {
                let id = id as usize;
                if id < self.signal_widths.len() && self.signal_widths[id] > 64 {
                    return false;
                }
                // §5 real-valued signals: the register file moves raw bit
                // patterns, so f64 payloads would go through integer ops —
                // unless the backend types registers (`allow_real`) and the
                // access is a whole-value load or blocking store.
                let typed_access = allow_real
                    && matches!(
                        insn,
                        Insn::LoadSignal(..)
                            | Insn::LoadSignalSigned(..)
                            | Insn::BlockingAssign(..)
                            | Insn::NbaAssign(..)
                    );
                if !typed_access
                    && self
                    .signal_table
                    .get(id)
                    .map(|v| v.is_real)
                    .unwrap_or(false)
                {
                    return false;
                }
            }
            // §5.7.1 unbased-unsized fills ('1/'0/'x) replicate to the width
            // of their CONSUMING context, and §5 real literals carry f64
            // payloads — both are `Value` behaviors the register file cannot
            // express. Of a constant wider than 64 bits (a struct parameter,
            // §6.20.2) a register keeps the low 64 bits only. Blocks carrying
            // any of these fall back to the interpreter.
            if let Insn::LoadConst(_, v) = insn {
                if v.is_fill || v.width > 64 || (v.is_real && !allow_real) {
                    return false;
                }
            }
            if let Insn::NbaAssignConst(bx) = insn {
                if bx.val.is_fill || bx.val.is_real || bx.val.width > 64 {
                    return false;
                }
            }
            // The fused array-read's INDEX is a signal the bridges load as
            // u64; its element span is gated via the Dense arm above, and
            // the destination via the id arm.
            if let Insn::NbaAssignArrayRead(bx) = insn {
                let (arr, idx_sig) = (&bx.array, &bx.idx_sig);
                let i = *idx_sig as usize;
                if i < self.signal_widths.len() && self.signal_widths[i] > 64 {
                    return false;
                }
                match arr.as_ref() {
                    super::bytecode::ArrayOperand::Dense { first_id, .. } => {
                        let f = *first_id;
                        if is_packed_id(f) {
                            if self.packed.width(f) > 64 {
                                return false;
                            }
                        } else {
                            if f < self.signal_widths.len() && self.signal_widths[f] > 64 {
                                return false;
                            }
                            if self.signal_table.get(f).map(|v| v.is_real).unwrap_or(false) {
                                return false;
                            }
                        }
                    }
                    _ => return false,
                }
            }
            // Same constant, just folded into the ALU op that consumes it —
            // the peephole moves the `Value` out of the `LoadConst` and into
            // `BinOpConst` or `CmpBranchConst`, where the LoadConst check
            // no longer sees it. JIT codegen accepts embedded constants, so
            // validate their width and value kind before native lowering.
            if let Insn::BinOpConst(bx) = insn {
                if bx.val.is_fill || (bx.val.is_real && !allow_real) || bx.val.width > 64 {
                    return false;
                }
            }
            if let Insn::CmpBranchConst(bx) = insn {
                if bx.val.is_fill || (bx.val.is_real && !allow_real) || bx.val.width > 64 {
                    return false;
                }
            }
        }
        true
    }

    /// JIT bridge: read `signal_table[id]` as a raw `u64` of val_bits.
    /// For 4-state (X/Z) values we still return a best-effort bit
    /// pattern (the val_bits directly) — the JIT'd block will compute
    /// on garbage but the caller re-runs the block via the interpreter
    /// afterwards if any X/Z is in play. (Phase-1 MVP: no XZ tracking
    /// in JIT code; we rely on post-execution fallback semantics which
    /// are fine for c910 post-reset where all signals are determinate.)
    ///
    /// **Width contract:** caller must ensure `signal_widths[id] <= 64`.
    /// `block_signals_fit_u64` is the pre-JIT gate that guarantees this.
    #[inline]
    pub(crate) fn jit_load_signal(&self, id: usize) -> u64 {
        if is_packed_id(id) {
            return self.packed.raw(id).0;
        }
        if id >= self.signal_table.len() {
            return 0;
        }
        debug_assert!(
            self.signal_widths[id] <= 64,
            "jit_load_signal called on wide signal id={} width={}",
            id,
            self.signal_widths[id],
        );
        // Raw val plane, NOT `to_u64()`: to_u64 zeroes bits under X/Z, so a
        // Z bit (val=1, xz=1) entered JIT registers canonicalized to X and
        // came back out corrupted through plane-preserving insns (Concat,
        // CaseEq, stores). Every 4-state op table computes known-1 as
        // `v & ~x`, and truthiness consumers mask the same way, so the raw
        // plane is the correct feed.
        self.signal_table[id].raw_bits_fast().0
    }

    /// Packed ELEMENT width of a declared type for the AST layer: direct
    /// packed-of-packed shapes resolve structurally; a bare typedef name
    /// resolves through the elaborator's typedef elem table.
    pub(super) fn ast_decl_elem_width(&self, dt: &crate::ast::types::DataType) -> Option<u32> {
        if let Some(ew) = super::elaborate::packed_inner_elem_width(
            dt,
            &self.module.parameters,
            &self.module.typedefs,
        ) {
            return Some(ew);
        }
        if let crate::ast::types::DataType::TypeReference {
            name, dimensions, ..
        } = dt
        {
            if dimensions.is_empty() {
                return self
                    .module
                    .typedef_elem_widths
                    .get(&name.name.name)
                    .copied();
            }
        }
        None
    }

    /// Re-sync the SoA plane mirror + has_xz for one signal after an
    /// in-place mutation that bypassed `write_sig!` (raw-bit fast paths,
    /// set_bit/splice paths, UDP bit writes, direct table stores). Cheap:
    /// two u64 stores + one byte.
    #[inline(always)]
    pub(crate) fn sync_mirror(&mut self, id: usize) {
        if self.signal_inline_bits.is_empty() {
            return;
        }
        if let Some(slot) = self.signal_inline_bits.get_mut(id) {
            let (v, x) = self.signal_table[id].raw_bits_fast();
            *slot = [v, x];
            if let Some(hx) = self.signal_has_xz.get_mut(id) {
                *hx = if self.signal_table[id].has_xz() { 1 } else { 0 };
            }
        }
    }

    /// JIT bridge target: execute one AST fallback statement with the
    /// owning block's scope hint applied, mirroring the interpreter path's
    /// timescale/%m/name-resolution setup around fallback-bearing blocks.
    pub(crate) fn jit_exec_fallback_stmt(
        &mut self,
        stmt: &crate::ast::stmt::Statement,
        hint: Option<&str>,
    ) -> bool {
        let saved_ts = self.timescale_scope_override.take();
        // §20.3.1, §20.3.3: comb dispatch explicitly selects top with "".
        // The native name hint omits top; retain that opt-in time scope.
        // Other callers keep the existing nullable-hint behavior.
        self.timescale_scope_override = hint
            .map(|h| h.to_string())
            .or_else(|| saved_ts.as_ref().filter(|scope| scope.is_empty()).cloned());
        // `%m` wants the instance-relative scope the interpreter's edge path
        // records; a root block's hint is the top module's name.
        let m_scope = hint.map(|h| self.instance_relative_scope(h));
        self.set_m_block_scope(m_scope.as_deref());
        let saved_hint = {
            let prev = self.name_resolve_hint.borrow().clone();
            if let Some(sc) = hint {
                *self.name_resolve_hint.borrow_mut() = Some(sc.to_string());
            }
            prev
        };
        self.exec_statement(stmt);
        *self.name_resolve_hint.borrow_mut() = saved_hint;
        self.timescale_scope_override = saved_ts;
        self.finished
    }

    /// JIT bridge: both planes in one call (see `xezim_jit_load_signal2`).
    #[inline]
    pub(crate) fn jit_load_signal2(&self, id: usize) -> (u64, u64) {
        if is_packed_id(id) {
            let (v, x, _) = self.packed.raw(id);
            return (v, x);
        }
        if id >= self.signal_table.len() {
            return (0, 0);
        }
        self.signal_table[id].raw_bits_fast()
    }

    /// JIT bridge: read a bit-slice [lo +: w] of a signal of ANY width as
    /// u64 planes (w <= 64). The wide-signal escape hatch for
    /// `LoadSignalRange` — whole-value loads stay gated to <= 64 bits.
    #[inline]
    pub(crate) fn jit_load_signal_slice(&self, id: usize, lo: u32, w: u32) -> u64 {
        self.signal_table
            .get(id)
            .filter(|v| lo < v.width)
            .map_or(0, |v| v.slice_bits_swar(lo as usize, w as usize).0)
    }
}
