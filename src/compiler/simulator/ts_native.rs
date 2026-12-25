//! Native two-state bodies (`XEZIM_TS_JIT=1`, jit feature): the run-time
//! side of `ts_jit`. Edge blocks and comb entries whose stream the
//! two-state executor runs get a native body once they are hot; the body is
//! tried first and, on any bail, the executor runs the same activation as it
//! would without native code.

use super::*;
use crate::compiler::ts_jit::enabled::{TsJitFn, TsJitModule};

/// Flag bit of a `ts_native_queue` entry naming a comb entry (edge-block
/// indices stay below it).
pub(super) const TS_NATIVE_COMB: u32 = 1 << 31;

/// Consecutive bails after which a block's native body is dropped (a block
/// that keeps reading x would otherwise pay native code and the executor on
/// every activation).
const TS_NATIVE_BAIL_LIMIT: u8 = 16;

/// Executed loop instructions per stream instruction after which an edge
/// block is compiled (`ts_native_loop_hot`).
const TS_NATIVE_LOOP_WORK_PER_INSN: u64 = 8192;

impl Simulator {
    // ---- helpers native code calls ----

    /// `TsInsn::SaveSig`, as the executor's arm.
    pub(crate) fn ts_native_save(&mut self, sig: u32) {
        let (v, x) = self.signal_table[sig as usize].raw_bits();
        self.ts_save_list.push((sig, v, x));
    }

    /// `TsInsn::BitStoreNbaDyn` with the index already range-checked.
    pub(crate) fn ts_native_bit_store_nba(&mut self, id: u32, idx: u32, bit: u64) {
        self.ts_bit_store_nba(id as usize, idx, bit);
    }

    /// `TsInsn::FStoreNba`, as the executor's arm: the register's real is
    /// queued as it is; the commit fits it to the variable.
    pub(crate) fn ts_native_fstore_nba(&mut self, id: u32, bits: u64) {
        let v = Value::from_f64(f64::from_bits(bits));
        self.ts_store_nba_val(id as usize, v);
    }

    /// `TsInsn::RealTime` (`kind` 0) and `TimeInt` (1, unmasked), as the
    /// executor's arms: a comb entry's scope is installed around the read.
    pub(crate) fn ts_native_time(&mut self, kind: u32) -> u64 {
        let saved = self.ts_fallback_enter();
        let r = if kind == 0 {
            self.time_in_current_unit().to_bits()
        } else {
            self.rounded_time_in_current_unit()
        };
        self.ts_fallback_exit(saved);
        r
    }

    /// `TsInsn::Fallback`, as the executor's arm; true when the statement
    /// finished the simulation.
    pub(crate) fn ts_native_fallback(&mut self, st: &crate::ast::stmt::Statement) -> u32 {
        self.prof_fallback_insns += 1;
        let saved = self.ts_fallback_enter();
        self.exec_statement(st);
        self.ts_fallback_exit(saved);
        u32::from(self.finished)
    }

    /// `TsInsn::DelayNba`, as the executor's arm:
    /// the values the VM's registers would hold, scheduled when the run
    /// completes (`ts_finish_dnba`).
    pub(crate) fn ts_native_delay_nba(
        &mut self,
        p: &super::bytecode::TsDelayNba,
        val: u64,
        delay: u64,
    ) -> u32 {
        let mk = |bits: u64, (_, w, sg, real): (u16, u32, bool, bool)| {
            if real {
                Value::from_f64(f64::from_bits(bits))
            } else {
                let mut v = Value::from_u64(bits, w);
                v.is_signed = sg;
                v
            }
        };
        let (v, d) = (mk(val, p.val), mk(delay, p.delay));
        if p.strict && self.ts_dnba_delay_is_zero(&p.data, &d) {
            return 1;
        }
        self.ts_dnba.push((p.data.clone(), v, d));
        0
    }

    // ---- dispatch ----

