//! Process state machines and fast delayed always blocks.

use super::*;

impl Simulator {
    /// §3.14.3 delay quantization for a process-FSM WaitDelayReg value —
    /// the register-value half of `delay_value_to_ticks`, without the
    /// pathological-real diagnostics (no source expression at hand).
    pub(in crate::compiler::simulator) fn fsm_delay_ticks(
        &self,
        v: &Value,
        precision_diff: i32,
    ) -> u64 {
        if !v.is_real {
            return Self::quantize_integral_delay_ticks(v.to_u64().unwrap_or(0), precision_diff);
        }
        let f = v.to_f64();
        let raw = if f.is_finite() && f > 0.0 { f } else { 0.0 };
        Self::quantize_delay_ticks(raw, precision_diff)
    }

    /// Roadmap step 13 (XEZIM_AOT=1): compile every process FSM body that
    /// the rustc emitter covers into ONE native dylib and install the fn
    /// pointers. Bodies the emitter rejects (or that touch real-typed /
    /// >64-bit signals) stay on the bytecode executor.
    #[cfg(feature = "jit")]
    pub(in crate::compiler::simulator) fn aot_compile_proc_fsms(&mut self) {
        if self.proc_fsm.is_empty()
            || !std::env::var("XEZIM_AOT")
                .map(|v| v == "1")
                .unwrap_or(false)
            || !std::env::var("XEZIM_JIT")
                .map(|v| v != "0" && !v.is_empty())
                .unwrap_or(false)
        {
            return;
        }
        use super::bytecode::Insn;
        let verbose = std::env::var("XEZIM_JIT_VERBOSE").is_ok();
        let mut names: Vec<(usize, String)> = Vec::new();
        let mut fns_src: Vec<String> = Vec::new();
        let pids: Vec<usize> = self.proc_fsm.keys().copied().collect();
        if verbose {
            eprintln!("[AOT] fsm pass over {} process FSMs", pids.len());
        }
        for pid in pids {
            let f = &self.proc_fsm[&pid];
            // Signal gate only: >64-bit or real-typed signals stay on the
            // bytecode executor (the u64 planes would truncate / misread
            // f64 bit patterns). Real CONSTANTS are fine — `gen_fsm_fn`
            // itself proves a Real tick literal feeds only a delay wait and
            // rejects any other real const (unlike the shared
            // `block_signals_fit_u64`, whose real-const arm would throw the
            // elaboration-quantized delay literals out wholesale).
            let bad_signal = f.compiled.instructions.iter().any(|i| {
                let sig = match i {
                    Insn::LoadSignal(_, sig)
                    | Insn::LoadSignalSigned(_, sig)
                    | Insn::LoadSignalBit(_, sig, _)
                    | Insn::BranchIfSignalFalse(sig, _, _)
                    | Insn::BlockingAssign(sig, _, _)
                    | Insn::BlockingAssignBitDyn(sig, _, _)
                    | Insn::NbaAssign(sig, _, _)
                    | Insn::NbaAssignBitDyn(sig, _, _) => Some(*sig as usize),
                    Insn::LoadSignalRange(b) => Some(b.signal_id as usize),
                    Insn::BlockingAssignRange(b) => Some(b.signal_id as usize),
                    Insn::BlockingAssignRangeDyn(b) => Some(b.signal_id as usize),
                    Insn::NbaAssignConst(b) => Some(b.signal_id as usize),
                    Insn::NbaAssignRange(b) => Some(b.signal_id as usize),
                    Insn::NbaAssignRangeDyn(b) => Some(b.signal_id as usize),
                    Insn::NbaAssignArrayRead(b) => Some(b.dst_sig as usize),
                    Insn::LoadArrayElem(b) => match b.array.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                        _ => None,
                    },
                    Insn::BlockingAssignArray(b) => match b.array.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                        _ => None,
                    },
                    Insn::NbaAssignArray(b) => match b.array.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                        _ => None,
                    },
                    Insn::NbaAssignArrayRange(b) => match b.array.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                        _ => None,
                    },
                    Insn::BlockingAssignArrayRange(b) => match b.array.as_ref() {
                        super::bytecode::ArrayOperand::Dense { first_id, .. } => Some(*first_id),
                        _ => None,
                    },
                    _ => None,
                };
                match sig {
                    Some(id) => {
                        if is_packed_id(id) {
                            self.packed.width(id) > 64
                        } else {
                            self.signal_widths.get(id).copied().unwrap_or(0) > 64
                                || self.signal_real.get(id).copied().unwrap_or(false)
                                || self
                                    .signal_table
                                    .get(id)
                                    .map(|v| v.is_real)
                                    .unwrap_or(false)
                        }
                    }
                    None => false,
                }
            });
            let packed_read = f.compiled.instructions.iter().any(|i| {
                matches!(i, Insn::BlockingAssignArrayRange(..))
                    || matches!(i, Insn::NbaAssignArrayRead(b)
                        if matches!(b.array.as_ref(), super::bytecode::ArrayOperand::Dense { first_id, .. }
                            if is_packed_id(*first_id) && self.packed.width(*first_id) > 64))
            });
            if bad_signal || packed_read {
                if verbose {
                    eprintln!("[AOT-BAIL-FSM] pid={} (signal gate)", pid);
                }
                continue;
            }
            let name = format!("xezim_aot_fsm_{pid}");
            if let Some(src) = super::aot::gen_fsm_fn(
                &name,
                &f.compiled.instructions,
                f.compiled.num_regs,
                &self.signal_widths,
                &self.signal_signed,
            ) {
                names.push((pid, name));
                fns_src.push(src);
            } else if verbose {
                eprintln!("[AOT-BAIL-FSM] pid={}", pid);
            }
        }
        if fns_src.is_empty() {
            return;
        }
        let ordered: Vec<String> = names.iter().map(|(_, n)| n.clone()).collect();
        let src = super::aot::module_source_named(&fns_src, &ordered);
        let planes = (
            self.signal_inline_bits.as_ptr() as u64,
            self.signal_inline_bits.len() as u32,
        );
        if let Some(lib) = super::aot::compile_and_load(&src, verbose, planes) {
            let mut n = 0usize;
            if let Some(api) = lib.api() {
                for (k, (pid, _)) in names.iter().enumerate() {
                    let p = api(k as u32);
                    if !p.is_null() {
                        if let Some(f) = self.proc_fsm.get_mut(pid) {
                            f.native = Some(unsafe {
                                std::mem::transmute::<*mut u8, super::aot::AotFsmFn>(p)
                            });
                            f.native_frame = vec![0u64; 2 * f.compiled.num_regs as usize];
                            n += 1;
                        }
                    }
                }
            } else {
                for (pid, name) in &names {
                    if let Some(fp) = lib.sym_fsm(name) {
                        if let Some(f) = self.proc_fsm.get_mut(pid) {
                            f.native = Some(fp);
                            f.native_frame = vec![0u64; 2 * f.compiled.num_regs as usize];
                            n += 1;
                        }
                    }
                }
            }
            std::mem::forget(lib);
            chatter!("[AOT] process FSMs compiled {}/{}", n, self.proc_fsm.len());
        }
    }

    /// Run a compiled process FSM activation: resume the bytecode at the
    /// frame's pc with the frame's registers, park on the next wait point
    /// (delay -> timing wheel, edge -> event waiter, both with the empty
    /// payload marker), then settle — the same scheduling boundary
    /// `run_fast_delay_always` maintains.
    /// Lower an FSM body to a two-state stream with wait opcodes; None keeps
    /// the body on the four-state VM (wide registers, dynamic delays, any
    /// opcode the lowering declines).
    pub(in crate::compiler::simulator) fn lower_proc_fsm_ts(
        &self,
        cb: &super::bytecode::CompiledBlock,
    ) -> Option<Box<ProcFsmTs>> {
        if std::env::var("XEZIM_PROC_FSM_TS").as_deref() == Ok("0") {
            return None;
        }
        let block = super::bytecode::lower_two_state(
            cb,
            &self.signal_widths,
            &self.signal_signed,
            &self.signal_real,
            &self.array_first_id,
        )?;
        if block.has_wide || !block.has_wait {
            return None;
        }
        let n = block.num_regs as usize;
        Some(Box::new(ProcFsmTs {
            block,
            regs: vec![0; n],
            valid: false,
            snap: vec![0; n],
            fails: 0,
            resumes: 0,
            skip_until: 0,
            scope_free: None,
        }))
    }

    /// Run one wait-to-wait segment of an FSM on the two-state executor.
    /// Returns false when the segment must run on the VM instead (bail,
    /// x-holding registers at the resume point, or back-off); the VM
    /// registers are then the values the segment started from.
    pub(in crate::compiler::simulator) fn run_proc_fsm_ts_segment(
        &mut self,
        f: &mut ProcFsm,
    ) -> bool {
        let Some(ts) = f.ts.as_mut() else {
            return false;
        };
        ts.resumes = ts.resumes.wrapping_add(1);
        if ts.resumes < ts.skip_until {
            return false;
        }
        let vm_pc = f.pc as usize;
        let start = if vm_pc == 0 {
            0
        } else {
            match ts.block.vm_to_ts.get(vm_pc) {
                Some(&t) => t as usize,
                None => return false,
            }
        };
        if !ts.valid {
            // The VM ran the previous segment: import every register the
            // stream defines at this resume point; an x or wide value keeps
            // the segment on the VM.
            if vm_pc != 0 {
                let Some((_, regs)) = ts
                    .block
                    .wait_regs
                    .iter()
                    .find(|(pc, _)| *pc as usize == vm_pc)
                else {
                    return false;
                };
                for &(r, w, _) in regs.iter() {
                    let v = &self.vm_regs[r as usize];
                    if w > 64 || v.has_xz() || v.is_real {
                        return false;
                    }
                    let m = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                    ts.regs[r as usize] = v.to_u64().unwrap_or(0) & m;
                }
            }
            ts.valid = true;
        }
        ts.snap.copy_from_slice(&ts.regs);
        std::mem::swap(&mut self.ts_regs, &mut ts.regs);
        let save_base = self.ts_save_list.len();
        self.ts_cur_eidx = u32::MAX;
        self.fsm_suspend = None;
        let insns: *const [super::bytecode::TsInsn] = &ts.block.insns[..];
        let num_regs = ts.block.num_regs;
        // SAFETY: the stream lives in `f.ts`, which nothing below touches.
        let ok = self.exec_two_state_ctrl_from(unsafe { &*insns }, num_regs, start);
        std::mem::swap(&mut self.ts_regs, &mut ts.regs);
        if ok {
            self.ts_save_list.truncate(save_base);
            ts.fails = 0;
            self.prof_ts_evals += 1;
            // The runner armed the VM's start pc for this segment; nothing
            // consumed it, and `exec_insns` takes it on its next call from
            // ANY caller, so it must not leak into an edge block.
            self.fsm_start_pc = 0;
            return true;
        }
        // Bail: undo the segment's hazard stores, hand the segment-start
        // values to the VM, and back off after repeated failures.
        self.ts_restore_saved(save_base);
        self.ts_xread_bail = false;
        self.ts_exec_aborted = false;
        self.fsm_suspend = None;
        if let Some((_, regs)) = ts
            .block
            .wait_regs
            .iter()
            .find(|(pc, _)| *pc as usize == vm_pc)
        {
            for &(r, w, sg) in regs.iter() {
                let m = if w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                let mut v = Value::from_u64(ts.snap[r as usize] & m, w);
                v.is_signed = sg;
                self.vm_regs[r as usize] = v;
            }
        }
        ts.valid = false;
        ts.fails += 1;
        if ts.fails >= 4 {
            let back = 1u32 << (ts.fails.min(14));
            ts.skip_until = ts.resumes.wrapping_add(back);
        }
        false
    }

    pub(in crate::compiler::simulator) fn run_proc_fsm(&mut self, pid: usize) {
        // The FSM gate admits only system-task statement fallbacks
        // (`$display` and friends); they are the design, not a compile
        // gap, so they must not show up in the edge path's `fallbacks=`
        // coverage statistic.
        let fallbacks_before = self.prof_fallback_insns;
        self.run_proc_fsm_inner(pid);
        self.prof_fallback_insns = fallbacks_before;
    }

    /// Signal-id terms of FSM wait `ix`, resolved on its first suspension and
    /// reused after: re-resolving hashed every term's name again each time
    /// the process parked on its clock. Left uncached while a term names no
    /// signal yet or the wake ranks are not built, so a later suspension
    /// resolves afresh exactly as before.
    pub(in crate::compiler::simulator) fn fsm_wait_terms(
        &mut self,
        f: &mut ProcFsm,
        ix: usize,
    ) -> Vec<SensitivityId> {
        if let Some(terms) = &f.waits[ix].2 {
            return terms.clone();
        }
        let slot = &mut f.waits[ix];
        // §25.9: a term read through a virtual interface names whatever
        // instance the variable holds now, which the process may change
        // between two waits.
        if self.event_follows_handles(&slot.0) {
            let sens = self.event_to_sens(&slot.0);
            return self.resolve_sens_ids(&sens);
        }
        if slot.1.is_none() {
            slot.1 = Some(self.event_to_sens(&slot.0));
        }
        let sens = slot.1.as_deref().unwrap_or_default();
        let terms = self.resolve_sens_ids(sens);
        if terms.len() == sens.len() && self.wake_rank_built {
            slot.2 = Some(terms.clone());
        }
        terms
    }

    pub(in crate::compiler::simulator) fn run_proc_fsm_inner(&mut self, pid: usize) {
        self.current_pid = pid;
        if self.delay_pids.is_empty() || self.delay_pids.remove(&pid).is_none() {
            self.flush_deferred_asserts(pid);
        } else if !self.sva_proc_pending.is_empty() {
            self.sva_proc_pending.retain(|p| p.1 != pid);
        }
        // Same per-process zero-delay guard as `run_process_stmts` /
        // `run_fast_delay_always`: a `#0` wait parks the FSM on the inactive
        // queue, which the scheduler drains inside one delta, so the outer
        // loop's stall counter never sees `initial forever begin #0; ... end`
        // spin — the run_proc_fsm path hung the stall-report test.
        if self.stall_limit > 0 && self.stall_pid_tripped(pid, None) {
            self.event_queue.schedule(self.time, pid, Vec::new().into());
            self.zero_delay_defer_pending = true;
            return;
        }
        let Some(mut f) = self.proc_fsm.remove(&pid) else {
            return;
        };
        if f.regs.len() < f.compiled.num_regs as usize {
            f.regs.resize(f.compiled.num_regs as usize, Value::zero(1));
        }
        let saved_fsm_regs = self.vm_regs.push_vec_frame(&mut f.regs);
        let saved_hint = self.name_resolve_hint.borrow_mut().take();
        if !f.scope.is_empty() {
            let hint = Self::pooled_string(&mut self.hint_string_pool, &f.scope);
            *self.name_resolve_hint.borrow_mut() = Some(hint);
        } else {
            *self.name_resolve_hint.borrow_mut() = saved_hint.clone();
        }
        let pd = *f.precision_diff.get_or_insert_with(|| {
            let (_, prec_exp) = {
                let def = self.current_module_def();
                self.module
                    .module_timescale_exp
                    .get(def)
                    .copied()
                    .unwrap_or((self.module.timeunit_exp, self.module.timeprecision_exp))
            };
            prec_exp - self.tick_exp()
        });
        self.fsm_precision_diff = pd;
        // Roadmap step 13: the native form suspends by RETURNING — no VM
        // registers involved (its own live in `native_frame`).
        #[cfg(feature = "jit")]
        if let Some(nf) = f.native {
            let mut out = [0u64; 4];
            let mut passes = 0u32;
            loop {
                let sim_ptr = self as *mut Self as *mut u8;
                let npc =
                    unsafe { nf(sim_ptr, f.pc, f.native_frame.as_mut_ptr(), out.as_mut_ptr()) };
                match out[0] {
                    1 => {
                        let v = Value::from_u64(out[2] & !out[3], 64);
                        let t = self.fsm_delay_ticks(&v, pd);
                        if self.deferred_asserts.iter().any(|report| report.pid == pid)
                            || self
                                .pending_unique_violations
                                .iter()
                                .any(|(p, _, _, _)| *p == pid)
                        {
                            self.delay_pids.insert(pid, t > 0);
                        }
                        if t == 0 {
                            self.inactive_queue.push((pid, ProcCont::empty()));
                        } else {
                            self.event_queue.schedule(
                                self.time.saturating_add(t),
                                pid,
                                Vec::new().into(),
                            );
                        }
                        f.pc = npc;
                        break;
                    }
                    2 => {
                        let ix = out[1] as usize;
                        let terms = self.fsm_wait_terms(&mut f, ix);
                        let clk = f.wait_is_clocking.get(ix).copied().unwrap_or(false);
                        if clk && self.clocking_event_due_now(&f.waits[ix].0) {
                            self.defer_due_clocking_wait(pid, terms, ProcCont::empty());
                        } else {
                            let w =
                                self.make_event_waiter_resolved(pid, terms, ProcCont::empty(), clk);
                            self.park_event_waiter(w);
                        }
                        f.pc = npc;
                        break;
                    }
                    _ => {
                        if self.finished {
                            break;
                        }
                        if !f.is_always {
                            Self::recycle_string(
                                &mut self.hint_string_pool,
                                self.name_resolve_hint.replace(saved_hint.clone()),
                            );
                            self.settle_combinatorial();
                            return;
                        }
                        f.pc = 0;
                        passes += 1;
                        if passes > 1000 {
                            eprintln!(
                                "[xezim][error] native process FSM (pid {}) looped {}                                  times without a wait — parking it",
                                pid, passes
                            );
                            break;
                        }
                    }
                }
            }
            Self::recycle_string(
                &mut self.hint_string_pool,
                self.name_resolve_hint.replace(saved_hint.clone()),
            );
            self.proc_fsm.insert(pid, f);
            self.settle_combinatorial();
            return;
        }
        self.run_proc_fsm_loop(pid, f, saved_fsm_regs, saved_hint, FsmLoopEntry::Start, 0);
    }

    /// The passes of a process FSM activation, from its first segment to
    /// its next suspension (or the end of an `initial` body), and the
    /// activation's epilogue: the register frame `saved_fsm_regs` returns,
    /// the name hint goes back to `saved_hint`, the FSM is reinserted and
    /// the writes settle. `entry` says how much of the first pass has run
    /// already (`try_resume_proc_fsm_lean`). Inlined into both callers, so
    /// the general path's activation keeps its single body.
    #[inline(always)]
    pub(in crate::compiler::simulator) fn run_proc_fsm_loop(
        &mut self,
        pid: usize,
        mut f: Box<ProcFsm>,
        saved_fsm_regs: Option<super::class_state::VmFrameToken>,
        saved_hint: Option<String>,
        mut entry: FsmLoopEntry,
        mut passes: u32,
    ) {
        // An `always` body that completes without suspending restarts at
        // pc 0; the guard bounds a wait-free pass count so a body whose
        // waits are all branched around cannot livelock the scheduler.
        loop {
            match std::mem::replace(&mut entry, FsmLoopEntry::Start) {
                FsmLoopEntry::Start => {
                    self.fsm_start_pc = f.pc;
                    self.fsm_suspend = None;
                    if self.profile_report {
                        self.prof_cur.store(
                            crate::compiler::prof_sampler::KIND_PROC | pid as u64,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    }
                    self.cur_fsm_writes = f.writes.clone();
                    if !self.run_proc_fsm_ts_segment(&mut f) {
                        self.exec_insns(&f.compiled.instructions);
                        if let Some(ts) = f.ts.as_mut() {
                            ts.valid = false;
                        }
                    }
                }
                // The two-state segment of this pass bailed: the VM runs it.
                FsmLoopEntry::AfterTsBail => {
                    self.exec_insns(&f.compiled.instructions);
                    if let Some(ts) = f.ts.as_mut() {
                        ts.valid = false;
                    }
                }
                // The two-state segment of this pass ran; `fsm_suspend`
                // holds its suspension, if any.
                FsmLoopEntry::AfterTsSegment => {}
            }
            if self.profile_report {
                self.prof_cur.store(
                    crate::compiler::prof_sampler::KIND_OTHER,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
            if let Some((npc, kind)) = self.fsm_suspend.take() {
                f.pc = npc;
                match kind {
                    FsmWait::Delay(t) => {
                        if self.deferred_asserts.iter().any(|report| report.pid == pid)
                            || self
                                .pending_unique_violations
                                .iter()
                                .any(|(p, _, _, _)| *p == pid)
                        {
                            self.delay_pids.insert(pid, t > 0);
                        }
                        if t == 0 {
                            self.inactive_queue.push((pid, ProcCont::empty()));
                        } else {
                            self.event_queue.schedule(
                                self.time.saturating_add(t),
                                pid,
                                Vec::new().into(),
                            );
                        }
                    }
                    FsmWait::Edge(ix) => {
                        let terms = self.fsm_wait_terms(&mut f, ix as usize);
                        // §14.13: a clocking event resumes after the block samples.
                        let clk = f
                            .wait_is_clocking
                            .get(ix as usize)
                            .copied()
                            .unwrap_or(false);
                        if clk && self.clocking_event_due_now(&f.waits[ix as usize].0) {
                            self.defer_due_clocking_wait(pid, terms, ProcCont::empty());
                        } else {
                            let w =
                                self.make_event_waiter_resolved(pid, terms, ProcCont::empty(), clk);
                            self.park_event_waiter(w);
                        }
                    }
                }
                break;
            }
            if self.finished {
                break;
            }
            if !f.is_always {
                // An `initial` body ran to completion: done for good.
                self.vm_regs.pop_vec_frame(saved_fsm_regs, &mut f.regs);
                Self::recycle_string(
                    &mut self.hint_string_pool,
                    self.name_resolve_hint.replace(saved_hint.clone()),
                );
                self.settle_combinatorial();
                self.cur_fsm_writes = None;
                return;
            }
            f.pc = 0;
            passes += 1;
            if passes > 1000 {
                eprintln!(
                    "[xezim][error] compiled process (pid {}) looped {} times                      without reaching a wait — parking it (body's waits are                      unreachable this activation)",
                    pid, passes
                );
                break;
            }
        }
        self.vm_regs.pop_vec_frame(saved_fsm_regs, &mut f.regs);
        Self::recycle_string(
            &mut self.hint_string_pool,
            self.name_resolve_hint.replace(saved_hint),
        );
        self.proc_fsm.insert(pid, f);
        // The comb entries this process's writes trigger run in this settle;
        // the write set stays visible to `note_comb_ran_in_process` until then.
        // A settle with nothing to evaluate only counts its phase and
        // consumes the dirty marks (`settle_is_trivial`), as the lean
        // resume's epilogue takes it.
        if self.lean_resume_cfg && self.settle_is_trivial() {
            self.settle_trivially();
        } else {
            self.settle_combinatorial();
        }
        self.cur_fsm_writes = None;
    }

    /// Whether pid `pid` carries none of the per-process continuation marks
    /// `run_scheduled_process_inner` consumes: a trampolined or same-time
    /// continuation, a delay resume (§16.4.2 flush points), or a kill
    /// (§9.6.2).
    #[inline]
    fn proc_fsm_lean_unmarked(&self, pid: usize) -> bool {
        (self.trampolined_pids.is_empty() || !self.trampolined_pids.contains(&pid))
            && (self.cont_pids.is_empty() || !self.cont_pids.contains(&pid))
            && (self.delay_pids.is_empty() || !self.delay_pids.contains_key(&pid))
            && (self.delay_resumed.is_empty() || !self.delay_resumed.contains(&pid))
            && !self.killed_pids.contains(&pid)
    }

    /// Whether the wrappers a scheduled process FSM runs under
    /// (`run_scheduled_process`, `run_scheduled_process_inner`,
    /// `run_proc_fsm_inner`) have nothing to do for a top-level wake beyond
    /// what `try_resume_proc_fsm_lean` does: no program process (§24.3), no
    /// parked `%m` chain, no deferred report or
    /// pending procedural assertion to flush (§16.4.2), and an empty
    /// process context.
    #[inline]
    fn proc_fsm_lean_idle(&self) -> bool {
        self.proc_depth == 0
            && !self.profile_report
            && self.program_pids.is_empty()
            && self.process_m_scope.is_empty()
            && self.m_scope_stack.is_empty()
            && self.deferred_asserts.is_empty()
            && self.pending_unique_violations.is_empty()
            && self.sva_proc_pending.is_empty()
            && self.cur_fsm_writes.is_none()
            && self.process_context_is_default()
    }

    /// Install the name scope `run_scheduled_process_inner` gives process
    /// `pid` (its `%m` hint and `current_scope`), returning the caller's.
    fn lean_enter_scope(&mut self, pid: usize) -> (Option<String>, String) {
        let outer_hint = self.name_resolve_hint.borrow_mut().take();
        let outer_scope = self.current_scope.clone();
        if let Some(scope) = self.process_scope_hint.get(&pid) {
            let hint = Self::pooled_string(&mut self.hint_string_pool, scope);
            *self.name_resolve_hint.borrow_mut() = Some(hint);
            self.current_scope.clone_from(scope);
        } else {
            self.current_scope.clear();
        }
        (outer_hint, outer_scope)
    }

    /// `run_scheduled_process`'s exit for a process FSM run under
    /// `lean_enter_scope`: the caller's name scope returns, the context is
    /// reset if the run left one, and the deferred comb re-runs and timing
    /// roles drain; a `%m` chain the run left behind parks with the pid.
    fn lean_leave_scope(
        &mut self,
        pid: usize,
        saved: (Option<String>, String),
        saved_auto_len: usize,
        fallbacks_before: u64,
        saved_in_edge_block: bool,
    ) {
        let (outer_hint, outer_scope) = saved;
        if !self.process_context_is_default() {
            self.restore_process_context(ProcessContext::default());
        }
        self.auto_loop_vars.truncate(saved_auto_len);
        let mine = self.name_resolve_hint.replace(outer_hint);
        Self::recycle_string(&mut self.hint_string_pool, mine);
        self.prof_fallback_insns = fallbacks_before;
        self.proc_depth -= 1;
        self.in_edge_block = saved_in_edge_block;
        self.drain_deferred_comb();
        self.drain_timing_pending();
        self.current_scope = outer_scope;
        let mine = std::mem::take(&mut self.m_scope_stack);
        if !mine.is_empty() {
            self.process_m_scope.insert(pid, mine);
        }
    }

    /// §4.4.2, §9.4.1: resume a process FSM the timing wheel woke at the
    /// top level of the Active region, doing exactly what
    /// `run_scheduled_process` does for it, minus the steps that are idle
    /// for this wake (`proc_fsm_lean_idle`). On the common outcome (the
    /// two-state segment runs to a later `#delay` and its writes leave the
    /// settle nothing to evaluate) nothing reads the process's name scope,
    /// so it is not installed. Any other outcome installs the scope at the
    /// point the general path has it installed and finishes through
    /// `run_proc_fsm_loop`, so the order of every observable step is the
    /// general path's.
    ///
    /// None: not taken, nothing changed. Some(true): the process is
    /// suspended in the timing wheel. Some(false): it ran; the caller
    /// checks whether it is still suspended.
    #[inline]
    pub(in crate::compiler::simulator) fn try_resume_proc_fsm_lean(
        &mut self,
        pid: usize,
        stmts: &ProcCont,
    ) -> Option<bool> {
        if !self.lean_resume_cfg
            || !stmts.is_empty()
            || stmts.pending_intra.is_some()
            || is_intra_nba_pid(pid)
            || self.lean_ineligible.contains(&pid)
        {
            return None;
        }
        self.resume_proc_fsm_lean(pid)
    }

    /// `try_resume_proc_fsm_lean` past its per-pid checks; kept out of line
    /// so the Active loop around its call site keeps its code.
    #[inline(never)]
    fn resume_proc_fsm_lean(&mut self, pid: usize) -> Option<bool> {
        if self.proc_depth != 0 {
            return None;
        }
        // A pid's shape is fixed: whether it is a process FSM with a
        // two-state form free of statement fallbacks (which read the
        // process scope) and no native body. Asked once per pid.
        if !self.lean_shape_ok.contains(&pid) {
            let ok = (self.fast_delay_always.is_empty()
                || !self.fast_delay_always.contains_key(&pid))
                && self.proc_fsm.get_mut(&pid).is_some_and(|f| {
                    #[cfg(feature = "jit")]
                    if f.native.is_some() {
                        return false;
                    }
                    f.ts.as_mut().is_some_and(|ts| {
                        *ts.scope_free.get_or_insert_with(|| {
                            !ts.block
                                .insns
                                .iter()
                                .any(|i| matches!(i, super::bytecode::TsInsn::Fallback(_)))
                        })
                    })
                });
            if !ok {
                self.lean_ineligible.insert(pid);
                return None;
            }
            self.lean_shape_ok.insert(pid);
        }
        if !self.proc_fsm_lean_idle() || !self.proc_fsm_lean_unmarked(pid) {
            return None;
        }
        let mut f = self.proc_fsm.remove(&pid)?;
        // The first activation resolves the precision under the process
        // scope.
        let pd = f.precision_diff;
        let Some(pd) = pd else {
            self.proc_fsm.insert(pid, f);
            return None;
        };
        // `stall_pid_tripped` below the limit: count the activation. At
        // the limit its progress check reads the process state, so the
        // general path takes the wake.
        if self.stall_limit > 0 {
            let hits = self.stall_pid_hits.entry(pid).or_insert(0);
            if *hits >= self.stall_limit {
                self.proc_fsm.insert(pid, f);
                return None;
            }
            *hits += 1;
        }
        // run_scheduled_process / _inner / run_proc_fsm / _inner, in order.
        let saved_in_edge_block = std::mem::replace(&mut self.in_edge_block, false);
        self.proc_depth += 1;
        self.break_flag = false;
        self.return_flag = false;
        self.continue_flag = false;
        self.parked_from_exec = false;
        self.disable_target = None;
        self.disable_check_pending = false;
        let saved_auto_len = self.auto_loop_vars.len();
        self.m_block_scope.clear();
        self.m_block_scope_id = u32::MAX;
        self.m_block_active = false;
        let fallbacks_before = self.prof_fallback_insns;
        self.current_pid = pid;
        let n = f.compiled.num_regs as usize;
        if f.regs.len() < n {
            f.regs.resize(n, Value::zero(1));
        }
        let saved_fsm_regs = self.vm_regs.push_vec_frame(&mut f.regs);
        self.fsm_precision_diff = pd;
        self.fsm_start_pc = f.pc;
        self.fsm_suspend = None;
        let mut ran = self.run_proc_fsm_ts_segment(&mut f);
        // An `always` body that ends without a wait starts over at pc 0,
        // as a pass of `run_proc_fsm_loop` does.
        let mut passes = 0u32;
        while ran && self.fsm_suspend.is_none() && !self.finished && f.is_always && passes < 1000 {
            f.pc = 0;
            passes += 1;
            self.fsm_start_pc = 0;
            ran = self.run_proc_fsm_ts_segment(&mut f);
        }
        let delay = match self.fsm_suspend {
            Some((npc, FsmWait::Delay(t))) if ran && t > 0 && !self.finished => Some((npc, t)),
            _ => None,
        };
        if let Some((npc, t)) = delay {
            self.fsm_suspend = None;
            f.pc = npc;
            self.event_queue
                .schedule(self.time.saturating_add(t), pid, ProcCont::empty());
            self.vm_regs.pop_vec_frame(saved_fsm_regs, &mut f.regs);
            if self.settle_is_trivial() {
                self.proc_fsm.insert(pid, f);
                self.settle_trivially();
                self.prof_fallback_insns = fallbacks_before;
                self.proc_depth -= 1;
                self.in_edge_block = saved_in_edge_block;
                self.drain_deferred_comb();
                self.drain_timing_pending();
                return Some(true);
            }
            // The settle evaluates logic: under the process's scope and
            // write set, as in `run_proc_fsm_loop`'s epilogue.
            let saved = self.lean_enter_scope(pid);
            self.cur_fsm_writes = f.writes.clone();
            self.proc_fsm.insert(pid, f);
            self.settle_combinatorial();
            self.cur_fsm_writes = None;
            self.lean_leave_scope(
                pid,
                saved,
                saved_auto_len,
                fallbacks_before,
                saved_in_edge_block,
            );
            return Some(true);
        }
        // Everything else (a VM re-run, an event wait, `#0`, the end of the
        // body, `$finish`) continues on the general path from here, with
        // the scope it would have installed.
        let saved = self.lean_enter_scope(pid);
        let saved_hint = self.name_resolve_hint.borrow_mut().take();
        if !f.scope.is_empty() {
            let hint = Self::pooled_string(&mut self.hint_string_pool, &f.scope);
            *self.name_resolve_hint.borrow_mut() = Some(hint);
        } else {
            *self.name_resolve_hint.borrow_mut() = saved_hint.clone();
        }
        self.cur_fsm_writes = f.writes.clone();
        let entry = if ran {
            FsmLoopEntry::AfterTsSegment
        } else {
            FsmLoopEntry::AfterTsBail
        };
        self.run_proc_fsm_loop(pid, f, saved_fsm_regs, saved_hint, entry, passes);
        self.lean_leave_scope(
            pid,
            saved,
            saved_auto_len,
            fallbacks_before,
            saved_in_edge_block,
        );
        Some(false)
    }

    pub(in crate::compiler::simulator) fn run_fast_delay_always(&mut self, pid: usize) {
        self.current_pid = pid;
        // This path resumes after a delay, which preserves immediate reports.
        if !self.sva_proc_pending.is_empty() {
            self.sva_proc_pending.retain(|p| p.1 != pid);
        }

        // Match run_process_stmts' per-process zero-delay protection. The
        // marker was removed from the timing wheel before dispatch, so park it
        // again before asking the outer loop to seek a future event.
        // Check BEFORE counting (inside `stall_pid_tripped`): the activation
        // that trips the guard is re-parked UNEXECUTED, so it must not inflate
        // the "ran N times" attribution in the stall report.
        if self.stall_limit > 0 && self.stall_pid_tripped(pid, None) {
            self.event_queue.schedule(self.time, pid, Vec::new().into());
            self.zero_delay_defer_pending = true;
            return;
        }

        // Temporarily own the entry so evaluation and assignment can mutably
        // borrow the rest of Simulator. Reinsert before returning; pids are
        // monotonic and a killed process is filtered by run_scheduled_process.
        let Some(mut fast) = self.fast_delay_always.remove(&pid) else {
            return;
        };

        if fast.execute_body {
            if let Some(compiled) = &fast.compiled_body {
                // Same window-length discipline as `exec_bytecode_interp`:
                // restore the length so a later process-FSM wake can take
                // `push_vec_frame`'s O(1) swap instead of cloning its frame.
                let saved_len = self.vm_regs.len();
                if self.vm_regs.len() < compiled.num_regs as usize {
                    self.vm_regs
                        .resize(compiled.num_regs as usize, Value::zero(1));
                }
                self.exec_insns(&compiled.instructions);
                self.vm_regs.restore_len(saved_len);
                // AST blocking assignments settle immediately outside edge
                // blocks. The VM marks the same dirty cone; preserve that
                // scheduling boundary explicitly.
                self.settle_combinatorial();
            } else {
                self.exec_statement(&fast.body);
            }
            if self.finished {
                self.fast_delay_always.insert(pid, fast);
                return;
            }
        }

        let precision_diff = *fast.delay_precision_diff.get_or_insert_with(|| {
            let (_, prec_exp) = self.current_timescale_exp();
            prec_exp - self.tick_exp()
        });
        let delay = if let Some((compiled, result_reg)) = &fast.compiled_delay {
            let saved_len = self.vm_regs.len();
            if self.vm_regs.len() < compiled.num_regs as usize {
                self.vm_regs
                    .resize(compiled.num_regs as usize, Value::zero(1));
            }
            self.exec_insns(&compiled.instructions);
            self.vm_regs.restore_len(saved_len);
            let value = self.vm_regs[*result_reg as usize].clone();
            self.delay_value_to_ticks(&value, &fast.delay, precision_diff)
        } else {
            self.eval_delay_ticks_with_precision(&fast.delay, precision_diff)
        };
        if !fast.execute_body
            && delay == 0
            && self.time == 0
            && !matches!(fast.delay.kind, ExprKind::Number(_))
            && self.t0_delay_deferred.insert(pid)
        {
            // The delay may depend on a real continuous assignment that has
            // not settled yet. Re-evaluate once after the time-zero inactive
            // boundary before fixing the first clock phase.
            self.inactive_queue.push((pid, ProcCont::empty()));
        } else {
            fast.execute_body = true;
            if delay == 0 {
                self.inactive_queue.push((pid, ProcCont::empty()));
            } else {
                self.event_queue
                    .schedule(self.time.saturating_add(delay), pid, Vec::new().into());
            }
        }
        self.fast_delay_always.insert(pid, fast);
    }
}