    /// The guards the two-state executor applies before running a stream,
    /// plus the one native code adds: a sticky deposit can change a value
    /// after its store, which the native body's reuse of a stored value
    /// does not see.
    #[inline]
    fn ts_native_guard(&self, ts: Option<&TsSlot>) -> bool {
        if self.warn_x || !self.sticky_net_deposits.is_empty() {
            return false;
        }
        if !self.forced_signals.is_empty() {
            match ts {
                Some(TsSlot::Yes(ts)) if !self.ts_writes_forced(ts) => {}
                _ => return false,
            }
        }
        true
    }

    /// The bookkeeping `ts_store` / `ts_store_real` do after writing a
    /// changed value in place (not in direct mode), for a native store
    /// that wrote the planes and the mirror itself (`xezim_tsjit_flush`).
    pub(crate) fn ts_native_note_store(&mut self, id: usize, changed: u64) {
        if !self.dirty_signals[id] {
            self.dirty_signals[id] = true;
            self.dirty_list.push(id);
            self.dirty_any = true;
        }
        self.table_modified = true;
        self.after_signal_write_premirrored_masked(id, changed);
    }

    /// Whether native stores may write in place and defer their
    /// bookkeeping to one pass per changed signal at the end of the call
    /// (`TsNativeCtx::gate`). Within one call that bookkeeping is a set of
    /// marks (the dirty list and edge records in first-change order, armed
    /// readers and writers, waiter notes, the VCD mark) whose result does
    /// not depend on how many times a signal changed, unless something
    /// counts or reports each change: a value trace, value-change
    /// callbacks, the generations of expression-backed procedural
    /// assignments, the arming census. Forced and sticky-deposit targets
    /// and shortreal rounding need the executor's store. Direct mode (comb
    /// entries) keeps one write record per store run, so it stores through
    /// the executor too.
    fn ts_native_store_gate(&self) -> u64 {
        (!self.ts_direct_writes
            && self.forced_signals.is_empty()
            && self.sticky_net_deposits.is_empty()
            && self.shortreal_signals.is_empty()
            && self.value_trace_ids.is_none()
            && self.dpi_value_change_cbs.is_empty()
            && self.active_force_exprs.is_empty()
            && self.proc_assign_exprs.is_empty()
            && self.arm_census.is_none()) as u64
    }

    /// Fill `TsNativeCtx` before a native call.
    #[inline]
    fn ts_native_ctx_refresh(&mut self) {
        let gate = self.ts_native_store_gate();
        let c = &mut *self.ts_native_ctx;
        c.gate = gate;
        c.signed = self.signal_signed.as_ptr() as u64;
        c.mirror = self.signal_inline_bits.as_ptr() as u64;
        c.mirror_len = self.signal_inline_bits.len() as u64;
        c.has_xz = self.signal_has_xz.as_ptr() as u64;
        c.has_xz_len = self.signal_has_xz.len() as u64;
    }

    /// Run edge block `idx`'s native body. True when it completed; false
    /// when the caller must run the block as it would without native code
    /// (state is then as before the call, as after an executor bail).
    pub(super) fn ts_native_edge_run(&mut self, idx: usize, f: TsJitFn, off: u32) -> bool {
        if !self.ts_native_guard(self.ts_edge.get(idx)) {
            return false;
        }
        self.ts_exec_aborted = false;
        self.ts_last_xbail = false;
        self.ts_cur_eidx = u32::MAX;
        let save_base = self.ts_save_list.len();
        self.ts_native_ctx_refresh();
        let sp: *mut u8 = self as *mut Self as *mut u8;
        let tp: *const u8 = self.signal_table.as_ptr() as *const u8;
        let mp: *const u64 = unsafe { self.ts_native_map.as_ptr().add(off as usize) };
        let rc = unsafe { f(sp, tp, mp) };
        if !self.ts_dnba.is_empty() {
            self.ts_finish_dnba(rc == 0);
        }
        if rc == 0 {
            self.ts_save_list.truncate(save_base);
            self.prof_ts_evals += 1;
            self.prof_ts_native_evals += 1;
            if let Some(n) = self.ts_native_edge_bails.get_mut(idx) {
                *n = 0;
            }
            return true;
        }
        self.ts_restore_saved(save_base);
        self.prof_ts_native_bails += 1;
        if idx >= self.ts_native_edge_bails.len() {
            self.ts_native_edge_bails.resize(idx + 1, 0);
        }
        self.ts_native_edge_bails[idx] += 1;
        if self.ts_native_edge_bails[idx] >= TS_NATIVE_BAIL_LIMIT {
            self.ts_native_edge[idx] = None;
        }
        false
    }

    /// Run comb entry `eidx`'s native body; same contract as
    /// `ts_native_edge_run`. A bail keeps the entry's write records (the
    /// executor's re-run finds the stores it repeats unchanged).
    pub(super) fn ts_native_comb_run(
        &mut self,
        eidx: usize,
        f: TsJitFn,
        off: u32,
        dep_edges: &mut [DepEdge],
    ) -> bool {
        // The executor's run after a refusal or bail starts from no write
        // records but the native stores'.
        self.ts_rec_n = 0;
        if !self.ts_native_guard(self.ts_comb.get(eidx)) {
            return false;
        }
        self.ts_exec_aborted = false;
        self.ts_cur_eidx = eidx as u32;
        let save_base = self.ts_save_list.len();
        let sp: *mut u8 = self as *mut Self as *mut u8;
        let tp: *const u8 = self.signal_table.as_ptr() as *const u8;
        let mp: *const u64 = unsafe { self.ts_native_map.as_ptr().add(off as usize) };
        self.ts_direct_writes = true;
        // The pointers stay valid for the header loads; the gate is shut.
        self.ts_native_ctx_refresh();
        let rc = unsafe { f(sp, tp, mp) };
        if !self.ts_dnba.is_empty() {
            self.ts_finish_dnba(rc == 0);
        }
        if rc == 0 {
            self.ts_direct_writes = false;
            self.ts_save_list.truncate(save_base);
            self.prof_ts_evals += 1;
            self.prof_ts_native_evals += 1;
            // The executor's success epilogue for a control-flow stream.
            let kind = self.ts_hdr.get(eidx).map(|h| h.kind()).unwrap_or(0);
            if matches!(kind, 2..=4) && !self.case_ctl.is_empty() {
                self.case_ctl_update(eidx, dep_edges);
            }
            if let Some(n) = self.ts_native_comb_bails.get_mut(eidx) {
                *n = 0;
            }
            return true;
        }
        self.ts_restore_saved(save_base);
        self.ts_direct_writes = false;
        self.prof_ts_native_bails += 1;
        if eidx >= self.ts_native_comb_bails.len() {
            self.ts_native_comb_bails.resize(eidx + 1, 0);
        }
        self.ts_native_comb_bails[eidx] += 1;
        if self.ts_native_comb_bails[eidx] >= TS_NATIVE_BAIL_LIMIT {
            self.ts_jit_fns[eidx] = None;
        }
        false
    }

    // ---- on-demand compilation ----

    /// One activation of edge block `idx` off native code; queues it once
    /// it has run `ts_jit_hot` times.
    #[inline]
    pub(super) fn ts_native_note_edge(&mut self, idx: usize) {
        if idx >= self.ts_native_edge_evals.len() {
            self.ts_native_edge_evals.resize(idx + 1, 0);
        }
        let c = self.ts_native_edge_evals[idx];
        if c == u32::MAX {
            return;
        }
        let c = c + 1;
        self.ts_native_edge_evals[idx] = c;
        if c >= self.ts_jit_hot
            && (c as usize >= self.ts_native_min_evals(self.ts_edge.get(idx))
                || self.ts_native_loop_hot(idx))
        {
            // Not lowered yet (the executor lowers on the first run): look
            // again on the next activation.
            if matches!(self.ts_edge.get(idx), None | Some(TsSlot::Untried)) {
                return;
            }
            // Queued once: the counter parks at its ceiling.
            self.ts_native_edge_evals[idx] = u32::MAX;
            if self.ts_native_edge_eligible(idx) {
                self.ts_native_queue.push(idx as u32);
            } else if std::env::var_os("XEZIM_JIT_VERBOSE").is_some() {
                eprintln!("[TS-JIT] edge#{idx} hot, not a plain two-state stream");
            }
        }
    }

    /// After an executor run of edge block `idx` that started with
    /// `ts_loop_work` at `w0`: add the loop work it did to the block's
    /// count.
    #[inline]
    pub(super) fn ts_native_note_edge_work(&mut self, idx: usize, w0: u64) {
        let dw = self.ts_loop_work.wrapping_sub(w0);
        if dw == 0 || !self.ts_jit_on {
            return;
        }
        if idx >= self.ts_native_edge_work.len() {
            self.ts_native_edge_work.resize(idx + 1, 0);
        }
        self.ts_native_edge_work[idx] = self.ts_native_edge_work[idx].saturating_add(dw);
    }

    /// Has edge block `idx` run enough loop work on the executor to pay for
    /// compiling its stream? An activation of a block with long loops runs
    /// many times its stream's length, which the activation count
    /// (`ts_native_min_evals`) does not see. Compiling costs about 10 to 40
    /// microseconds per stream instruction and native code saves about 1 to
    /// 2 nanoseconds per executed one, so the bar is
    /// `TS_NATIVE_LOOP_WORK_PER_INSN` executed loop instructions per stream
    /// instruction (unless `XEZIM_TS_JIT_HOT` sets the count).
    fn ts_native_loop_hot(&self, idx: usize) -> bool {
        let Some(TsSlot::Yes(ts)) = self.ts_edge.get(idx) else {
            return false;
        };
        self.ts_jit_hot_scaled
            && self.ts_native_edge_work.get(idx).copied().unwrap_or(0)
                >= (ts.insns.len() as u64).saturating_mul(TS_NATIVE_LOOP_WORK_PER_INSN)
    }

    /// One executor evaluation of comb entry `eidx`.
    #[inline]
    pub(super) fn ts_native_note_comb(&mut self, eidx: usize) {
        if self.ts_jit_evals.len() <= eidx {
            self.ts_jit_evals.resize(eidx + 1, 0);
        }
        let c = self.ts_jit_evals[eidx];
        if c == u32::MAX {
            return;
        }
        let c = c + 1;
        self.ts_jit_evals[eidx] = c;
        if c >= self.ts_jit_hot && c as usize >= self.ts_native_min_evals(self.ts_comb.get(eidx)) {
            if matches!(self.ts_comb.get(eidx), None | Some(TsSlot::Untried)) {
                return;
            }
            self.ts_jit_evals[eidx] = u32::MAX;
            if self.ts_native_comb_eligible(eidx) {
                self.ts_native_queue.push(eidx as u32 | TS_NATIVE_COMB);
            } else if std::env::var_os("XEZIM_JIT_VERBOSE").is_some() {
                eprintln!("[TS-JIT] comb#{eidx} hot, not a plain two-state stream");
            }
        }
    }

    /// Activations a stream runs on the executor before it is compiled,
    /// unless `XEZIM_TS_JIT_HOT` sets the count: at least 32 per instruction. Compiling costs time in proportion to
    /// the whole stream (about 20 to 40 microseconds per instruction),
    /// while an activation saves time only on the path it takes, so a short
    /// run of a long block (a few thousand wakes of a 2,000-instruction
    /// block) never pays it back.
    #[inline]
    fn ts_native_min_evals(&self, slot: Option<&TsSlot>) -> usize {
        match slot {
            Some(TsSlot::Yes(ts)) if self.ts_jit_hot_scaled => ts.insns.len().saturating_mul(32),
            _ => 0,
        }
    }

    /// An edge block whose stream the plain executors run (no wide
    /// registers, no process waits).
    pub(super) fn ts_native_edge_eligible(&self, idx: usize) -> bool {
        let kind = self.ts_edge_hdr.get(idx).map(|h| h.kind()).unwrap_or(0);
        matches!(kind, 0..=2)
            && matches!(self.ts_edge.get(idx), Some(TsSlot::Yes(ts)) if !ts.has_wide && !ts.has_wait)
    }

    /// A comb entry the plain executors run: not a special arena shape
    /// (those also steer the dynamic edge masks), no `TsCtl`.
    pub(super) fn ts_native_comb_eligible(&self, eidx: usize) -> bool {
        let kind = self.ts_hdr.get(eidx).map(|h| h.kind()).unwrap_or(0);
        matches!(kind, 0..=2)
            && self.ts_ctl_by_entry.get(eidx).copied().unwrap_or(u32::MAX) == u32::MAX
            && matches!(self.ts_comb.get(eidx), Some(TsSlot::Yes(ts)) if !ts.has_wide && !ts.has_wait)
    }

    /// Compile the queued hot streams as one batch (end of a time slot, no
    /// block running) and install their bodies.
    #[cold]
    #[inline(never)]
    pub(super) fn ts_native_compile_hot(&mut self) {
        let queue = std::mem::take(&mut self.ts_native_queue);
        if self.ts_jit.is_none() {
            self.ts_jit = TsJitModule::new(&*self.ts_native_ctx).map(Box::new);
            if self.ts_jit.is_none() {
                self.ts_jit_on = false;
                return;
            }
        }
        let mut streams: Vec<(u32, std::sync::Arc<super::bytecode::TwoStateBlock>)> =
            Vec::with_capacity(queue.len());
        for q in queue {
            let slot = if q & TS_NATIVE_COMB != 0 {
                self.ts_comb.get((q & !TS_NATIVE_COMB) as usize)
            } else {
                self.ts_edge.get(q as usize)
            };
            if let Some(TsSlot::Yes(ts)) = slot {
                streams.push((q, std::sync::Arc::clone(ts)));
            }
        }
        let items: Vec<(u32, &[super::bytecode::TsInsn], u32)> = streams
            .iter()
            .map(|(q, ts)| (*q, &ts.insns[..], ts.num_regs))
            .collect();
        let Some(m) = self.ts_jit.as_mut() else {
            return;
        };
        let t0 = std::time::Instant::now();
        let (out, refused) = m.compile_batch(&items);
        let compile_us = t0.elapsed().as_micros();
        if std::env::var_os("XEZIM_JIT_VERBOSE").is_some() {
            let name = |q: u32| {
                if q & TS_NATIVE_COMB != 0 {
                    format!("comb#{}", q & !TS_NATIVE_COMB)
                } else {
                    format!("edge#{q}")
                }
            };
            for (q, ts) in &streams {
                let ok = out.iter().any(|o| o.0 == *q);
                eprintln!(
                    "[TS-JIT] {} insns={} {}",
                    name(*q),
                    ts.insns.len(),
                    if ok {
                        "native"
                    } else if refused.contains(q) {
                        "refused"
                    } else {
                        "?"
                    }
                );
            }
        }
        for (q, f, map) in out {
            let off = self.ts_native_map.len() as u32;
            self.ts_native_map.extend_from_slice(&map);
            // Keep every slot's map pointer valid even with an empty map.
            self.ts_native_map.push(0);
            if q & TS_NATIVE_COMB != 0 {
                let e = (q & !TS_NATIVE_COMB) as usize;
                if self.ts_jit_fns.len() <= e {
                    self.ts_jit_fns.resize(e + 1, None);
                }
                self.ts_jit_fns[e] = Some((f, off));
            } else {
                let e = q as usize;
                if self.ts_native_edge.len() <= e {
                    self.ts_native_edge.resize(e + 1, None);
                }
                self.ts_native_edge[e] = Some((f, off));
            }
        }
        // An edge block native two-state code refused goes to the
        // four-state JIT's queue when that is on (it waited for this).
        for q in refused {
            if q & TS_NATIVE_COMB == 0 && self.jit_hot_edge.get(q as usize).is_some() {
                self.jit_hot_queue.push(q);
            }
        }
        if std::env::var_os("XEZIM_JIT_VERBOSE").is_some() {
            let m = self.ts_jit.as_ref().unwrap();
            let (sb, sm) = m.shared_bodies();
            eprintln!(
                "[TS-JIT] bodies={} blocks={} rejected={} shared: {} bodies serve {} blocks, code_bytes={} batch_us={}",
                m.compiled, m.blocks, m.rejected, sb, sm, m.code_bytes, compile_us
            );
        }
    }
}
