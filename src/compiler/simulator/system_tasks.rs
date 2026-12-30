//! Simulator system tasks.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

/// Resolved declared-type node for the `#1830` string-select chain walker.
enum StringChainTy {
    String,
    Class(String),
    Struct(crate::ast::types::StructUnionType),
}

impl Simulator {
    pub(super) fn exec_expr_stmt(&mut self, expr: &Expression) {
        match &expr.kind {
            ExprKind::SystemCall(bx_system_call) => {let (name, args) = (&bx_system_call.name, &bx_system_call.args);
                // The call site, for a `$systf` registered by a VPI module.
                vpi_api::set_task_call_span(expr.span);
                self.exec_system_task(name, args)
            }
            ExprKind::Ident(hier) => {
                // §13.3: parens are optional on a task enable — try both the
                // scope-resolved name and the RAW dotted path (an interface
                // task `di.show;` resolves under the instance-scoped key,
                // which resolve_hier_name may rewrite away).
                let name = self.resolve_hier_name(hier);
                let raw = (hier.path.len() >= 2).then(|| {
                    hier.path
                        .iter()
                        .map(|s| s.name.name.as_str())
                        .collect::<Vec<_>>()
                        .join(".")
                });
                let td = self
                    .task_decl_rc(&name)
                    .or_else(|| raw.as_deref().and_then(|r| self.task_decl_rc(r)));
                if let Some(td) = td {
                    // Execute a bare task-enable unless the body genuinely needs
                    // a suspendable process (event control, `wait`, `fork…join`,
                    // `forever`) — those need semantics this synchronous path
                    // cannot model. A body that merely contains a `#delay` IS
                    // executable here: the `TimingControl::Delay` arm of
                    // `exec_statement` flushes NBA, settles and advances time.
                    // Testing the broader `stmt_is_blocking` here silently
                    // DROPPED such calls entirely (see
                    // `stmt_needs_process_context`).
                    if !td
                        .items
                        .iter()
                        .any(|s| self.stmt_needs_process_context(s, 0))
                    {
                        self.exec_task_call(&td, &[]);
                    }
                } else {
                    self.eval_expr(expr);
                }
            }
            ExprKind::AssignExpr { lvalue, rvalue } => {
                // Simple direct assign — the for-loop step produces this
                // after xezim-core 8b9c88c, and it's a tight inner-loop
                // stmt in memory-init patterns. Skip the eval_expr
                // dispatch overhead of the `_` fallback.
                let val = self.eval_expr(rvalue);
                self.assign_value(lvalue, &val);
            }
            ExprKind::Binary {
                op: BinaryOp::Assign,
                left,
                right,
            } => {
                let val = if let ExprKind::Call(bx_call) = &right.kind {let (func, args) = (&bx_call.func, &bx_call.args);
                    if let ExprKind::Ident(hier) = &func.kind {
                        if hier.path.last().unwrap().name.name == "new" {
                            let type_name = self.get_expr_type_name(left);
                            // Resolve a type-parameter-typed destination
                            // through the current instance's bindings to its
                            // concrete class.
                            let type_name = type_name
                                .map(|tn| self.resolve_type_param_binding(&tn).unwrap_or(tn));
                            if let Some(tname) = type_name {
                                if let Some(class_def) = self.module.classes.get(&tname).cloned() {
                                    let lname_opt = if let ExprKind::Ident(lh) = &left.kind {
                                        Some(self.resolve_hier_name(lh))
                                    } else {
                                        None
                                    };
                                    let ta_cloned =
                                        self.resolve_ctor_type_args(left, lname_opt.as_deref());
                                    self.instantiate_class_with_type_args(
                                        &class_def,
                                        args,
                                        ta_cloned.as_deref(),
                                    )
                                } else if let Some(cg_def) = self.covergroup_def_for(&tname) {
                                    self.instantiate_covergroup(&cg_def, args)
                                } else {
                                    self.eval_expr(right)
                                }
                            } else {
                                self.eval_expr(right)
                            }
                        } else {
                            self.eval_expr(right)
                        }
                    } else {
                        self.eval_expr(right)
                    }
                } else {
                    self.eval_expr(right)
                };
                self.assign_value(left, &val);
            }
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::PreIncr | UnaryOp::PostIncr => {
                    // §11.4.2: an inc/dec lvalue's index expression is
                    // evaluated once for the read and the write together, not
                    // once per. Fold side-effecting indices before both.
                    let own;
                    let operand: &Expression = match Self::lvalue_has_incdec_index(operand)
                        .then(|| self.rewrite_lvalue_index_side_effects(operand))
                        .flatten()
                    {
                        Some(f) => {
                            own = f;
                            &own
                        }
                        None => operand,
                    };
                    let v = self.eval_expr(operand);
                    let nv = v.add(&Self::inc_dec_step(&v));
                    self.assign_value(operand, &nv);
                }
                UnaryOp::PreDecr | UnaryOp::PostDecr => {
                    // §11.4.2, index evaluated once across read and write.
                    let own;
                    let operand: &Expression = match Self::lvalue_has_incdec_index(operand)
                        .then(|| self.rewrite_lvalue_index_side_effects(operand))
                        .flatten()
                    {
                        Some(f) => {
                            own = f;
                            &own
                        }
                        None => operand,
                    };
                    let v = self.eval_expr(operand);
                    let nv = v.sub(&Self::inc_dec_step(&v));
                    self.assign_value(operand, &nv);
                }
                _ => {
                    self.eval_expr(expr);
                }
            },
            _ => {
                self.eval_expr(expr);
            }
        }
    }

    /// Apply `self.sdf_annotation` to a design whose comb-entry tables are
    /// ALREADY BUILT (runtime `$sdf_annotate`, executing long after
    /// `compile()`). Mirrors the application step in `compile()` (fill
    /// `sdf_delays` from the annotation's signal_delays), then fixes up the
    /// two baked fast paths that never consult `sdf_delays` at eval time:
    ///
    ///  * `FastDirectCopy` → demoted to `DirectCopy`, whose slow path routes
    ///    a delayed destination through `schedule_delayed`;
    ///  * `FusedGate` → `exec_fused_gate` now checks `sdf_delays` whenever
    ///    the vec is nonempty (build-time CLI annotation never fuses a
    ///    delayed destination, so the check is one `is_empty()` there).
    ///
    /// Specify-path drivers eligible for runtime annotation keep their
    /// continuous-assignment evaluator, which also handles pulse rejection.
    pub(super) fn apply_sdf_annotation_late(&mut self) {
        if self.sdf_delays.len() != self.signal_table.len() {
            self.sdf_delays.resize(self.signal_table.len(), 0);
        }
        // Gate read masks assume no delays (`comb_entry_read_masks`).
        self.comb_dep_edges.clear();
        self.apply_sdf_path_delays();
        self.apply_sdf_timing_limits();
        self.apply_negative_timing();
        self.demote_delayed_copies();
    }

    /// Turn the direct copies and compiled assignments onto delayed nets into
    /// ones that look the delay up.
    pub(super) fn demote_delayed_copies(&mut self) {
        let mut recompiled = Vec::new();
        for (eidx, e) in self.comb_entries.iter_mut().enumerate() {
            if let CombItem::CompiledContAssign { compiled } = &mut e.item {
                let mut any = false;
                let writes = &e.cold.write_signal_ids;
                if writes.iter().any(|&w| self.sdf_delays.get(w as usize).is_some_and(|&d| d > 0)) {
                    for insn in &mut compiled.instructions {
                        any |= Self::delay_compiled_store(insn, &self.sdf_delays);
                    }
                }
                if any {
                    recompiled.push(eidx);
                }
            }
            if let CombItem::FastDirectCopy { dst_id, src_id } = e.item {
                if self.sdf_delays.get(dst_id).copied().unwrap_or(0) > 0 {
                    let width = self.signal_widths[dst_id];
                    e.item = CombItem::DirectCopy {
                        dst_id,
                        src_id,
                        width,
                    };
                }
            }
        }
        for eidx in recompiled {
            self.drop_comb_plan(eidx);
        }
    }

    /// Forget the faster forms of every entry that `delay_compiled_store`
    /// changed: after a restore they come from the unchanged instructions.
    pub(super) fn drop_annotated_plans(&mut self) {
        use super::bytecode::{
            BlockingAssignDelayedData, BlockingAssignDelayedSliceRegData, Insn,
        };
        let annotated = |insn: &Insn| match insn {
            Insn::BlockingAssignDelayed(d) => d.delay == BlockingAssignDelayedData::ANNOTATED,
            Insn::BlockingAssignDelayedSliceReg(d) => {
                d.precision_diff == BlockingAssignDelayedSliceRegData::ANNOTATED
            }
            _ => false,
        };
        let changed: Vec<usize> = (self.comb_entries.iter().enumerate())
            .filter(|(_, e)| {
                matches!(&e.item, CombItem::CompiledContAssign { compiled }
                    if compiled.instructions.iter().any(annotated))
            })
            .map(|(eidx, _)| eidx)
            .collect();
        for eidx in changed {
            self.drop_comb_plan(eidx);
        }
    }

    /// §32.9: make a compiled store to a delayed net one that schedules the
    /// write. Whether it did.
    fn delay_compiled_store(insn: &mut super::bytecode::Insn, delays: &[u64]) -> bool {
        use super::bytecode::{
            BlockingAssignDelayedData, BlockingAssignDelayedSliceRegData, Insn,
        };
        let delayed = |id: u32| delays.get(id as usize).is_some_and(|&d| d > 0);
        let new = match insn {
            Insn::BlockingAssign(id, value, _) if delayed(*id) => {
                Insn::BlockingAssignDelayed(BlockingAssignDelayedData::boxed(
                    *id,
                    *value,
                    BlockingAssignDelayedData::ANNOTATED,
                ))
            }
            Insn::BlockingAssignRange(d) if delayed(d.signal_id) => {
                let (lo, hi) = (d.lo.min(d.hi), d.lo.max(d.hi));
                let (Ok(lo), Ok(width)) = (u16::try_from(lo), u16::try_from(hi - lo + 1)) else {
                    return false;
                };
                Insn::BlockingAssignDelayedSliceReg(BlockingAssignDelayedSliceRegData::boxed(
                    d.signal_id,
                    d.value_reg,
                    d.value_reg,
                    lo,
                    width,
                    BlockingAssignDelayedSliceRegData::ANNOTATED,
                ))
            }
            _ => return false,
        };
        *insn = new;
        true
    }

    /// Every `$name` serviced somewhere by the two runtime dispatchers — the
    /// statement-position `exec_system_task` match and the expression-position
    /// `SystemCall` eval match. The unknown-system-task diagnostic consults
    /// this so it stays quiet for names that ARE handled: a function-only name
    /// reaching the STATEMENT fallthrough (e.g. `$urandom;` with the result
    /// discarded) is not "unknown", it is just not re-dispatched from there,
    /// and vice versa for task-only names in expression position. Keep in sync
    /// when adding dispatcher arms — a missed entry shows up as one spurious
    /// once-only warning, never as wrong simulation.
    pub(super) fn known_system_name(name: &str) -> bool {
        pla::Pla::parse(name).is_some() || matches!(
            name,
            "$srandom" | "$get_randstate" | "$set_randstate" | // -- statement-position tasks (exec_system_task arms) --
            "$timeformat" | "$printtimescale" | "$cast" | "$info" | "$warning"
                | "$error" | "$fatal"
                | "$display" | "$displayb" | "$displayh" | "$displayo"
                | "$write" | "$writeb" | "$writeh" | "$writeo"
                | "$swrite" | "$swriteb" | "$swriteh" | "$swriteo" | "$sformat"
                | "$strobe" | "$strobeb" | "$strobeh" | "$strobeo"
                | "$value$plusargs" | "$test$plusargs"
                | "$monitor" | "$monitorb" | "$monitorh" | "$monitoro"
                | "$monitoron" | "$monitoroff"
                | "$deposit" | "$finish" | "$stop" | "$exit"
                | "$fopen" | "$fclose" | "$fflush" | "$fseek" | "$ftell"
                | "$rewind" | "$ungetc" | "$fgets" | "$fgetc" | "$feof"
                | "$ferror" | "$fscanf" | "$sscanf" | "$fread"
                | "$fwrite" | "$fwriteb" | "$fwriteh" | "$fwritex" | "$fwriteo"
                | "$fdisplay" | "$fdisplayb" | "$fdisplayh" | "$fdisplayx"
                | "$fdisplayo"
                | "$readmemh" | "$readmemb" | "$readmemd"
                | "$writememb" | "$writememh" | "$writememd"
                | "$dumpfile" | "$dumpvars" | "$dumpoff" | "$dumpon"
                | "$dumpall" | "$dumpflush" | "$dumplimit"
                | "$dumpports" | "$dumpportsoff" | "$dumpportson"
                | "$dumpportsall" | "$dumpportsflush" | "$dumpportslimit"
                | "$q_initialize" | "$q_add" | "$q_remove" | "$q_exam" | "$q_full"
                | "$system" | "$stacktrace"
                | "$set_coverage_db_name" | "$coverage_save" | "$coverage_merge"
                | "$load_coverage_db"
                // -- coverage query/control functions (SystemCall eval arms) --
                | "$coverage_control" | "$coverage_get" | "$coverage_get_max"
                // -- expression-position functions (SystemCall eval arms) --
                | "$past" | "$rose" | "$fell" | "$stable" | "$changed"
                | "$sformatf" | "$psprintf"
                | "$clog2" | "$bits" | "$signed" | "$unsigned"
                | "$time" | "$realtime" | "$stime"
                | "$inferred_clock" | "$inferred_disable" | "$global_clock"
                | "$timeunit" | "$timeprecision"
                | "$rose_gclk" | "$fell_gclk" | "$steady_gclk" | "$changing_gclk"
                | "$past_gclk" | "$future_gclk"
                | "$urandom" | "$urandom_range" | "$random"
                | "$dist_uniform" | "$dist_normal" | "$dist_exponential"
                | "$dist_poisson" | "$dist_chi_square" | "$dist_t" | "$dist_erlang"
                | "$isunknown" | "$is_signed"
                | "$realtobits" | "$bitstoreal" | "$itor" | "$rtoi"
                | "$ceil" | "$floor" | "$sqrt" | "$pow" | "$log10" | "$exp"
                | "$ln" | "$log2"
                | "$sin" | "$cos" | "$tan" | "$asin" | "$acos" | "$atan"
                | "$atan2" | "$hypot"
                | "$sinh" | "$cosh" | "$tanh" | "$asinh" | "$acosh" | "$atanh"
                | "$shortrealtobits" | "$bitstoshortreal"
                | "$dimensions" | "$unpacked_dimensions" | "$typename" | "$__xz_scoped_typename"
                | "$isunbounded"
                | "$countbits" | "$countones" | "$onehot" | "$onehot0"
                | "$left" | "$right" | "$high" | "$low" | "$size" | "$increment"
        )
    }

    /// Emit `msg` once per distinct system-task `name` for the whole run.
    pub(super) fn warn_system_task_once(&mut self, name: &str, msg: &str) {
        if self.warned_system_tasks.insert(name.to_string()) {
            // One write for the whole line: `eprintln!` sends the text and the
            // newline separately, and `$display` output from the stdout writer
            // thread can land between them when both streams go to one file
            // (`> run.log 2>&1`), gluing a UVM line onto this note.
            use std::io::Write;
            let mut line = String::with_capacity(msg.len() + 1);
            line.push_str(msg);
            line.push('\n');
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }

    /// The set of system-task names that produced a once-only diagnostic this
    /// run (unknown tasks + recognized-but-unsupported stubs). For tests.
    pub fn warned_system_task_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.warned_system_tasks.iter().cloned().collect();
        v.sort();
        v
    }

    /// META-DIAGNOSTIC for missing system tasks: any `$name` that reaches a
    /// dispatcher fallthrough without being recognized ANYWHERE is reported
    /// once per run, so a missing implementation is a visible warning instead
    /// of silent mis-simulation. Excluded: VPI-registered systfs (dispatched
    /// by an earlier arm), `$__xz_*` internal markers, and names the other
    /// dispatcher services (`known_system_name`). The wording deliberately
    /// avoids the word "err\u{6f}r" so a diagnostic never turns a passing
    /// design into a rejected one for log-grepping harnesses.
    pub(super) fn warn_unknown_system_task(&mut self, name: &str, args: &[Expression]) {
        if name.starts_with("$__") || Self::known_system_name(name) {
            return;
        }
        if self.warned_system_tasks.contains(name) {
            return; // repeat use: skip span resolution entirely
        }
        let loc = args.first().and_then(|a| {
            let sf = self.stall_pid_src_file(self.current_pid);
            self.span_file_line_in(a.span, sf)
        });
        let msg = match loc {
            Some(l) => format!(
                "Warning: unknown system task '{}' ignored (first use at {})",
                name, l
            ),
            None => format!("Warning: unknown system task '{}' ignored", name),
        };
        self.warn_system_task_once(name, &msg);
    }

    /// A waveform system task was called without `--wave`. Warn once per task
    /// and carry on: a design that dumps should still simulate, it just
    /// produces no waveform.
    pub(super) fn warn_wave_disabled(&mut self, name: &str) {
        self.warn_system_task_once(
            name,
            &format!(
                "Note: {} ignored — this run has no waveform support. \
                 Re-run with `--wave` to dump VCD/FST.",
                name
            ),
        );
    }

    pub(super) fn exec_system_task(&mut self, name: &str, args: &[Expression]) {
        if name == INTRA_RELEASE_MARKER {
            for a in args {
                if let Some(idx) = self.eval_expr(a).to_u64() {
                    self.intra_saved.remove(&idx);
                }
            }
            return;
        }
        if name == UPF_REEVAL_TASK {
            self.upf_reevaluate_writers(args);
            return;
        }
        if name == SYNC_WAKE_MARKER {
            if let Some(id) = args.first().and_then(|a| self.eval_expr(a).to_u64()) {
                self.sync_wakes.insert(id);
            }
            return;
        }
        if name == SAMPLED_DEFAULT_MARKER {
            self.record_sampled_defaults(args);
            return;
        }
        // §21.7: every waveform task is inert without `--wave`, which is what
        // makes the dump opt-in at model-compile time rather than triggered by
        // whatever the source happens to call.
        if !self.wave
            && matches!(
                name,
                "$dumpfile"
                    | "$dumpvars"
                    | "$dumpoff"
                    | "$dumpon"
                    | "$dumpall"
                    | "$dumpflush"
                    | "$dumplimit"
                    | "$dumpports"
                    | "$dumpportsoff"
                    | "$dumpportson"
                    | "$dumpportsall"
                    | "$dumpportsflush"
                    | "$dumpportslimit"
                    | "$fsdbDumpfile"
                    | "$fsdbDumpvars"
                    | "$vcdpluson"
                    | "$vcdplusoff"
            )
        {
            self.warn_wave_disabled(name);
            return;
        }
        match name {
            COV_HIT_TASK => self.cov_hit(args.first()),
            COV_FSM_TASK => self.cov_fsm(args),
            // §40.3.2 coverage database / control tasks. The value-returning
            // ones also have expression-position arms; here the result is
            // discarded, as when called as a statement.
            "$set_coverage_db_name" => self.cov_set_db_name(args),
            "$coverage_save" => { self.cov_save(args); }
            "$coverage_control" => {
                let _ = self.cov_control(args);
            }
            "$coverage_get" => {
                let _ = self.cov_query(args, false);
            }
            "$coverage_get_max" => {
                let _ = self.cov_query(args, true);
            }
            "$coverage_merge" => {
                let _ = self.cov_load(name, args);
            }
            "$load_coverage_db" => {
                let _ = self.cov_load(name, args);
            }
            // §21.3.5 $timeformat(units, precision, suffix, min_width). All
            // arguments are optional in xezim's callers; missing ones keep the
            // prior/default value.
            "$timeformat" => {
                let cur = self.time_format.clone();
                let units = args
                    .first()
                    .map(|a| self.eval_expr(a).to_i64().unwrap_or(-9) as i32)
                    .unwrap_or_else(|| {
                        cur.as_ref()
                            .map(|c| c.0)
                            .unwrap_or(self.tf_default_units)
                    });
                let prec = args
                    .get(1)
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as usize)
                    .unwrap_or_else(|| cur.as_ref().map(|c| c.1).unwrap_or(0));
                let suffix = args
                    .get(2)
                    .map(|a| self.eval_expr(a).to_sv_string())
                    .unwrap_or_else(|| cur.as_ref().map(|c| c.2.clone()).unwrap_or_default());
                let width = args
                    .get(3)
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as usize)
                    .unwrap_or_else(|| cur.as_ref().map(|c| c.3).unwrap_or(0));
                self.time_format = Some((units, prec, suffix, width));
            }
            // §21.2.1.4 $printtimescale [(hier)]. Reports the calling scope's
            // time unit and precision.
            "$printtimescale" => {
                // §20.4.1: an instance argument selects THAT instance's
                // module timescale; no argument means the calling scope.
                // The argument names a scope by its path, not a variable.
                let arg_path = args.first().and_then(|a| self.instance_arg_path(a));
                let (unit_exp, prec_exp, scope) = if let Some(path) = arg_path {
                    // A root-relative path, or the root module itself.
                    let root = &self.module.name;
                    let rel = path
                        .strip_prefix(root.as_str())
                        .and_then(|r| if r.is_empty() { Some("") } else { r.strip_prefix('.') });
                    // §23.8: a relative path is looked up in the caller's
                    // instance, then in each enclosing one.
                    let mut hint = self
                        .process_scope_hint
                        .get(&self.current_pid)
                        .map_or("", String::as_str);
                    let mut candidates = Vec::new();
                    while !hint.is_empty() {
                        candidates.push(format!("{hint}.{path}"));
                        hint = hint.rsplit_once('.').map_or("", |(outer, _)| outer);
                    }
                    candidates.push(path.clone());
                    candidates.extend(rel.map(str::to_string));
                    let mut found: Option<(i32, i32, String)> = None;
                    for cand in candidates {
                        let def = if cand.is_empty() {
                            Some(self.module.name.to_string())
                        } else {
                            self.module
                                .instances
                                .iter()
                                .find(|i| i.path == cand)
                                .map(|i| i.def_name.to_string())
                        };
                        if let Some(def) = def {
                            let ts = self.reported_timescale_exp(&def);
                            found = Some((ts.0, ts.1, self.hier_path(&cand)));
                            break;
                        }
                    }
                    match found {
                        Some(f) => f,
                        None => {
                            let def = self.current_module_def().to_string();
                            let (u, p) = self.reported_timescale_exp(&def);
                            (u, p, self.hier_path(rel.unwrap_or(&path)))
                        }
                    }
                } else {
                    let def = self.current_module_def().to_string();
                    let (u, p) = self.reported_timescale_exp(&def);
                    let scope = match self.process_scope_hint.get(&self.current_pid) {
                        Some(s) => self.hier_path(s),
                        None => self.module.name.clone(),
                    };
                    (u, p, scope)
                };
                let m = format!(
                    "Time scale of ({}) is {} / {}",
                    scope,
                    Self::time_exp_to_str(unit_exp),
                    Self::time_exp_to_str(prec_exp)
                );
                self.record_output(m.clone());
                self.stdout_writeln(&m);
            }
            "$cast" => {
                // `$cast(dest, src)` as a statement (§8.16 task form): the
                // same runtime compatibility check as the function form, but
                // a failure is a runtime ERROR and dest is left UNCHANGED —
                // assigning through unconditionally let an incompatible
                // handle masquerade as the sibling type.
                if args.len() >= 2 {
                    let v = self.eval_expr(&args[1]);
                    if self.cast_type_ok(&args[0], Some(&args[1]), &v) {
                        self.assign_value(&args[0], &v);
                    } else {
                        let m = format!(
                            "[xezim][error] $cast: source object is not \
                             assignment-compatible with the destination (t={})",
                            self.time
                        );
                        self.record_output(m.clone());
                        self.stdout_writeln(&m);
                    }
                }
            }
            // §20.10 severity system tasks. Each emits a tool-specific
            // message (severity tag + user `$display`-style text + a context
            // line with time/scope) and — except for `$fatal` — allows
            // execution to CONTINUE (LRM 20.10: only `$fatal` terminates,
            // via an implicit `$finish`). The user message uses the same
            // format-string rules as `$display`.
            "$info" => {
                self.emit_severity("Info", args);
            }
            "$warning" => {
                self.emit_severity("Warning", args);
            }
            "$error" => {
                self.emit_severity("Error", args);
            }
            // A VHDL check failure or severity FAILURE (designs lowered from
            // VHDL by xezim-core): the message is already printed; end the
            // run with a failing exit status, as GHDL does.
            "$__vh_fail" if xezim_core::vhdl::enabled() => {
                self.saw_fatal = true;
                self.finished = true;
            }
            "$fatal" => {
                // `$fatal [ ( finish_number [, list_of_arguments] ) ]`. The
                // first argument, when it is an integer literal 0/1/2, is the
                // finish_number (LRM 20.10 / 20.2 diagnostics level); the
                // remaining arguments are the `$display`-style message. A bare
                // `$fatal("msg")` (no valid finish_number) defaults to 1 and
                // treats every argument as the message.
                let (msg_args, finish) = self.fatal_msg_args(args);
                self.emit_severity("Fatal", msg_args);
                self.fatal_finish_number = Some(finish);
                self.finished = true; // implicit $finish
            }
            "$display" | "$displayb" | "$displayh" | "$displayo" => {
                let m = self.format_args(args, name);
                self.record_output(m.clone());
                self.stdout_writeln(&m);
            }
            "$write" | "$writeb" | "$writeh" | "$writeo" => {
                let m = self.format_args(args, name);
                self.record_output(m.clone());
                self.stdout_write(&m);
            }
            // `$swrite(dest, fmt, vals…)` / `$sformat(dest, fmt, vals…)`: format
            // into the destination STRING (arg0) rather than to stdout. Unlike
            // the `$sformatf` *function* form, the format string is arg1 here.
            // Formats values into target string variables (IEEE 1800-2023 §21.3).
            // These are plain §21.3 tasks and were a
            // silent no-op in the default mode (issue #24).
            "$swrite" | "$swriteb" | "$swriteh" | "$swriteo" | "$sformat" => {
                if let Some(dest) = args.first() {
                    let s = self.format_args(&args[1..], name);
                    // §21.3.3: the target may be an unpacked array of
                    // byte. Characters are written in left-bound to
                    // right-bound order, left-justified as a string
                    // literal assignment (§5.9): excess characters are
                    // truncated and the tail is zero-filled. A packed
                    // string value assigned to the whole array stored
                    // nothing, so the array kept its old contents.
                    let byte_array = match &dest.kind {
                        ExprKind::Ident(h)
                            if h.path.iter().all(|seg| seg.selects.is_empty()) =>
                        {
                            let nm = self.resolve_hier_name(h).into_owned();
                            let descending =
                                self.module.descending_arrays.contains(&nm);
                            self.array_bounds_opt(&nm)
                                .filter(|&(_, _, elem_w)| elem_w == 8)
                                .map(|(lo, hi, w)| (lo, hi, w, descending))
                        }
                        _ => None,
                    };
                    if let Some((lo, hi, _, descending)) = byte_array {
                        // Bounds are stored normalized; a descending
                        // declaration ([4:0]) starts at its left bound.
                        let (start, step): (i64, i64) =
                            if descending { (hi, -1) } else { (lo, 1) };
                        let count = (hi - lo).abs() + 1;
                        for i in 0..count {
                            let idx = start + i * step;
                            let byte = s.as_bytes().get(i as usize).copied().unwrap_or(0);
                            let index = Expression::new(
                                ExprKind::Number(Box::new(
                                    crate::ast::expr::NumberLiteral::Integer {
                                        size: None,
                                        signed: true,
                                        base: crate::ast::expr::NumberBase::Decimal,
                                        value: idx.to_string(),
                                        cached_val: Default::default(),
                                    },
                                )),
                                dest.span,
                            );
                            let elem = Expression::new(
                                ExprKind::Index {
                                    expr: Box::new(dest.clone()),
                                    index: Box::new(index),
                                },
                                dest.span,
                            );
                            self.assign_value(&elem, &Value::from_u64(u64::from(byte), 8));
                        }
                    } else {
                        self.assign_value(dest, &Value::from_string(&s));
                    }
                }
            }
            // $strobe queues for end-of-timestep playback (postponed
            // region per IEEE 1800 §15.3.4) — formatted AFTER all NBAs
            // in the current iter have applied, so it sees post-NBA
            // values. Distinct from $display which formats immediately
            // in the active region. Variants $strobeb/h/o select
            // default radix exactly like $display variants.
            "$strobe" | "$strobeb" | "$strobeh" | "$strobeo" => {
                self.pending_strobes.push((
                    name.to_string(),
                    args.to_vec(),
                    self.active_instance_scope(),
                    self.m_path(),
                ));
            }
            // §21.2.2 file variants: queue exactly like $strobe (postponed
            // region, so post-NBA values are printed); drain_pending_strobes
            // routes "$fstrobe*" entries to the file descriptor in args[0].
            "$fstrobe" | "$fstrobeb" | "$fstrobeh" | "$fstrobeo" => {
                self.pending_strobes.push((
                    name.to_string(),
                    args.to_vec(),
                    self.active_instance_scope(),
                    self.m_path(),
                ));
            }
            // $value$plusargs and $test$plusargs return a bit but the
            // common pattern `$value$plusargs("...", var);` calls them as
            // statements (return value discarded). Without this arm the
            // call falls through to `_ => {}` and the side-effect (writing
            // to args[1]) is lost. E.g. rtlmeter Example test's
            // `$value$plusargs("greeting=%s", str);` left str unchanged.
            "$value$plusargs" => {
                let _ = self.eval_value_plusargs(args);
            }
            "$test$plusargs" => {
                if let Some(arg0) = args.first() {
                    let pat = self.system_string_arg(arg0);
                    let _ = self.test_plusarg(&pat);
                }
            }
            "$monitor" | "$monitorb" | "$monitorh" | "$monitoro" => {
                // §21.2.3: the first print happens at the END of the current
                // time step (Postponed region — the slot-end check_monitor),
                // not at arming — values written later in this same step
                // (another initial block's `v = 0`) must be reflected.
                self.monitor = Some((name.to_string(), args.to_vec()));
                self.monitor_scope = self.active_instance_scope();
                self.monitor_m_suffix = self.m_path();
                self.monitor_arg_prev = None; // fresh arm ⇒ slot-end print
            }
            // §21.3.2: any number of $fmonitor tasks can be simultaneously
            // active, beside the single $monitor; $fclose cancels the ones
            // on its descriptor. Re-arming the same descriptor replaces
            // its monitor rather than printing twice per change.
            "$fmonitor" | "$fmonitorb" | "$fmonitorh" | "$fmonitoro" => {
                let raw = args
                    .first()
                    .map(|a| self.eval_expr(a).to_i64().unwrap_or(0) as i32)
                    .unwrap_or(0);
                self.fmonitors.retain(|m| m.5 != raw);
                self.fmonitors.push((
                    name.to_string(),
                    args.to_vec(),
                    self.active_instance_scope(),
                    self.m_path(),
                    None, // fresh arm ⇒ slot-end print
                    raw,
                ));
            }
            "$monitoroff" => {
                self.monitor_paused = true;
            }
            // §18.13.3 $srandom(seed) reseeds only the calling process.
            "$srandom" => {
                if let Some(a) = args.first() {
                    let seed = self.eval_expr(a).to_u64().unwrap_or(0);
                    *self.process_rng(self.current_pid) = SvRng::from_seed(seed);
                }
            }
            // §18.13.4 $set_randstate(str): restore a state string produced by
            // $get_randstate.
            "$set_randstate" => {
                if let Some(a) = args.first() {
                    let v = self.eval_expr(a);
                    *self.process_rng(self.current_pid) = SvRng::from_state_string(&v.to_string());
                }
            }
            // Non-standard `$deposit(target, value)`: set the target's value
            // immediately, WITHOUT a persistent driver — it holds until the
            // next driver transaction overwrites it (an undriven net keeps it).
            // A plain simulator write has exactly those semantics here: the
            // settle/edge machinery propagates it, and any cont-assign driver
            // re-evaluation replaces it.
            "$deposit" => {
                if args.len() == 2 {
                    let mut v = self.eval_expr(&args[1]);
                    let w = self.infer_lhs_width(&args[0]).max(1);
                    if v.width != w {
                        v = v.resize(w);
                    }
                    self.assign_value(&args[0], &v);
                    self.ctl_note_deposit(&args[0]);
                } else {
                    eprintln!(
                        "Warning: $deposit expects (target, value) — got {} args",
                        args.len()
                    );
                }
            }
            "$monitoron" => {
                // Re-enable a previously paused monitor. Per LRM §21.2.3,
                // $monitoron always prints once immediately (even if values
                // are unchanged since the last $monitoroff).
                self.monitor_paused = false;
                self.monitor_arg_prev = None; // force immediate print
                self.check_monitor();
            }
            // §24.7 `$exit` ends the calling program only: its processes (and
            // their descendants) terminate, the other programs run on, and
            // the run ends by the implicit `$finish` once every program has
            // exited. Called from a thread that does not originate in a
            // program's initial procedure it "shall be ignored", and a
            // warning may say so.
            "$exit" => {
                if !self.program_exit(self.current_pid) {
                    self.warn_system_task_once(
                        name,
                        "Warning: $exit ignored — it was not called from a program initial procedure (IEEE 1800-2023 §24.7)",
                    );
                }
            }
            "$finish" | "$stop" => {
                // §20.2: xezim has no interactive mode; `$stop` ends the batch
                // run, reports cbEnterInteractive to VPI, and marks `saw_stop`
                // so the CLI distinguishes it from `$finish`.
                if name == "$stop" {
                    self.saw_stop = true;
                    if self.vpi_cb_mask != 0 {
                        self.vpi_note_stop();
                    }
                }
                if std::env::var("XEZIM_TRACE_FINISH").is_ok() {
                    let bt = std::backtrace::Backtrace::force_capture();
                    eprintln!(
                        "[xezim][trace] {} called at sim_time={}\n{}",
                        name, self.time, bt
                    );
                }
                self.flush_file_writes();
                self.finished = true;
            }
            "$fclose" => {
                let _ = self.close_file_handle(args);
            }
            "$fwrite" => {
                let _ = self.write_file_handle_named(args, false, "$write");
            }
            "$fwriteb" => {
                let _ = self.write_file_handle_named(args, false, "$writeb");
            }
            "$fwriteh" | "$fwritex" => {
                let _ = self.write_file_handle_named(args, false, "$writeh");
            }
            "$fwriteo" => {
                let _ = self.write_file_handle_named(args, false, "$writeo");
            }
            "$fdisplay" => {
                let _ = self.write_file_handle_named(args, true, "$display");
            }
            "$fdisplayb" => {
                let _ = self.write_file_handle_named(args, true, "$displayb");
            }
            "$fdisplayh" | "$fdisplayx" => {
                let _ = self.write_file_handle_named(args, true, "$displayh");
            }
            "$fdisplayo" => {
                let _ = self.write_file_handle_named(args, true, "$displayo");
            }
            "$fflush" => {
                let raw = args
                    .first()
                    .map(|a| self.eval_expr(a).to_i64().unwrap_or(0) as i32)
                    .unwrap_or(0);
                self.flush_channels(raw);
            }
            "$fseek" => {
                use std::io::{Seek, SeekFrom};
                let fd = args
                    .first()
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                let off = args
                    .get(1)
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
                    .unwrap_or(0);
                let whence = args
                    .get(2)
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0))
                    .unwrap_or(0);
                let from = match whence {
                    1 => SeekFrom::Current(off),
                    2 => SeekFrom::End(off),
                    _ => SeekFrom::Start(off as u64),
                };
                if let Some(f) = self.file_handles.get_mut(&fd) {
                    let result = f.seek(from);
                    self.file_io_result(fd, result);
                    self.file_eof.remove(&fd);
                    // Seeking discards pushed-back characters (§21.3.4.1
                    // NOTE: "$fseek might erase any pushed back characters").
                    self.ungetc_buf.remove(&fd);
                }
            }
            "$rewind" => {
                use std::io::{Seek, SeekFrom};
                let fd = args
                    .first()
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                if let Some(f) = self.file_handles.get_mut(&fd) {
                    let result = f.seek(SeekFrom::Start(0));
                    self.file_io_result(fd, result);
                    self.file_eof.remove(&fd);
                    self.ungetc_buf.remove(&fd);
                }
            }
            "$ungetc" => {
                let ch = args
                    .first()
                    .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as u8)
                    .unwrap_or(0);
                let fd = args
                    .get(1)
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                self.ungetc_buf.entry(fd).or_default().push(ch);
                self.clear_file_error(fd);
            }
            // §21.3.4.3 task form: scan and assign, discarding the count.
            // Previously this form had no arm at all and silently did
            // nothing — `$fscanf(fd, "%c", c);` left `c` untouched.
            "$fscanf" => {
                let _ = self.fscanf_impl(args);
            }
            "$fgets" => {
                let dest = args.first();
                let fd = args
                    .get(1)
                    .map(|a| self.eval_file_handle_arg(a))
                    .unwrap_or(0);
                // The task form assigns even an empty line and leaves EOF alone.
                let cap = dest.and_then(|d| self.fgets_dest_capacity(d));
                let line = if self.file_handles.contains_key(&fd) {
                    self.sv_read_line_capped(fd, false, cap)
                } else {
                    Vec::new()
                };
                if let Some(d) = dest {
                    self.assign_value(d, &Self::sv_string_from_bytes(&line));
                }
            }
            // §21.3.4.4 task-position `$fread(dest, fd, …)`: perform the read,
            // discard the byte count.
            "$fread" => {
                let _ = self.fread_impl(args);
            }
            "$feof" => { /* function-only; task form is a no-op */ }
            "$ferror" => {
                let _ = self.ferror_impl(args);
            }
            "$readmemh" => {
                let _ = self.read_memory_file(args, 16);
            }
            "$readmemb" => {
                let _ = self.read_memory_file(args, 2);
            }
            "$readmemd" => {
                let _ = self.read_memory_file(args, 10);
            }
            "$writememb" | "$writememh" | "$writememd" => {
                let _ = self.write_memory_file(args, name);
            }
            // §20.16 and §32.9: annotate relative to the requested instance.
            "$sdf_annotate" => {
                let path = args
                    .first()
                    .map(|a| self.system_string_arg(a))
                    .unwrap_or_default();
                let mut scope = self.active_instance_scope();
                if let Some(arg) = args.get(1)
                    && let ExprKind::Ident(h) = &arg.kind
                {
                    let name = Self::resolve_hier_name_static(h, &self.module);
                    let relative = self.instance_relative_scope(&name);
                    let local = if scope.is_empty() {
                        relative.clone()
                    } else {
                        format!("{scope}.{relative}")
                    };
                    if self.instance_by_path(&local).is_some() {
                        scope = local;
                    } else if name == self.module.name || self.instance_by_path(&relative).is_some()
                    {
                        scope = relative;
                    } else {
                        eprintln!("[SDF] annotation scope '{name}' was not found");
                        return;
                    }
                }
                let text_arg = |s: &mut Self, i: usize| {
                    args.get(i)
                        .filter(|a| !matches!(a.kind, ExprKind::Empty))
                        .map(|a| s.system_string_arg(a).trim().to_string())
                        .unwrap_or_default()
                };
                let config_file = text_arg(self, 2);
                let log_file = text_arg(self, 3);
                let mut config = super::sdf_args::Config::default();
                if !config_file.is_empty() {
                    match std::fs::read_to_string(&config_file) {
                        Ok(text) => config = super::sdf_args::parse_config(&text),
                        Err(e) => eprintln!(
                            "Warning: $sdf_annotate cannot read configuration file '{config_file}': {e}"
                        ),
                    }
                    if !config.unknown.is_empty() {
                        eprintln!(
                            "Warning: $sdf_annotate reads MTM_SPEC, SCALE_FACTORS and SCALE_TYPE \
                             from configuration file '{config_file}', not {}",
                            config.unknown.join(", ")
                        );
                    }
                }
                // An argument overrides the keyword of the file.
                let given = |arg: String, keyword: String| {
                    if arg.is_empty() { keyword } else { arg }
                };
                let mtm_text = given(text_arg(self, 4), config.mtm_spec);
                let factors_text = given(text_arg(self, 5), config.scale_factors);
                let type_text = given(text_arg(self, 6), config.scale_type);
                let select = match mtm_text.to_ascii_uppercase().as_str() {
                    "MINIMUM" => Some(super::sdf::DelaySelect::Min),
                    "TYPICAL" => Some(super::sdf::DelaySelect::Typ),
                    "MAXIMUM" => Some(super::sdf::DelaySelect::Max),
                    _ => None,
                }
                .or(self.sdf_select)
                .unwrap_or(super::sdf::DelaySelect::Typ);
                let factors = if factors_text.trim().is_empty() {
                    None
                } else {
                    let f = super::sdf_args::parse_scale_factors(&factors_text);
                    if f.is_none() {
                        self.warn_system_task_once(
                            "$sdf_annotate:scale_factors",
                            &format!(
                                "Warning: $sdf_annotate scale_factors \"{factors_text}\" is not \
                                 \"min:typ:max\" (three non-negative reals); it is ignored \
                                 (IEEE 1800-2023 §32.9)"
                            ),
                        );
                    }
                    f
                };
                let scale_type = if type_text.trim().is_empty() {
                    super::sdf_args::ScaleType::Mtm
                } else {
                    super::sdf_args::parse_scale_type(&type_text).unwrap_or_else(|| {
                        self.warn_system_task_once(
                            "$sdf_annotate:scale_type",
                            &format!(
                                "Warning: $sdf_annotate scale_type \"{type_text}\" is not \
                                 FROM_MTM, FROM_MINIMUM, FROM_TYPICAL or FROM_MAXIMUM; \
                                 FROM_MTM is used (IEEE 1800-2023 §32.9)"
                            ),
                        );
                        super::sdf_args::ScaleType::Mtm
                    })
                };
                match std::fs::read_to_string(&path).map(|text| super::sdf::parse_sdf(&text)) {
                    Err(e) => {
                        eprintln!(
                            "Fatal: $sdf_annotate cannot read SDF file '{}': {}",
                            path, e
                        );
                        self.abort_run();
                    }
                    Ok(parsed) => match parsed {
                        Err(e) => {
                            eprintln!(
                                "Fatal: $sdf_annotate cannot parse SDF file '{}': {}",
                                path, e
                            );
                            self.abort_run();
                        }
                        Ok(mut sdf) => {
                            if delay_mode() != 1 {
                                // §32.9: the selected source value still
                                // applies when the three factors default to 1.
                                if factors.is_some()
                                    || scale_type != super::sdf_args::ScaleType::Mtm
                                {
                                    super::sdf_args::scale_sdf(
                                        &mut sdf,
                                        factors.unwrap_or([1.0; 3]),
                                        scale_type,
                                    );
                                }
                                if !log_file.trim().is_empty() {
                                    let result = std::fs::File::create(log_file.trim()).and_then(|file| {
                                        let mut out = std::io::BufWriter::new(file);
                                        super::sdf_args::write_annotation_log(
                                            &mut out, &sdf, &scope, select,
                                        )?;
                                        std::io::Write::flush(&mut out)
                                    });
                                    if let Err(e) = result {
                                        eprintln!(
                                            "Warning: $sdf_annotate cannot write log file '{}': {}",
                                            log_file.trim(),
                                            e
                                        );
                                    }
                                }
                                self.sdf_annotation =
                                    Some(self.resolve_sdf(sdf, select, Some(&scope)));
                                crate::rss_trace("SDF file read");
                                self.apply_sdf_annotation_late();
                                self.sdf_annotation = None;
                                crate::rss_trace("SDF annotated");
                            }
                        }
                    },
                }
            }
            "$dumpfile" => {
                if let Some(arg) = args.first() {
                    // §21.7.2.1: the file name is any string-valued expression
                    // — a `string` VARIABLE (`$dumpfile(vcdfn)`) must use its
                    // value, not silently fall back to "dump.vcd".
                    let path = self.system_string_arg(arg);
                    self.vcd_file = if path.is_empty() {
                        Some("dump.vcd".to_string())
                    } else {
                        Some(path)
                    };
                }
            }
            // The FSDB dump tasks mapped onto xezim's native FST dump
            // machinery (FSDB is a proprietary format; FST is the closest
            // compact binary equivalent, and common waveform viewers read it).
            // The rewritten path swaps a .fsdb extension for .fst.
            "$fsdbDumpfile" => {
                let path = args
                    .first()
                    .map(|a| self.system_string_arg(a))
                    .unwrap_or_default();
                let path = if path.is_empty() {
                    "xezim.fst".to_string()
                } else if let Some(stem) = path.strip_suffix(".fsdb") {
                    format!("{}.fst", stem)
                } else {
                    format!("{}.fst", path)
                };
                self.warn_system_task_once(
                    "$fsdbDump(note)",
                    &format!(
                        "Note: $fsdbDumpfile is not FSDB — writing FST to {} instead",
                        path
                    ),
                );
                self.fst_file = Some(path);
            }
            // `$fsdbDumpvars([depth[, scope]...])` — starts the FST dump.
            // Scope arguments narrow the dump like $dumpvars; the depth
            // argument is accepted but not depth-filtered (whole subtree).
            "$fsdbDumpvars" => {
                if self.fst_file.is_none() {
                    self.fst_file = Some("xezim.fst".to_string());
                }
                self.warn_system_task_once(
                    "$fsdbDump(note)",
                    &format!(
                        "Note: $fsdbDumpfile is not FSDB — writing FST to {} instead",
                        self.fst_file.clone().unwrap_or_default()
                    ),
                );
                let mut scopes: Vec<String> = Vec::new();
                for a in args.iter().skip(1) {
                    // A plain identifier keeps the signal resolver, which knows
                    // the current-scope and package binding of a bare name. An
                    // INDEXED path is not an `ExprKind::Ident` at all — the
                    // parser builds `Index`/`MemberAccess` around it — so it
                    // used to be dropped here without a word and the dump fell
                    // back to the whole design; `dump_scope_arg` is the
                    // `$dumpvars` renderer for that spelling.
                    let name = match &a.kind {
                        ExprKind::Ident(hier)
                            if hier.root.as_deref() != Some("$root")
                                && hier.path.len() == 1
                                && hier.path[0].selects.is_empty() =>
                        {
                            let s = self.resolve_hier_name(hier);
                            (!s.is_empty()).then(|| s.to_string())
                        }
                        _ => self.dump_scope_arg(a),
                    };
                    match name {
                        Some(s) => scopes.push(s),
                        None => {
                            let text = self.expr_snippet_in(a, None);
                            self.warn_system_task_once(
                                &format!("$fsdbDumpvars arg {text}"),
                                &format!(
                                    "Warning: $fsdbDumpvars argument '{text}' is not a scope or \
                                     variable name and was ignored"
                                ),
                            );
                        }
                    }
                }
                // Same fail-closed rule as `$dumpvars`: an empty scope list
                // means "no filter", not "select nothing".
                self.fst_dump_none = false;
                if args.len() > 1 && scopes.is_empty() {
                    self.warn_system_task_once(
                        "$fsdbDumpvars no usable argument",
                        "Warning: no $fsdbDumpvars argument named a scope or variable, so the \
                         dump selects nothing (an empty scope list would dump the whole design)",
                    );
                    self.fst_dump_none = true;
                }
                self.fst_scopes = scopes;
                if self.fst_writer.is_none() {
                    self.fst_start_dump();
                }
            }
            // The VPD (vcdplus) control tasks mapped onto the plain VCD
            // machinery: on first use starts a VCD dump of the whole design
            // into "vcdplus.vcd"; later calls resume/suspend like
            // $dumpon/$dumpoff.
            "$vcdpluson" => {
                self.warn_system_task_once(
                    "$vcdpluson",
                    "Note: $vcdpluson is not VPD — writing VCD to vcdplus.vcd instead",
                );
                if self.vcd_writer.is_none() {
                    if self.vcd_file.is_none() {
                        self.vcd_file = Some("vcdplus.vcd".to_string());
                    }
                    self.vcd_filter_scopes = Vec::new();
                    self.vcd_dump_none = false;
                    self.vcd_dump_depth = 0;
                    self.vcd_earlier_selections.clear();
                    self.vcd_start_dump();
                } else {
                    self.vcd_dump_on();
                }
            }
            "$vcdplusoff" => {
                self.vcd_dump_off();
            }
            "$dumpvars" => {
                // §21.7.1.4 `$dumpvars(level, scope_or_var, ...)`.
                // arg[0] is the DEPTH: 0 = every level below each named scope,
                // N = N levels starting at it. args[1..] are scope or signal
                // names; with none, the whole design is dumped.
                let depth = args
                    .first()
                    .and_then(|a| self.eval_expr(a).to_u64())
                    .unwrap_or(0) as u32;
                let mut filter_scopes: Vec<String> = Vec::new();
                for a in args.iter().skip(1) {
                    match self.dump_scope_arg(a) {
                        // The argument names a SCOPE or a VARIABLE. Join it
                        // verbatim — `resolve_hier_name` is a SIGNAL resolver
                        // whose scope-stripping heuristics collapsed
                        // `tb.u_m.u_i` to the leaf `u_i`, so a hierarchical
                        // `$dumpvars(0, top.a.b)` selected nothing.
                        // `dump_filter_prefixes` strips the top-module prefix.
                        Some(s) => filter_scopes.push(s),
                        None => {
                            let text = self.expr_snippet_in(a, None);
                            self.warn_system_task_once(
                                &format!("$dumpvars arg {text}"),
                                &format!(
                                    "Warning: $dumpvars argument '{text}' is not a scope or \
                                     variable name and was ignored"
                                ),
                            );
                        }
                    }
                }
                // An EMPTY filter list means "no filter" — the whole design. So
                // when the user DID name arguments and not one of them survived
                // as a name, the run must not fail open into a full dump: say
                // so, and select nothing.
                let dump_none = args.len() > 1 && filter_scopes.is_empty();
                if dump_none {
                    self.warn_system_task_once(
                        "$dumpvars no usable argument",
                        "Warning: no $dumpvars argument named a scope or variable, so the dump \
                         selects nothing (an empty $dumpvars filter would dump the whole \
                         design)",
                    );
                }
                // §21.7.1.2: "$dumpvars can be invoked as often as desired
                // throughout the model ... but the execution of all the
                // $dumpvars tasks shall be at the same simulation time", and
                // dumping starts at the end of that time unit, so a further
                // call at the start time adds its objects: restart the dump
                // with every selection. A call at a later time stays a
                // checkpoint of the running dump (`vcd_start_dump`).
                if self.vcd_writer.is_some() && self.vcd_start_time == self.time {
                    if !self.vcd_dump_none {
                        let earlier = std::mem::take(&mut self.vcd_filter_scopes);
                        self.vcd_earlier_selections
                            .push((earlier, self.vcd_dump_depth));
                    }
                    // Dropping the writer flushes it and joins its thread
                    // before the file is created again.
                    self.vcd_writer = None;
                } else if self.vcd_writer.is_none() {
                    self.vcd_earlier_selections.clear();
                }
                self.vcd_dump_none = dump_none;
                self.vcd_filter_scopes = filter_scopes;
                self.vcd_dump_depth = depth;
                self.vcd_start_dump();
            }
            "$dumpoff" => {
                self.vcd_dump_off();
            }
            "$dumpon" => {
                self.vcd_dump_on();
            }
            "$dumpall" => {
                self.vcd_dump_all();
            }
            "$dumpflush" => {
                // §21.7.1.6: wait until preceding output is readable.
                if let Some(w) = self.vcd_writer.as_mut() {
                    let _ = w.flush_sync();
                }
            }
            "$dumpports" | "$dumpportsoff" | "$dumpportson" | "$dumpportsall"
            | "$dumpportsflush" | "$dumpportslimit" => self.dumpports_task(name, args),
            "$dumplimit" => {
                // §21.7.1.8: cap the dump at N bytes.
                self.vcd_limit = args.first().and_then(|a| self.eval_expr(a).to_u64());
            }
            "$sscanf" => {
                if args.len() >= 2 {
                    let src_str = if let ExprKind::StringLiteral(t) = &args[0].kind {
                        t.clone()
                    } else {
                        self.eval_expr(&args[0]).to_sv_string()
                    };
                    let fmt = if let ExprKind::StringLiteral(f) = &args[1].kind {
                        f.clone()
                    } else {
                        self.eval_expr(&args[1]).to_sv_string()
                    };
                    let _ = self.sv_sscanf(&src_str, &fmt, &args[2..]);
                }
            }
            // §20.15 stochastic-analysis tasks. All four write an output status
            // code (Table 20-11) to their last argument; `$q_remove`/
            // `$q_exam` additionally write their job/stat outputs.
            "$q_initialize" => {
                let status = self.q_initialize_impl(args);
                self.assign_q_status(args, 3, status);
            }
            "$q_add" => {
                let status = self.q_add_impl(args);
                self.assign_q_status(args, 3, status);
            }
            "$q_remove" => {
                let status = self.q_remove_impl(args);
                self.assign_q_status(args, 3, status);
            }
            "$q_exam" => {
                let status = self.q_exam_impl(args);
                self.assign_q_status(args, 3, status);
            }
            // §20.17.1 `$system` as a TASK (return value discarded). Invokes
            // the host shell; with no argument calls system(NULL).
            "$system" => {
                let _ = self.system_impl(args);
            }
            // §20.17.2 `$stacktrace` as a TASK: displays the call-stack text.
            "$stacktrace" => {
                let trace = self.stacktrace_text();
                self.record_output(trace.clone());
                self.stdout_writeln(&trace);
            }
            // -- recognized-but-unsupported system tasks (warn once each with
            // a specific reason; NOT silently ignored, NOT the generic
            // unknown-task diagnostic). Wording avoids the word "err\u{6f}r"
            // so log-grepping harnesses don't reclassify a passing run.
            // §20.11/§20.12 assertion control.
            "$asserton"
            | "$assertoff"
            | "$assertkill"
            | "$assertcontrol"
            | "$assertpasson"
            | "$assertpassoff"
            | "$assertfailon"
            | "$assertfailoff"
            | "$assertnonvacuouson"
            | "$assertvacuousoff" => {
                self.exec_assert_control(name, args);
            }
            // Checkpoints, taken or restored at the end of the time slot.
            // `$incsave` writes a full checkpoint.
            "$save" | "$restart" | "$incsave" => {
                let path = args
                    .first()
                    .map(|a| self.system_string_arg(a))
                    .unwrap_or_default();
                if path.is_empty() {
                    let msg = format!("Warning: {} ignored — it needs a file name", name);
                    self.warn_system_task_once(name, &msg);
                } else if name == "$restart" {
                    self.checkpoint_ops
                        .push(super::checkpoint::CheckpointOp::Restart(path));
                } else {
                    self.checkpoint_requested = true;
                    self.checkpoint_ops
                        .push(super::checkpoint::CheckpointOp::Save(path));
                }
            }
            // Annex D: the data come from the string arguments.
            "$sreadmemb" => self.sread_memory(args, 2),
            "$sreadmemh" => self.sread_memory(args, 16),
            "$getpattern" => {
                self.warn_system_task_once(
                    name,
                    "Warning: $getpattern ignored — it is a function for a continuous assignment",
                );
            }
            // §20.14 (#1839) `$countdrivers` in statement position populates
            // its optional output arguments identically to the function form.
            "$countdrivers" => {
                let _ = self.eval_countdrivers(args);
            }
            // §21.2 / IEEE 1364 §17.5 (#1839): scope & variable inspection tasks.
            "$scope" => self.exec_scope_task(args),
            "$showscopes" => self.exec_showscopes_task(args),
            "$showvars" => self.exec_showvars_task(args),
            "$list" => self.exec_list_task(args),
            "$key" | "$nokey" | "$log" | "$nolog" => self.session_file_task(name, args),
            "$input" => {
                self.warn_system_task_once(
                    name,
                    "Warning: $input ignored — there is no interactive mode to read commands",
                );
            }
            // §20.16.
            _ if let Some(pla) = pla::Pla::parse(name) => self.pla_task(pla, name, args),
            // A `$name` a VPI module registered with `vpi_register_systf`.
            // Checked last so a builtin always wins.
            _ if self.vpi_systf_registered(name) => {
                let span = vpi_api::take_task_call_span();
                self.vpi_call_systf(name, args, span);
            }
            // §40.3.2.3 cbUnresolvedSystf may register the name.
            _ if self.vpi_cb_mask != 0 && self.vpi_resolve_unknown_systf(name) => {
                let span = vpi_api::take_task_call_span();
                self.vpi_call_systf(name, args, span);
            }
            _ => {
                self.warn_unknown_system_task(name, args);
            }
        }
    }

    /// Hierarchical scope name of the currently running process, for the
    /// context line of §20.10 severity messages and §20.17.2 `$stacktrace`.
    /// Mirrors the resolution used by `$printtimescale`.
    pub(super) fn severity_scope(&self) -> String {
        // The reference reports the same scope `%m` names.
        self.m_path()
    }

    /// The path an instance argument spells (§20.4.1): `u`, `u.v`, `top.u`
    /// or an element of an instance array, `u[1].v`, each select a constant.
    fn instance_arg_path(&mut self, e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Paren(inner) => self.instance_arg_path(inner),
            ExprKind::Ident(h) => {
                let mut path = String::new();
                for seg in &h.path {
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(&seg.name.name);
                    for sel in &seg.selects {
                        path.push_str(&format!("[{}]", self.eval_expr(sel).to_i64()?));
                    }
                }
                Some(path)
            }
            ExprKind::Index { expr, index } => {
                let base = self.instance_arg_path(expr)?;
                Some(format!("{base}[{}]", self.eval_expr(index).to_i64()?))
            }
            ExprKind::MemberAccess(ma) => {
                let base = self.instance_arg_path(&ma.expr)?;
                Some(format!("{base}.{}", ma.member.name))
            }
            _ => None,
        }
    }

    /// Split `$fatal` arguments into `(message_args, finish_number)` per LRM
    /// 20.10: if the first argument is an integer literal whose value is 0, 1,
    /// or 2, it is the finish_number (diagnostics level, §20.2) and the
    /// remaining arguments form the `$display`-style message; otherwise every
    /// argument is the message and finish_number defaults to 1.
    pub(super) fn fatal_msg_args<'a>(&mut self, args: &'a [Expression]) -> (&'a [Expression], i32) {
        if let Some(first) = args.first() {
            if let ExprKind::Number(__n) = &first.kind
                && let NumberLiteral::Integer {
                    value,
                    base: NumberBase::Decimal,
                    ..
                } = &**__n
            {
                if let Ok(n) = value.parse::<i64>() {
                    if (0..=2).contains(&n) {
                        return (&args[1..], n as i32);
                    }
                }
            }
        }
        (args, 1)
    }

    /// §20.11: issue diagnostics once, before any initial process starts.
    pub fn report_elab_system_tasks(&mut self) {
        for task in std::mem::take(&mut self.module.elab_system_tasks) {
            let severity = match task.name.as_str() {
                "$info" => "Info",
                "$warning" => "Warning",
                "$error" => "Error",
                "$fatal" => "Fatal",
                _ => continue,
            };
            let saved = std::mem::replace(&mut self.current_scope, task.scope);
            let args = if severity == "Fatal" {
                self.fatal_msg_args(&task.args).0
            } else {
                &task.args
            };
            let body = if args.is_empty() { String::new() } else { self.format_args(args, "$display") };
            let scope = self.severity_scope();
            self.emit_severity_text_in(severity, &body, &scope);
            self.current_scope = saved;
            if matches!(severity, "Error" | "Fatal") {
                self.compile_errors.push(format!("{} in {scope}: {body}", task.name));
                if severity == "Fatal" {
                    break;
                }
            }
        }
    }

    /// Emit a §20.10 severity-system-task message. Formats the user
    /// `$display`-style arguments and prefixes a `** <Severity>:` tag plus a
    /// context line (sim time + hierarchical scope). Routed to both the
    /// captured output log and stdout, exactly like `$display`.
    pub(super) fn emit_severity(&mut self, severity: &str, args: &[Expression]) {
        let body = if args.is_empty() {
            String::new()
        } else {
            self.format_args(args, "$display")
        };
        self.emit_severity_text(severity, &body);
    }

    /// End the run on a run-time error the simulator itself reports and
    /// cannot continue past: a null handle a process body reads through or
    /// calls a method on (§8.4), a loop or delta cycle that can never let
    /// time advance, an SDF file `$sdf_annotate` cannot read, or a failed
    /// internal consistency check. Like `$fatal` (§20.10), such an error ends
    /// the simulation with a failing exit status, not 0.
    #[cold]
    #[inline(never)]
    pub(super) fn abort_run(&mut self) {
        self.saw_fatal = true;
        self.finished = true;
    }

    /// `emit_severity` with the message already formatted.
    pub(super) fn emit_severity_text(&mut self, severity: &str, body: &str) {
        let scope = self.severity_scope();
        self.emit_severity_text_in(severity, body, &scope);
    }

    /// `emit_severity_text` naming `scope` in the context line.
    pub(super) fn emit_severity_text_in(&mut self, severity: &str, body: &str, scope: &str) {
        // §20.10, §20.4.3: the current time, scaled from the tick counter.
        let time_s = self.format_current_time_parts().0;
        let line = if body.is_empty() {
            format!("** {}", severity)
        } else {
            format!("** {}: {}", severity, body)
        };
        let ctx = format!("   Time: {}  Scope: {}", time_s.trim(), scope);
        // §20.10: record severity occurrences so the process exit status can
        // reflect them. `$fatal` carries an explicit finish/status semantic and
        // must not exit 0; `$error` is counted so `--error-exit` can promote it.
        match severity {
            "Fatal" => self.saw_fatal = true,
            "Error" => self.error_count = self.error_count.saturating_add(1),
            _ => {}
        }
        self.record_output(line.clone());
        self.record_output(ctx.clone());
        self.stdout_writeln(&line);
        self.stdout_writeln(&ctx);
        // §20.10: `$error` / `$fatal` are run-time errors — §40.3.2.3 cbError.
        if self.vpi_cb_mask & vpi_cb::m(vpi_cb::CB_ERROR) != 0
            && matches!(severity, "Error" | "Fatal")
        {
            self.vpi_notify_error(&line);
        }
    }

    /// Write a §20.15 status code to output argument `idx` (if present). The
    /// status is an `int`; stored as a 32-bit unsigned (sign bit preserved
    /// via two's complement for the -1 sentinel some stats use).
    pub(super) fn assign_q_status(&mut self, args: &[Expression], idx: usize, status: i64) {
        if let Some(out) = args.get(idx) {
            self.assign_value(out, &Value::from_u64(status as u32 as u64, 32));
        }
    }

    /// §20.15.1 `$q_initialize(q_id, q_type, max_length, status)`. Creates a
    /// new queue. Status codes: 0 OK, 4 unsupported type, 5 length<=0,
    /// 6 duplicate q_id (Table 20-11).
    pub(super) fn q_initialize_impl(&mut self, args: &[Expression]) -> i64 {
        let qid = args
            .first()
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let qtype = args
            .get(1)
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let maxlen = args
            .get(2)
            .map(|a| self.eval_expr(a).to_i64().unwrap_or(0))
            .unwrap_or(0);
        if qtype != 1 && qtype != 2 {
            return 4; // unsupported queue type
        }
        if maxlen <= 0 {
            return 5; // specified length <= 0
        }
        if self.queues.contains_key(&qid) {
            return 6; // duplicate q_id
        }
        self.queues.insert(
            qid,
            StochasticQueue {
                q_type: qtype,
                max_length: maxlen,
                ..Default::default()
            },
        );
        0
    }

    /// §20.15.2 `$q_add(q_id, job_id, inform_id, status)`. Enqueues an entry
    /// tagged with the current sim time (for wait statistics). Status codes:
    /// 0 OK, 1 queue full, 2 undefined q_id.
    pub(super) fn q_add_impl(&mut self, args: &[Expression]) -> i64 {
        let qid = args
            .first()
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let job = args
            .get(1)
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let inform = args
            .get(2)
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        // §20.15: queue timing statistics are in the same time basis as $time
        // (the current scope's time unit), not raw simulator ticks. A `#10` in a
        // 1ns design therefore contributes a wait of 10, not 10000 (ps ticks).
        let now = self.time_in_current_unit() as i64;
        let Some(q) = self.queues.get_mut(&qid) else {
            return 2;
        };
        if q.entries.len() >= q.max_length as usize {
            return 1; // queue full
        }
        // inter-arrival statistics (§20.15.5 code 2)
        q.arrivals += 1;
        if let Some(last) = q.last_arrival_tick {
            q.sum_interarrival += now.saturating_sub(last) as i128;
        }
        q.last_arrival_tick = Some(now);
        q.entries.push_back((job, inform, now));
        if q.entries.len() > q.max_len_seen {
            q.max_len_seen = q.entries.len();
        }
        0
    }

    /// §20.15.3 `$q_remove(q_id, job_id, inform_id, status)`. Dequeues per the
    /// queue type (1=FIFO front, 2=LIFO back), writing the entry's job_id and
    /// inform_id to the output arguments, and accumulating wait statistics.
    /// Status codes: 0 OK, 2 undefined q_id, 3 queue empty.
    pub(super) fn q_remove_impl(&mut self, args: &[Expression]) -> i64 {
        let qid = args
            .first()
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let now = self.time_in_current_unit() as i64;
        // Dequeue + update statistics while holding the mutable queue borrow,
        // then drop it before assigning the output arguments (which borrow
        // `self` again via assign_value).
        let (job, inform, status) = match self.queues.get_mut(&qid) {
            None => (0i64, 0i64, 2i64), // undefined q_id
            Some(q) => {
                let popped = if q.q_type == 2 {
                    q.entries.pop_back()
                } else {
                    q.entries.pop_front()
                };
                match popped {
                    None => (0, 0, 3), // queue empty
                    Some((job, inform, arrival)) => {
                        let wait = now - arrival;
                        // shortest wait over removed jobs (code 4)
                        q.shortest_wait_ever = Some(match q.shortest_wait_ever {
                            Some(w) => w.min(wait),
                            None => wait,
                        });
                        q.sum_wait_removed += wait as i128;
                        q.count_wait_removed += 1;
                        (job, inform, 0)
                    }
                }
            }
        };
        if status == 0 {
            if let Some(out) = args.get(1) {
                self.assign_value(out, &Value::from_u64(job as u32 as u64, 32));
            }
            if let Some(out) = args.get(2) {
                self.assign_value(out, &Value::from_u64(inform as u32 as u64, 32));
            }
        }
        status
    }

    /// §20.15.5 `$q_exam(q_id, q_stat_code, q_stat_value, status)`. Writes the
    /// requested statistic (Table 20-10) to `q_stat_value`. The
    /// time-influenced codes (2/4/5/6) return -1 when insufficient samples
    /// exist; the LRM leaves their exact computation implementation-defined.
    pub(super) fn q_exam_impl(&mut self, args: &[Expression]) -> i64 {
        let qid = args
            .first()
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let code = args
            .get(1)
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let now = self.time_in_current_unit() as i64;
        // Compute the statistic while borrowing the queue, then drop the
        // borrow before assigning the output (which re-borrows `self`).
        let (val, status) = match self.queues.get(&qid) {
            None => (0i64, 2i64), // undefined q_id
            Some(q) => {
                let v: i64 = match code {
                    1 => q.entries.len() as i64, // current length
                    2 => {
                        if q.arrivals >= 2 {
                            // mean interarrival
                            (q.sum_interarrival / (q.arrivals - 1) as i128) as i64
                        } else {
                            -1
                        }
                    }
                    3 => q.max_len_seen as i64, // maximum length
                    4 => q.shortest_wait_ever.unwrap_or(-1), // shortest wait ever
                    // §20.15.5: measure the remaining jobs at the time of the query.
                    5 => q
                        .entries
                        .iter()
                        .map(|(_, _, t)| now - *t)
                        .max()
                        .unwrap_or(-1),
                    6 => {
                        if q.count_wait_removed >= 1 {
                            // average wait time
                            (q.sum_wait_removed / q.count_wait_removed as i128) as i64
                        } else {
                            -1
                        }
                    }
                    _ => 0,
                };
                (v, 0)
            }
        };
        if let Some(out) = args.get(2) {
            self.assign_value(out, &Value::from_u64(val as u32 as u64, 32));
        }
        status
    }

    /// §20.15.4 `$q_full(q_id, status)` — system FUNCTION. Returns 1 if the
    /// queue is full, 0 otherwise; also writes the status code. Status codes:
    /// 0 OK, 2 undefined q_id.
    pub(super) fn q_full_impl(&mut self, args: &[Expression]) -> (i64, i64) {
        let qid = args
            .first()
            .map(|a| self.eval_expr(a).to_u64().unwrap_or(0) as i64)
            .unwrap_or(0);
        let Some(q) = self.queues.get(&qid) else {
            return (0, 2);
        };
        let full = if q.entries.len() >= q.max_length as usize {
            1
        } else {
            0
        };
        (full, 0)
    }

    /// §20.17.1 `$system`. Invokes the host POSIX shell on the command string
    /// (via `sh -c <cmd>`, mirroring C `system()`); with no argument calls
    /// `system(NULL)` (returns nonzero when a shell is available). Returns the
    /// command's exit status as an `int`.
    pub(super) fn system_impl(&mut self, args: &[Expression]) -> i32 {
        self.flush_file_writes();
        match args.first() {
            None => 1, // system(NULL): a shell is available
            Some(a) => {
                let cmd = self.system_string_arg(a);
                match std::process::Command::new("sh")
                    .arg("-c")
                    .arg(&cmd)
                    .status()
                {
                    Ok(s) => s.code().unwrap_or(-1),
                    Err(_) => -1,
                }
            }
        }
    }

    /// §20.17.2 `$stacktrace` text. Content is implementation-defined; xezim
    /// reports the current hierarchical scope (the deepest frame it models at
    /// runtime) in a `Call Stack:`/`A total of N stack frames` envelope. The
    /// task form prints this; the function form returns it as a string.
    pub(super) fn stacktrace_text(&self) -> String {
        let scope = match self.process_scope_hint.get(&self.current_pid) {
            Some(s) => self.hier_path(s),
            None => self.module.name.clone(),
        };
        format!(
            "Call Stack:\nModule {}\n\nA total of 1 stack frames are displayed.\n",
            scope
        )
    }

    /// The declaring scope's unit exponent of a `$time` or `$stime` read
    /// rewritten for a package, class or compilation-unit subroutine
    /// (`$__xz_time_at(u)`, §3.14.2.3) that `e` computes from.
    fn scoped_time_unit(e: &Expression) -> Option<i32> {
        match &e.kind {
            ExprKind::SystemCall(bx_system_call1)
                if matches!(bx_system_call1.name.as_str(), "$__xz_time_at" | "$__xz_stime_at")
                    && bx_system_call1.args.len() == 1 =>
            {let (_name, args) = (&bx_system_call1.name, &bx_system_call1.args);
                match &args[0].kind {
                    ExprKind::Number(__n) if matches!(&**__n, NumberLiteral::Real(_)) => {
                        let NumberLiteral::Real(u) = &**__n else { unreachable!() };
                        Some(*u as i32)
                    }
                    _ => None,
                }
            }
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                Self::scoped_time_unit(inner)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::scoped_time_unit(left).or_else(|| Self::scoped_time_unit(right))
            }
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => Self::scoped_time_unit(then_expr).or_else(|| Self::scoped_time_unit(else_expr)),
            _ => None,
        }
    }

    pub(super) fn format_args(&mut self, args: &[Expression], tn: &str) -> String {
        if args.is_empty() {
            return String::new();
        }
        let r = if tn.ends_with('b') {
            'b'
        } else if tn.ends_with('h') {
            'h'
        } else if tn.ends_with('o') {
            'o'
        } else {
            'd'
        };
        // IEEE 1800-2017 §21.2.1.2: the display-family argument list is walked
        // left to right. A string LITERAL is a format spec whose `%`
        // directives consume the following arguments; any argument not
        // consumed by a preceding format prints in the task's default radix.
        // Several format strings may interleave in one call —
        // `$swrite(s, "Hex %h ", h, "Bin %b ", b, "Done.")` — and nothing is
        // separated by implicit spaces. (Previously only the first format
        // string was honoured and every leftover argument was dropped.)
        let mut result = String::new();
        let mut i = 0usize;
        while i < args.len() {
            let a = &args[i];
            // §21.2.1: a null argument (two adjacent commas, or a comma
            // next to a parenthesis) that no format specifier consumes
            // displays a single space: `$display("a", , "b")` prints `a b`.
            if matches!(a.kind, ExprKind::Empty) {
                result.push(' ');
                i += 1;
                continue;
            }
            if let ExprKind::StringLiteral(fmt) = &a.kind {
                let fmt = fmt.clone();
                let (s, used) = self.format_string_consumed(&fmt, &args[i + 1..], tn);
                result.push_str(&s);
                i += 1 + used;
                continue;
            }
            // A leading string-valued EXPRESSION acts as the format spec — a
            // ternary `cond ? "%0df" : "%0db"`, a string variable, the result
            // of another `$sformatf`, etc. (riscv-dv's branch-label code uses
            // the ternary form.) Later string-valued arguments emit their
            // text: `$fwrite(fd, {str, "\n"})` writes text, not a number.
            if i == 0 && (self.expr_is_string_valued(a) || self.builtin_method_returns_string(a)) {
                let fmt = self.eval_expr(a).to_sv_string();
                let (s, used) = self.format_string_consumed(&fmt, &args[1..], tn);
                result.push_str(&s);
                i += 1 + used;
                continue;
            }
            let v = self.eval_expr(a);
            if self.expr_is_string_valued(a) || self.builtin_method_returns_string(a) {
                result.push_str(&v.to_sv_string());
            } else {
                // A real argument prints as a real under every default
                // radix (`$displayh(r)`), as the reference simulator does.
                result.push_str(&match r {
                    'b' if !v.is_real => v.to_bin_string(),
                    'h' if !v.is_real => v.to_hex_string(),
                    'o' if !v.is_real => Self::bin_to_oct_string(&v.to_bin_string()),
                    // §21.2.1.2: an unconsumed argument prints in the task's
                    // default DECIMAL format — which has the type's default
                    // field width, space-padded (`$display("x=", v)` of a
                    // 16-bit 677 is "x=  677", matching the reference
                    // simulator), not the %0d minimal form.
                    _ => {
                        let core = v.to_dec_string();
                        let dw = Self::dec_default_width(v.width, v.is_signed);
                        if core.len() >= dw {
                            core
                        } else {
                            format!("{}{}", " ".repeat(dw - core.len()), core)
                        }
                    }
                });
            }
            i += 1;
        }
        result
    }

    // §6.16, §6.19.5: classify built-in methods by receiver so a user
    // function with the same name keeps its declared return type.
    fn string_builtin_result(&mut self, func: &Expression) -> bool {
        let name = match &func.kind {
            ExprKind::MemberAccess(m) => m.member.name.as_str(),
            ExprKind::Ident(h) if h.path.len() > 1 => h.path.last().unwrap().name.name.as_str(),
            _ => return false,
        };
        if !matches!(name, "name" | "toupper" | "tolower" | "substr") {
            return false;
        }
        let Some(recv) = Self::method_call_receiver(func) else { return false };
        if name == "name" {
            self.enum_receiver_type(&recv).is_some()
        } else {
            self.operand_is_string(&recv)
        }
    }

    /// Best-effort check that an expression evaluates to a SystemVerilog string
    /// (so `$write`/`$fwrite` without a format string emits text, not a number).
    /// [`Self::expr_is_string_valued`] for an OPERATOR operand, minus the
    /// character selects: `s[i]` on a scalar string is a `byte` (§6.16.3),
    /// so `s[0] < 0` is an integral, signed comparison, not a text one.
    pub(super) fn operand_is_string(&mut self, expr: &Expression) -> bool {
        if matches!(&expr.kind, ExprKind::Index { expr: base, .. } if matches!(base.kind, ExprKind::Index { .. }))
            && self.string_chain_scalar(expr)
        {
            return true;
        }
        if let ExprKind::Call(call) = &expr.kind
            && self.string_builtin_result(&call.func)
        {
            return true;
        }
        if !self.expr_is_string_valued(expr) {
            return false;
        }
        match &expr.kind {
            ExprKind::Index { expr: base, .. } => !self.string_char_receiver_is_scalar(base),
            _ => true,
        }
    }

    /// A call of a built-in method whose result type is `string`: `substr`,
    /// `toupper` and `tolower` on a string receiver (§6.16.8 to §6.16.10),
    /// or `name` on an enumeration receiver (§6.19.5.6), with or without
    /// parentheses (§13.5.5). Such a result is a string, so a display task
    /// prints it as text when no format specification consumes it
    /// (§21.2.1.2), not as one decimal number made of its bytes.
    pub(super) fn builtin_method_returns_string(&mut self, expr: &Expression) -> bool {
        let (recv, method, nargs): (std::borrow::Cow<Expression>, &str, usize) = match &expr.kind {
            ExprKind::Paren(inner) => return self.builtin_method_returns_string(inner),
            ExprKind::Call(call) => match &call.func.kind {
                ExprKind::MemberAccess(ma) => {
                    (std::borrow::Cow::Borrowed(&*ma.expr), ma.member.name.as_str(), call.args.len())
                }
                ExprKind::Ident(h) if h.path.len() >= 2 && h.root.is_none() => {
                    let mut r = h.clone();
                    let last = r.path.pop().expect("path has two segments");
                    if !last.selects.is_empty() {
                        return false;
                    }
                    let m = h.path.last().map(|s| s.name.name.as_str()).unwrap_or("");
                    (
                        std::borrow::Cow::Owned(Expression::new(ExprKind::Ident(r), call.func.span)),
                        m,
                        call.args.len(),
                    )
                }
                _ => return false,
            },
            // A parenless `e.name` (§13.5.5).
            ExprKind::MemberAccess(ma) if ma.member.name == "name" => {
                (std::borrow::Cow::Borrowed(&*ma.expr), "name", 0)
            }
            ExprKind::Ident(h)
                if h.path.len() >= 2
                    && h.root.is_none()
                    && h.path.last().is_some_and(|s| s.name.name == "name" && s.selects.is_empty()) =>
            {
                let mut r = h.clone();
                r.path.pop();
                (
                    std::borrow::Cow::Owned(Expression::new(ExprKind::Ident(r), expr.span)),
                    "name",
                    0,
                )
            }
            _ => return false,
        };
        match method {
            "substr" | "toupper" | "tolower" => {
                self.expr_is_string_valued(&recv) || self.builtin_method_returns_string(&recv)
            }
            "name" if nargs == 0 => self.enum_receiver_type(&recv).is_some(),
            _ => false,
        }
    }

    pub(super) fn expr_is_string_valued(&self, expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::StringLiteral(_) => true,
            // `{a, b, ...}`: a string concatenation if any operand is a string.
            ExprKind::Concatenation(parts) => parts.iter().any(|p| self.expr_is_string_valued(p)),
            ExprKind::SystemCall(bx_system_call2) => { let (name, args) = (&bx_system_call2.name, &bx_system_call2.args); match name.as_str() {
                "$sformatf" | "$psprintf" => true,
                "$__xz_type_cast" | "$__xz_named_cast" => self.cast_arg_is_string(args),
                _ => false,
            } },
            ExprKind::Replication(bx_replication) => { let exprs = &bx_replication.exprs; exprs
                .iter()
                .any(|p| !matches!(p.kind, ExprKind::StringLiteral(_)) && self.expr_is_string_valued(p)) },
            ExprKind::Paren(inner) => self.expr_is_string_valued(inner),
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => self.expr_is_string_valued(then_expr) || self.expr_is_string_valued(else_expr),
            // A bare or member reference whose declared type is `string`, or an
            // element of a string-typed queue/array.
            ExprKind::Ident(h) => {
                // The `string_signals` set is flat and name-global. Inside a
                // class method a bare property of `this` shadows same-named
                // module-scope signals (§6.21), and the flat set cannot
                // distinguish specializations of a parameterized class: a
                // string-typed `T val` formal of `uvm_resource_db#(string)`
                // poisons the bare name for `uvm_resource#(<enum>)`'s `val`
                // property, routing an enum `val == t` through the TEXT
                // comparison where `X == 0` compares equal. When the name is
                // a property of the current instance's class (and no local
                // formal shadows it), the class-aware probes below decide.
                let name = self.resolve_hier_name(h);
                let bare = h.path.len() == 1;
                let frame = bare.then(|| self.frame_index_in_method(&name)).flatten();
                let task_string = frame.and_then(|i| self.task_frame_string_flag_at(i, &name));
                let global_string = self.string_signals.contains(&*name);
                let class_prop_over_flat = bare
                    && global_string
                    && matches!(self.class_context_stack.last(), Some(Some(_)))
                    && {
                        // §6.21: only the current method's frames can shadow
                        // its property. Use the spelling of the property here.
                        let leaf = h.path[0].name.name.as_str();
                        let shadowed = if leaf == name.as_ref() {
                            frame.is_some()
                        } else {
                            self.frame_index_in_method(leaf).is_some()
                        };
                        !shadowed
                            && self
                                .this_stack
                                .last()
                                .copied()
                                .flatten()
                                .and_then(|hh| self.heap.get(hh).and_then(|c| c.as_ref()))
                                .is_some_and(|inst| {
                                    self.class_declares_property(&inst.class_name, leaf)
                                })
                    };
                (!class_prop_over_flat && task_string.unwrap_or(global_string))
                    || self.class_member_is_string(expr)
                    || self.ident_type_is_string(h, expr, &name, frame.is_some(), task_string)
                    // A member after a select needs at least two segments.
                    || (!bare && (self.local_struct_member_is_string(h)
                        || self.member_chain_is_string(expr)
                        || self.call_returns_string(expr)))
            }
            ExprKind::Index { expr: base, .. } => {
                (if let ExprKind::Ident(h) = &base.kind {
                    self.string_signals.contains(&*self.resolve_hier_name(h))
                } else {
                    false
                }) || self
                    .get_expr_type_name(base)
                    .is_some_and(|t| t == "string")
                // An ELEMENT of a class-member STRING collection
                // (`h.q[idx]`, `this.q[i]`) is a string too. The base is a
                // `MemberAccess` or two-segment ident (`h.q`), which is not
                // an `Ident` and has no composed signal name in
                // `string_signals`; only the class registration knows it is
                // a string collection. Without this, UVM's visitor
                // queues-of-strings (`node.get_name()` accumulated into `q[$]`)
                // printed as garbage packed integers instead of text.
                || self.class_member_is_string(base)
                || self.member_chain_is_string(expr)
            }
            ExprKind::MemberAccess(bx_member_access) => {let (base, member) = (&bx_member_access.expr, &bx_member_access.member);
                // A `this.<prop>` / `obj.<prop>` access where the property is
                // declared `string` in the class definition, a 0-arg method,
                // or a member of a local/module unpacked-struct variable.
                self.class_member_is_string(expr)
                    || self.call_returns_string(expr)
                    // Walk the whole receiver chain, not just its head: a
                    // NESTED struct member (`o.in.s`, either parse shape)
                    // otherwise missed and `%s` padded the string to its
                    // container width.
                    || Self::member_path_head(base)
                        .is_some_and(|head| self.module.var_decl_types.contains_key(head))
                        && Self::flatten_member_path(base).is_some_and(|segs| {
                            self.dotted_member_is_string(&segs.join("."), &member.name)
                        })
                    || self.member_chain_is_string(expr)
            }
            // A method/function call whose return type is `string`
            // (e.g. `obj.str()`, `this.convert2string()`). Without
            // this, `$fwrite(fd, obj.str())` treats the result as an
            // integer and dumps a garbage decimal number instead of the
            // formatted text.
            ExprKind::Call(bx_call1) => { let func = &bx_call1.func; self.call_returns_string(func) },
            _ => false,
        }
    }

    /// `p.member` where `p` is a (frame-local or module) variable whose
    /// DECLARED type resolves to an unpacked struct with a `string`-typed
    /// member of that name. Such paths parse as one dotted Ident and are
    /// invisible to the class-property and signal-registration checks, so
    /// `%s` treated the container-stored string as a packed value and
    /// padded it to the container width.
    pub(super) fn local_struct_member_is_string(
        &self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> bool {
        use crate::ast::types::{DataType, SimpleType};
        if h.path.len() < 2 {
            return false;
        }
        // Walk EVERY segment: only the outermost struct's direct members
        // were consulted, so a NESTED member (`o.in.s`) missed and `%s`
        // padded the string to its container width, while the same member
        // reached through a one-level path printed correctly.
        let Some(dt) = self.module.var_decl_types.get(&h.path[0].name.name) else {
            return false;
        };
        // Walked by borrow: this runs for every operand and assignment, and
        // a copy of the declared struct cost it time in the struct's size
        // (§7.2).
        let mut cur = self.resolve_dt_ref(dt);
        for seg in &h.path[1..] {
            let DataType::Struct(su) = cur else {
                return false;
            };
            let next = su.members.iter().find_map(|m| {
                m.declarators
                    .iter()
                    .any(|d| d.name.name == seg.name.name)
                    .then(|| self.resolve_dt_ref(&m.data_type))
            });
            match next {
                Some(t) => cur = t,
                None => return false,
            }
        }
        matches!(
            cur,
            DataType::Simple {
                kind: SimpleType::String,
                ..
            }
        )
    }

    /// A member chain that passes through collection ELEMENTS and ends at a
    /// `string` struct member — `q[i].name`, `o.rows[i].in.name`,
    /// `this.q[i].name`. The dotted-path checks stop at the first select, so
    /// `%s` of such a member printed the text padded to the leaf's width.
    pub(super) fn member_chain_is_string(&self, e: &Expression) -> bool {
        use crate::ast::types::{DataType, SimpleType};
        // Only a member reached through a select (`q[i].name`) is new here;
        // plain dotted paths are answered by the checks the caller already
        // ran. Scanned outermost-in without allocating, so the ordinary
        // `a[i] < b` comparison stays cheap.
        let mut seen_member = false;
        let mut cur = e;
        let through_select = loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access1) => {let expr = &bx_member_access1.expr;
                    seen_member = true;
                    cur = expr;
                }
                ExprKind::Index { expr, .. } => {
                    if seen_member {
                        break true;
                    }
                    cur = expr;
                }
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::Ident(h) => {
                    let mut hit = false;
                    for (k, seg) in h.path.iter().enumerate().rev() {
                        if !seg.selects.is_empty() && seen_member {
                            hit = true;
                            break;
                        }
                        if k > 0 {
                            seen_member = true;
                        }
                    }
                    break hit;
                }
                _ => break false,
            }
        };
        // A member of a class-scoped static (`C#(int)::one.s`, `C::one.s`,
        // `alias_t::one.s`) has no select but no other check knows it.
        let class_rooted = || {
            let mut cur = e;
            loop {
                match &cur.kind {
                    ExprKind::MemberAccess(bx_member_access2) => {let expr = &bx_member_access2.expr;
                        cur = expr
                     },
            ExprKind::Index { expr, .. } => {
                        cur = expr
                     }
                    ExprKind::Paren(inner) => cur = inner,
                    ExprKind::Specialization(_bx_specialization) => { return true },
                    ExprKind::Ident(h) => {
                        let n = h.path[0].name.name.as_str();
                        return h.path.len() + usize::from(!std::ptr::eq(cur, e)) > 1
                            && !self.local_stack.last().is_some_and(|l| l.contains_key(n))
                            && (self.module.classes.contains_key(n)
                                || self.class_member_names().scope_prefixes.contains(n));
                    }
                    _ => return false,
                }
            }
        };
        // §6.16, §7.2: a dotted chain whose leaf some struct declares
        // `string` (`h.p.name`, `this.p.name`, a bare `p.name` in a method)
        // may run through a class property that holds the struct; only the
        // walk below reads a property's declared type.
        let leaf_string_member = || {
            !self.string_member_names.is_empty()
                && match &e.kind {
                    ExprKind::MemberAccess(bx_member_access3) => {let member = &bx_member_access3.member;
                        self.string_member_names.contains_key(member.name.as_str())
                    }
                    ExprKind::Ident(h) => {
                        h.path.len() >= 2
                            && h.path.last().is_some_and(|s| {
                                s.selects.is_empty()
                                    && self.string_member_names.contains_key(s.name.name.as_str())
                            })
                    }
                    _ => false,
                }
        };
        if !through_select
            && (self.module.classes.is_empty() || !(leaf_string_member() || class_rooted()))
        {
            return false;
        }
        // Steps outermost first: `Some(member)` or `None` for a select.
        let mut steps: Vec<Option<&str>> = Vec::new();
        let mut cur = e;
        // §8.25: `C#(args)::q[i].name` is rooted at the specialized class.
        let mut spec_root: Option<String> = None;
        let root: Option<&str> = loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access4) => {let (expr, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                    steps.push(Some(member.name.as_str()));
                    cur = expr;
                }
                ExprKind::Specialization(_bx_specialization1) => {
                    let Some((cn, _)) = Self::extract_call_spec(cur) else {
                        return false;
                    };
                    spec_root = Some(cn);
                    break None;
                }
                ExprKind::Index { expr, .. } => {
                    steps.push(None);
                    cur = expr;
                }
                ExprKind::Paren(inner) => cur = inner,
                ExprKind::This => break None,
                ExprKind::Ident(h) => {
                    for seg in h.path[1..].iter().rev() {
                        steps.extend(seg.selects.iter().map(|_| None));
                        steps.push(Some(seg.name.name.as_str()));
                    }
                    steps.extend(h.path[0].selects.iter().map(|_| None));
                    break Some(h.path[0].name.name.as_str());
                }
                _ => return false,
            }
        };
        steps.reverse();
        // A class step carries the live object when one is known, so a
        // property typed by a class type parameter (`T p;`) takes that
        // object's binding (§8.25).
        // Types are borrowed from the design: this walk runs for operands
        // and assignments, and a copy of a struct type cost it time in the
        // struct's size (§7.2).
        enum Ty<'a> {
            Dt(&'a DataType),
            Class(String, Option<usize>),
        }
        let this_handle = self.this_stack.last().copied().flatten();
        let this_class = this_handle
            .and_then(|h| self.heap.get(h).and_then(|o| o.as_ref()))
            .map(|i| i.class_name.clone());
        let class_prop = |cn: &str, obj: Option<usize>, prop: &str| {
            let mut cur = Some(cn.to_string());
            while let Some(c) = cur {
                let cd = self.module.classes.get(&c)?;
                if let Some(dt) = cd.property_types.get(prop) {
                    let dt: &DataType = match dt {
                        DataType::TypeReference { name, .. } => {
                            match cd.typedef_targets.get(&name.name.name) {
                                Some(t) => t,
                                None if cd.type_param_names.contains(&name.name.name) => obj
                                    .and_then(|h| self.class_prop_type_name(h, prop))
                                    .and_then(|t| self.module.typedef_types.get(t.as_str()))
                                    .unwrap_or(dt),
                                None => dt,
                            }
                        }
                        other => other,
                    };
                    return Some(Ty::Dt(self.resolve_dt_ref(dt)));
                }
                cur = cd.extends.clone();
            }
            None
        };
        let as_class = |t, obj: Option<usize>| match t {
            Ty::Dt(DataType::TypeReference { name, .. })
                if self.module.classes.contains_key(&name.name.name) =>
            {
                Ty::Class(name.name.name.clone(), obj)
            }
            t => t,
        };
        let live_class = |h: Option<usize>, declared: &str| -> (String, Option<usize>) {
            match h.and_then(|h| {
                self.heap
                    .get(h)?
                    .as_ref()
                    .map(|i| (i.class_name.clone(), h))
            }) {
                Some((cn, h)) => (cn.to_string(), Some(h)),
                None => (declared.to_string(), None),
            }
        };
        let mut ty = match root {
            None if spec_root.is_some() => Ty::Class(spec_root.unwrap_or_default(), None),
            None | Some("this") => Ty::Class(
                match &this_class {
                    Some(c) => c.to_string(),
                    None => return false,
                },
                this_handle,
            ),
            Some(n) => {
                // A method local shadows a property of the same name. The
                // frame is scanned only when such a property exists: it holds
                // a key per member of every local struct, so the scan cost a
                // member read time in the struct's size (§7.2).
                let is_local = || {
                    self.local_stack.last().is_some_and(|f| {
                        f.keys().any(|k| {
                            k.strip_prefix(n)
                                .is_some_and(|r| r.is_empty() || r.starts_with(['.', '[']))
                        })
                    })
                };
                let prop = this_class
                    .as_deref()
                    .and_then(|c| class_prop(c, this_handle, n))
                    .filter(|_| !is_local())
                    .map(|t| {
                        let obj = this_handle.and_then(|h| self.member_handle(h, n));
                        as_class(t, obj)
                    });
                match prop {
                    Some(t) => t,
                    None => {
                        if let Some(dt) = self.module.var_decl_types.get(n) {
                            Ty::Dt(self.resolve_dt_ref(dt))
                        } else if let Some(cn) = self.var_class_types.get(n) {
                            let (cn, h) = live_class(self.peek_local_handle(n), cn);
                            Ty::Class(cn, h)
                        } else if self.module.classes.contains_key(n) {
                            // §8.9: `Cls::q[i].name`.
                            Ty::Class(n.to_string(), None)
                        } else if self.class_member_names().scope_prefixes.contains(n)
                            && let Some((base, _)) = self.resolve_class_scope_prefix(n)
                        {
                            // §8.25: `alias_t::q[i].name`.
                            Ty::Class(base, None)
                        } else {
                            return false;
                        }
                    }
                }
            }
        };
        ty = as_class(ty, None);
        // A handle variable declared with a class type (`PT#(st_t) hp;`)
        // follows its live object, whose bindings type its properties.
        if let (Ty::Class(cn, None), Some(n)) = (&ty, root)
            && !self.module.classes.contains_key(n)
            && let (cn, Some(h)) = live_class(self.peek_local_handle(n), cn)
        {
            ty = Ty::Class(cn, Some(h));
        }
        // Unpacked dimensions of the member just stepped into, still to be
        // consumed by selects. A root's dimensions are not recorded, so a
        // select on it is an element select unless the root is a string.
        let mut dims_left = 0usize;
        for step in steps {
            match step {
                None => {
                    if dims_left > 0 {
                        dims_left -= 1;
                    } else if !matches!(ty, Ty::Class(..) | Ty::Dt(DataType::Struct(_))) {
                        return false;
                    }
                }
                Some(m) => {
                    if dims_left > 0 {
                        return false;
                    }
                    let mut obj = None;
                    ty = match ty {
                        Ty::Class(cn, h) => match class_prop(&cn, h, m) {
                            Some(t) => {
                                // §7.4, §8.5: an array property still needs
                                // its unpacked indices before it is a string.
                                dims_left = self.class_prop_string_shape(&cn, m)
                                    .map_or(0, |(_, dims)| dims);
                                obj = h.and_then(|h| self.member_handle(h, m));
                                t
                            }
                            None => return false,
                        },
                        Ty::Dt(DataType::Struct(su)) => {
                            let Some((mdt, n)) = su.members.iter().find_map(|mm| {
                                mm.declarators
                                    .iter()
                                    .find(|d| d.name.name == m)
                                    .map(|d| (&mm.data_type, d.dimensions.len()))
                            }) else {
                                return false;
                            };
                            dims_left = n;
                            Ty::Dt(self.resolve_dt_ref(mdt))
                        }
                        _ => return false,
                    };
                    ty = as_class(ty, obj);
                    if let Ty::Class(cn, Some(h)) = ty {
                        let (cn, h) = live_class(Some(h), &cn);
                        ty = Ty::Class(cn, h);
                    }
                }
            }
        }
        dims_left == 0
            && matches!(
                ty,
                Ty::Dt(DataType::Simple {
                    kind: SimpleType::String,
                    ..
                })
            )
    }

    /// Check whether a struct member is a string; `base` may be a DOTTED path
    /// (`o.in`) — each segment is resolved through its struct type in turn.
    pub(super) fn dotted_member_is_string(&self, base: &str, member: &str) -> bool {
        use crate::ast::types::{DataType, SimpleType};
        let mut segs = base.split('.');
        let Some(head) = segs.next() else {
            return false;
        };
        let Some(dt) = self.module.var_decl_types.get(head) else {
            return false;
        };
        // Walked by borrow, as `local_struct_member_is_string` (§7.2).
        let mut cur = self.resolve_dt_ref(dt);
        for seg in segs.chain(std::iter::once(member)) {
            let DataType::Struct(su) = cur else {
                return false;
            };
            let next = su.members.iter().find_map(|m| {
                m.declarators
                    .iter()
                    .any(|d| d.name.name == seg)
                    .then(|| self.resolve_dt_ref(&m.data_type))
            });
            match next {
                Some(t) => cur = t,
                None => return false,
            }
        }
        matches!(
            cur,
            DataType::Simple {
                kind: SimpleType::String,
                ..
            }
        )
    }

    /// Determine whether `expr` denotes a CLASS PROPERTY whose declared type
    /// is `string`.  xezim models class properties by walking the heap
    /// handle in `this_stack` (for `this.<prop>` and bare `<prop>` inside a
    /// method) or by reading the receiver's runtime class (for
    /// `obj.<prop>`), then consulting `class_def.string_properties`.
    /// Used so that string equality/relational operators follow the 2-state
    /// §6.16 / Table 6-9 semantics rather than treating the underlying
    /// 1024-bit packed storage as a 4-state integral value.
    pub(super) fn class_member_is_string(&self, expr: &Expression) -> bool {
        // Only a declared string property can answer true.
        let prop_name: &str = match &expr.kind {
            ExprKind::MemberAccess(bx_member_access5) => { let member = &bx_member_access5.member; &member.name },
            ExprKind::Ident(hier) if hier.path.len() == 1 => &hier.path[0].name.name,
            ExprKind::Ident(hier) if hier.path.len() == 2 => &hier.path[1].name.name,
            ExprKind::Ident(hier) if hier.path.len() >= 3 => &hier.path.last().unwrap().name.name,
            _ => return false,
        };
        if !self.class_member_names().string_props.contains(prop_name) {
            return false;
        }
        // Resolve to `(handle, prop_name)`. We prefer to evaluate the
        // receiver to obtain the runtime handle, but `class_member_is_string`
        // takes `&self` (no mutation); instead, use the `this_stack` for
        // `this.<prop>` / bare `<prop>`, and for `obj.<prop>` read the
        // already-stored handle value out of `signals`/`local_stack`.
        let (handle_opt, prop): (Option<usize>, String) = match &expr.kind {
            // `this.prop` / `obj.prop` via MemberAccess.
            ExprKind::MemberAccess(bx_member_access6) => {let (recv, member) = (&bx_member_access6.expr, &bx_member_access6.member);
                let h = match &recv.kind {
                    ExprKind::This => self.this_stack.last().copied().flatten(),
                    ExprKind::Ident(hier) if hier.path.len() == 1 => {
                        self.peek_local_handle(&hier.path[0].name.name)
                    }
                    // §8.5: a receiver that is itself a handle chain
                    // (`n.h.tag`, `this.h.tag`): `%s` padded the string to
                    // its container width because only a one-level
                    // receiver was resolved.
                    ExprKind::Ident(_) => {
                        self.eval_handle_expr(recv)
                     },
            ExprKind::MemberAccess(_bx_member_access7) => {
                        self.eval_handle_expr(recv)
                     },
            ExprKind::Index { .. } => {
                        self.eval_handle_expr(recv)
                     }
                    _ => None,
                };
                (h, member.name.clone())
            }
            // A bare `<prop>` inside a class method resolves to
            // `this.<prop>` — UNLESS a method-local (or formal) of the
            // same name is in scope, which SHADOWS the property (LRM §6.21).
            // Without this guard a `string` property shadowed by an `int`
            // local is mis-classified as string-valued, so e.g.
            // `$display("tag", val)` of an `int val = 65` prints the char
            // 'A' instead of the number 65. This matters at every caller
            // of `expr_is_string_valued` ($display format-string probing,
            // concatenation text-join, string ==/!=), hence the check sits
            // here rather than at one call site.
            ExprKind::Ident(hier) if hier.path.len() == 1 => {
                let name = &hier.path[0].name.name;
                // Only the active routine's own frames shadow `this.<name>`
                // (§23.9, §6.21); a caller's frame below `method_local_base`
                // must not hide a class property of the same name.
                if self.method_local_shadows(name) {
                    return false;
                }
                (self.this_stack.last().copied().flatten(), name.clone())
            }
            // `obj.prop` parsed as a two-segment dotted id (§4c). Same
            // resolution as the MemberAccess arm above, but the parser
            // collapses `h.q` into one HierarchicalIdentifier (`[h, q]`)
            // when there are no selects. Without this, a STRING member
            // (including a string collection, for `%s` diagnostics, and the
            // element-index case in expr_is_string_valued) reached from
            // module scope via `h.q` was invisible to string_classification.
            ExprKind::Ident(hier) if hier.path.len() == 2 && hier.path[0].selects.is_empty() => {
                let h = self.peek_local_handle(&hier.path[0].name.name);
                (h, hier.path[1].name.name.clone())
            }
            // §8.5: `a.b.<prop>` or `ha[1].<prop>` flattened into one identifier.
            ExprKind::Ident(hier)
                if hier.path.len() >= 2
                    && hier.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let prefix = Self::hier_receiver_expr(hier, expr.span);
                (
                    self.eval_handle_expr(&prefix),
                    hier.path.last().unwrap().name.name.clone(),
                )
            }
            _ => return false,
        };
        let class_name: &str = match handle_opt {
            Some(h) => match self.heap.get(h).and_then(|c| c.as_ref()) {
                Some(i) => &i.class_name,
                None => return false,
            },
            None if matches!(&expr.kind, ExprKind::Ident(h) if h.path.len() == 1) => {
                match self.class_context_stack.last().and_then(|c| c.as_deref()) {
                    Some(cls) => cls,
                    None => return false,
                }
            }
            // Static class property `C::prop` (no object handle).
            None if matches!(&expr.kind, ExprKind::Ident(h) if h.path.len() == 2 && h.path[0].selects.is_empty() && self.module.classes.contains_key(&h.path[0].name.name)) =>
            {
                let ExprKind::Ident(h) = &expr.kind else {
                    unreachable!()
                };
                &h.path[0].name.name
            }
            None => return false,
        };
        // Does a class on the inheritance chain declare `prop` as a string
        // property (directly, through a typedef, or via a type parameter bound
        // to `string` on this object, #1793)?
        self.class_string_props_of(class_name)
            .iter()
            .any(|p| *p == prop)
            || handle_opt.is_some_and(|h| self.class_prop_param_is_string(h, &prop))
    }

    /// §6.16 / §7.4: is `expr`, the receiver of a select `expr[i]`, a SCALAR
    /// `string`, so that the select names one character? A positive check on
    /// the declared shape: the variable or property at the root of `expr`
    /// must hold `string` elements, and the element selects already applied
    /// to it (`sa[k]`, `m2[a][b]`) must remove every unpacked dimension.
    /// Anything else — a string collection (`c.b.q`, `this.b.aa`), a partial
    /// element of a multi-dimensional one (`s2[1]`), a receiver whose shape
    /// is unknown — is not: a select on it writes a whole element.
    /// §6.16, §6.16.3 (#1829): whether `expr` in `expr[i]` designates a
    /// scalar `string` class property reached through a handle, `this`, a
    /// chain, a class scope (`C::st`), or a selected element of a class
    /// string-collection property (`h.q[k]`, `this.q[k]`). Gated by one
    /// `string_props` hash probe so ordinary dotted array reads pay O(1).
    pub(super) fn string_prop_char_receiver(&mut self, expr: &Expression) -> bool {
        let base = Self::unparen(expr);
        if matches!(base.kind, ExprKind::Call(_)) {
            return self.string_chain_scalar(base);
        }
        let mut root = expr;
        let mut selects = 0usize;
        while let ExprKind::Index { expr: base, .. } = &root.kind {
            selects += 1;
            root = base;
        }
        let leaf: &str = match &root.kind {
            ExprKind::MemberAccess(bx_member_access8) => { let member = &bx_member_access8.member; member.name.as_str() },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let last = h.path.last().unwrap();
                selects += last.selects.len();
                last.name.name.as_str()
            }
            ExprKind::Ident(h)
                if h.path.len() == 1
                    && (self.this_stack.last().copied().flatten().is_some()
                        || self.class_context_stack.last().is_some_and(Option::is_some)) =>
            {
                selects += h.path[0].selects.len();
                h.path[0].name.name.as_str()
            }
            _ => return false,
        };
        let is_str_prop = !self.module.classes.is_empty()
            && self.class_member_names().string_props.contains(leaf);
        let is_str_member = self.string_member_names.contains_key(leaf);
        if !is_str_prop && !is_str_member {
            return false;
        }
        let norm = match &expr.kind {
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| !s.selects.is_empty()) => {
                std::borrow::Cow::Owned(Self::hier_select_chain(h, expr.span))
            }
            _ => std::borrow::Cow::Borrowed(expr),
        };
        let _ = selects;
        let is_bare_ident =
            matches!(&norm.kind, ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty());
        // §6.16, §6.16.3, §7.2, §13.4 (#1830): walk the declared-type chain
        // for struct members, call-rooted chains (`get().n.t`, `mkst().name`,
        // `Box::mk().n.t`, `get_inner().t`), and indexed struct arrays/queues
        // (`h.parr[1].name`, `h.q[0].name`, `h.sa[1].names[1]`). A bare
        // one-segment local/property identifier uses `string_char_receiver_is_scalar`
        // so renamed local collections (`local_dyn`) are never misclassified.
        if !is_bare_ident && self.string_chain_scalar(&norm) {
            return true;
        }
        if is_str_prop {
            return self.string_char_receiver_is_scalar(&norm);
        }
        false
    }

    /// §6.16, §6.16.3, §7.2, §13.4 (#1830): whether `expr` evaluates to a
    /// scalar `string` reached through a chain of class properties, unpacked
    /// struct members, unpacked array/collection selects, and/or call return
    /// types (walking declarations without evaluating any call).
    fn string_chain_scalar(&mut self, expr: &Expression) -> bool {
        matches!(self.string_chain_ty(expr), Some((StringChainTy::String, 0)))
    }

    fn string_chain_ty(&mut self, expr: &Expression) -> Option<(StringChainTy, usize)> {
        match &expr.kind {
            ExprKind::Paren(inner) => self.string_chain_ty(inner),
            ExprKind::This => {
                let cls = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .and_then(|hd| {
                        self.heap
                            .get(hd)
                            .and_then(|c| c.as_ref())
                            .map(|i| i.class_name.to_string())
                    })
                    .or_else(|| self.class_context_stack.last().cloned().flatten())?;
                Some((StringChainTy::Class(cls), 0))
            }
            ExprKind::Index { expr: base, .. } => {
                let (ty, dims) = self.string_chain_ty(base)?;
                dims.checked_sub(1).map(|d| (ty, d))
            }
            ExprKind::Call(_bx_call2) => {
                let dt = self.call_return_datatype(expr)?;
                self.chain_ty_of(&dt, 0)
            }
            ExprKind::MemberAccess(bx_member_access9) => {let (recv, member) = (&bx_member_access9.expr, &bx_member_access9.member);
                let (base_ty, dims) = self.string_chain_ty(recv)?;
                if dims != 0 {
                    return None;
                }
                self.chain_member(base_ty, &member.name)
            }
            ExprKind::Ident(h) => {
                let first = h.path.first()?;
                let (mut ty, mut dims) = self.chain_root(&first.name.name)?;
                dims = dims.checked_sub(first.selects.len())?;
                for seg in &h.path[1..] {
                    if dims != 0 {
                        return None;
                    }
                    (ty, dims) = self.chain_member(ty, &seg.name.name)?;
                    dims = dims.checked_sub(seg.selects.len())?;
                }
                Some((ty, dims))
            }
            _ => None,
        }
    }

    fn chain_ty_of(&self, dt: &DataType, extra_dims: usize) -> Option<(StringChainTy, usize)> {
        let td_dims = match dt {
            DataType::TypeReference { name, .. } => self
                .typedef_unpacked_dims_of(&name.name.name)
                .map(|d| d.len())
                .unwrap_or(0),
            _ => 0,
        };
        let dims = extra_dims + td_dims;
        if self.dt_is_string(dt) {
            return Some((StringChainTy::String, dims));
        }
        if let Some(su) = self.unpacked_struct_of(dt) {
            return Some((StringChainTy::Struct(su), dims));
        }
        if let DataType::TypeReference { name, .. } = self.resolve_dt_ref(dt) {
            if let Some(cls) = self.class_through_typedefs(&name.name.name) {
                return Some((StringChainTy::Class(cls), dims));
            }
        }
        None
    }

    fn chain_root(&self, name: &str) -> Option<(StringChainTy, usize)> {
        // 1. Class property of the running method's class (unless shadowed by a local).
        if !self.method_local_shadows(name) {
            let cls = self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|hd| {
                    self.heap
                        .get(hd)
                        .and_then(|c| c.as_ref())
                        .map(|i| i.class_name.to_string())
                })
                .or_else(|| self.class_context_stack.last().cloned().flatten());
            if let Some(c) = cls {
                if let Some(res) = self.class_prop_chain_ty(&c, name) {
                    return Some(res);
                }
            }
        }
        // 2. Frame-local class handle (formal/local) or live handle in local_stack.
        if let Some(cls) = self.local_class_type_of(name) {
            let dims = self.unpacked_dims_of(name);
            return Some((StringChainTy::Class(cls), dims));
        }
        if let Some(hd) = self.peek_local_handle(name).filter(|&h| h != 0) {
            if let Some(inst) = self.heap.get(hd).and_then(|c| c.as_ref()) {
                return Some((StringChainTy::Class(inst.class_name.to_string()), 0));
            }
        }
        // 3. Module / scoped / local variable declared type (respecting
        //    per-call `local_dyn` renames for local/formal collections).
        let dyn_key = self.dyn_name_lookup(name);
        let scoped = self.hint_scoped(name);
        let store_name = dyn_key
            .or_else(|| {
                scoped
                    .as_deref()
                    .filter(|s| self.module.var_decl_types.contains_key(*s))
            })
            .unwrap_or(name);
        let dt_opt = self
            .module
            .var_decl_types
            .get(store_name)
            .or_else(|| self.module.var_decl_types.get(name));
        if let Some(dt) = dt_opt {
            let dims = if let Some(shape) = self.root_coll_shape(store_name) {
                shape.dims.len()
            } else if self.has_queue_var(store_name)
                || self.has_dynamic_array(store_name)
                || self.has_assoc_entry(store_name)
            {
                1
            } else {
                self.unpacked_dims_of(store_name)
            };
            if let Some(res) = self.chain_ty_of(dt, dims) {
                return Some(res);
            }
        }
        // 4. Live class handle in module signals (e.g. class handle var).
        if let Some(v) = self.get_signal_value_by_name(store_name) {
            if let Some(hd) = v.to_u64().map(|h| h as usize).filter(|&h| h != 0) {
                if let Some(inst) = self.heap.get(hd).and_then(|c| c.as_ref()) {
                    return Some((StringChainTy::Class(inst.class_name.to_string()), 0));
                }
            }
        }
        // 5. Class name itself (static property `C::prop`).
        if self.module.classes.contains_key(name) {
            return Some((StringChainTy::Class(name.to_string()), 0));
        }
        None
    }

    fn chain_member(&self, base: StringChainTy, member: &str) -> Option<(StringChainTy, usize)> {
        match base {
            StringChainTy::String => None,
            StringChainTy::Struct(su) => {
                let m = su
                    .members
                    .iter()
                    .find(|m| m.declarators.iter().any(|d| d.name.name == member))?;
                let d = m.declarators.iter().find(|d| d.name.name == member)?;
                self.chain_ty_of(&m.data_type, d.dimensions.len())
            }
            StringChainTy::Class(cls) => self.class_prop_chain_ty(&cls, member),
        }
    }

    fn class_prop_chain_ty(&self, cls: &str, prop: &str) -> Option<(StringChainTy, usize)> {
        let mut cur: Option<&str> = Some(cls);
        for _ in 0..64 {
            let c = cur?;
            let cd = self
                .module
                .classes
                .get(c)
                .or_else(|| self.module.classes.get(c.split('#').next().unwrap_or(c)))?;
            let static_coll = cd.static_collections.iter().any(|(n, ..)| n == prop);
            let static_fixed = cd.static_fixed_arrays.iter().any(|(n, ..)| n == prop);
            let has_prop = cd.property_types.contains_key(prop)
                || cd.properties.contains_key(prop)
                || cd.static_properties.contains(prop)
                || static_coll
                || static_fixed;
            if has_prop {
                let dims = if let Some(shape) = cd.prop_coll_shapes.get(prop) {
                    shape.dims.len()
                } else if let Some((d, _, _)) = cd.array_of_coll_properties.get(prop) {
                    d.len() + 1
                } else if let Some(d) = cd.param_sized_props.get(prop) {
                    d.len()
                } else if let Some((d, _)) = cd.array_nd_properties.get(prop) {
                    d.len()
                } else if cd.array_properties.contains_key(prop)
                    || cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop)
                    || static_coll
                    || static_fixed
                {
                    1
                } else {
                    0
                };
                if cd.string_properties.contains(prop)
                    || self.class_prop_typedef_is_string(cd, prop)
                {
                    return Some((StringChainTy::String, dims));
                }
                if let Some(dt) = cd.property_types.get(prop) {
                    if let Some(res) = self.chain_ty_of(dt, dims) {
                        return Some(res);
                    }
                }
                if let Some(sig) = cd.properties.get(prop) {
                    if let Some(tn) = sig.type_name.as_deref() {
                        if let Some(c2) = self.class_through_typedefs(tn) {
                            return Some((StringChainTy::Class(c2), dims));
                        }
                        if let Some(dt) = self.module.typedef_types.get(tn) {
                            if let Some(res) = self.chain_ty_of(dt, dims) {
                                return Some(res);
                            }
                        }
                    }
                }
                return None;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    pub(super) fn string_char_receiver_is_scalar(&mut self, expr: &Expression) -> bool {
        let mut selects = 0usize;
        let mut root = expr;
        while let ExprKind::Index { expr: base, .. } = &root.kind {
            selects += 1;
            root = base;
        }
        let Some((is_string, dims, var_root)) = self.string_receiver_shape(root) else {
            return false;
        };
        if !is_string || selects != dims {
            return false;
        }
        // §7.4.5: the element of a design array whose elements are themselves
        // collections (`string sq[2][$]`) is registered under its flat name;
        // selecting into it is still an element write.
        if var_root && selects > 0 {
            if let Some(fm) = self.flat_member_name(expr) {
                if self.is_collection_store(&fm) {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn cast_arg_is_string(&self, args: &[Expression]) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let is_str_dt = |dt: &DataType| -> bool {
            matches!(
                self.resolve_dt_ref(dt),
                DataType::Simple {
                    kind: crate::ast::types::SimpleType::String,
                    ..
                }
            )
        };
        match &arg.kind {
            ExprKind::TypeLiteral(dt) => is_str_dt(dt),
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                self.module
                    .typedef_types
                    .get(&h.path[0].name.name)
                    .is_some_and(is_str_dt)
            }
            _ => false,
        }
    }

    /// True when `lvalue` targets a scalar `string` variable/property/member
    /// or an element of a `string` collection (excluding character selects
    /// `s[i]` and whole collection objects `q` / `arr`).
    pub(super) fn lvalue_is_string_target(&mut self, lvalue: &Expression) -> bool {
        let unp = Self::unparen(lvalue);
        if !self.operand_has_string_type(unp) {
            return false;
        }
        let mut selects = 0usize;
        let mut root = unp;
        while let ExprKind::Index { expr: base, .. } = &root.kind {
            selects += 1;
            root = base;
        }
        let mut probe_expr = None;
        let inline_selects = match &root.kind {
            ExprKind::Ident(h)
                if h.path.last().is_some_and(|seg| !seg.selects.is_empty()) =>
            {
                let mut h2 = h.clone();
                let n = h2.path.last_mut().map(|seg| {
                    let k = seg.selects.len();
                    seg.selects.clear();
                    k
                }).unwrap_or(0);
                probe_expr = Some(Expression::new(ExprKind::Ident(Box::new(*h2)), root.span));
                n
            }
            _ => 0,
        };
        let total_selects = selects + inline_selects;
        let probe_ref = probe_expr.as_ref().unwrap_or(root);
        if let Some((is_string, dims, var_root)) = self.string_receiver_shape(probe_ref) {
            if !is_string || total_selects != dims {
                return false;
            }
            if var_root && total_selects > 0 {
                if let Some(fm) = self.flat_member_name(unp)
                    && self.is_collection_store(&fm)
                {
                    return false;
                }
            }
            return true;
        }
        if total_selects == 0
            && let ExprKind::Ident(h) = &root.kind
            && self.is_collection_store(&self.resolve_hier_name(h))
        {
            return false;
        }
        true
    }

    /// §6.16: strip NUL bytes when assigning/binding a non-`string`-typed
    /// expression (string literal or integral) into a `string` target, while
    /// preserving any `%u`/`%z` NUL bytes already inside a `string`-typed value.
    pub(super) fn fit_rhs_for_string_target(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        val: Value,
    ) -> Value {
        if !val.is_real
            && !self.operand_has_string_type(rvalue)
            && self.lvalue_is_string_target(lvalue)
        {
            val.sv_string_strip_nul()
        } else {
            val
        }
    }

    /// Is `name` the storage name of a collection (fixed, dynamic,
    /// associative array or queue)?
    pub(super) fn is_collection_store(&self, name: &str) -> bool {
        self.has_queue_var(name)
            || self.has_dynamic_array(name)
            || self.has_assoc_entry(name)
            || self.has_array_entry(name)
            || self.has_array_2d_or_nd(name)
    }

    /// The shape of the variable or property `root` (a select-free name) as
    /// `(holds string elements, unpacked dimensions, is a design/local
    /// variable rather than a class property)`, or `None` when unknown. See
    /// `string_char_receiver_is_scalar`.
    pub(super) fn string_receiver_shape(
        &mut self,
        root: &Expression,
    ) -> Option<(bool, usize, bool)> {
        match &root.kind {
            // `this.s`, `c.b.s`, `h[0].s`, `C::s` reached as a member.
            ExprKind::MemberAccess(bx_member_access10) => {let (recv, member) = (&bx_member_access10.expr, &bx_member_access10.member);
                if let Some((s, d)) = self.member_string_shape(recv, &member.name) {
                    return Some((s, d, false));
                }
                self.unresolved_string_shape(root)
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                let n = h.path.len();
                let leaf = &h.path[n - 1];
                if !leaf.selects.is_empty() {
                    return None;
                }
                // `obj.s` / `a.b.s` / `h[0].q` (receiver handle) or `C::s`
                // (static property; the scope parses like a dotted path).
                let recv = Self::hier_receiver_expr(h, root.span);
                if let Some((s, d)) = self.member_string_shape(&recv, &leaf.name.name) {
                    return Some((s, d, false));
                }
                // A hierarchical design variable (`top.s`).
                let var = self.var_string_shape(h);
                if let Some((true, d)) = var {
                    return Some((true, d, true));
                }
                // A member of a struct variable (`st.s`, `st.sa`).
                if h.path.iter().all(|seg| seg.selects.is_empty()) {
                    if let Some((s, d)) = self.struct_member_string_shape(h) {
                        return Some((s, d, true));
                    }
                }
                if let Some((s, d)) = var {
                    return Some((s, d, true));
                }
                self.unresolved_string_shape(root)
            }
            ExprKind::Ident(h) => {
                let seg = h.path.first()?;
                if !seg.selects.is_empty() {
                    return None;
                }
                let name = seg.name.name.as_str();
                // §8.7: a bare property name inside a method is `this.<name>`
                // unless a local or formal of the active routine shadows it (§6.21).
                if !self.method_local_shadows(name) {
                    let cls: Option<String> = match self.this_stack.last().copied().flatten() {
                        Some(hd) => self
                            .heap
                            .get(hd)
                            .and_then(|c| c.as_ref())
                            .map(|i| i.class_name.to_string()),
                        None => self.class_context_stack.last().cloned().flatten(),
                    };
                    if let Some(c) = cls {
                        if let Some((mut s, d)) = self.class_prop_string_shape(&c, name) {
                            if !s
                                && let Some(hd) = self.this_stack.last().copied().flatten()
                                && self.class_prop_param_is_string(hd, name)
                            {
                                s = true;
                            }
                            return Some((s, d, false));
                        }
                    }
                }
                self.var_string_shape(h).map(|(s, d)| (s, d, true))
            }
            _ => None,
        }
    }

    /// The receiver of the dotted path `h` (all but its last segment) as an
    /// expression: a select on a segment (`h[0].q`) becomes an `Index`, each
    /// further segment a `MemberAccess`.
    pub(super) fn hier_receiver_expr(
        h: &crate::ast::expr::HierarchicalIdentifier,
        span: crate::ast::Span,
    ) -> Expression {
        let n = h.path.len();
        if h.path[..n - 1].iter().all(|seg| seg.selects.is_empty()) {
            return Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), span);
        }
        let mut head = hier_prefix(h);
        head.path.truncate(1);
        let selects = std::mem::take(&mut head.path[0].selects);
        let mut e = Expression::new(ExprKind::Ident(Box::new(head)), span);
        let wrap = |e: Expression, sel: &[Expression]| {
            sel.iter().fold(e, |acc, ix| {
                Expression::new(
                    ExprKind::Index {
                        expr: Box::new(acc),
                        index: Box::new(ix.clone()),
                    },
                    span,
                )
            })
        };
        e = wrap(e, &selects);
        for seg in &h.path[1..n - 1] {
            e = Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(e),
                    member: seg.name.clone(),
                    scoped: false,
                })),
                span,
            );
            e = wrap(e, &seg.selects);
        }
        e
    }

    /// `(holds string elements, unpacked dimensions)` of property `prop` of
    /// the object `recv` refers to, or of class `recv` (`C::prop`).
    pub(super) fn member_string_shape(
        &mut self,
        recv: &Expression,
        prop: &str,
    ) -> Option<(bool, usize)> {
        if let Some(hd) = self.eval_handle_expr(recv).filter(|&hd| hd != 0) {
            let cls = self.heap.get(hd)?.as_ref()?.class_name.as_str();
            let (mut is_str, dims) = self.class_prop_string_shape(cls, prop)?;
            if !is_str && self.class_prop_param_is_string(hd, prop) {
                is_str = true;
            }
            return Some((is_str, dims));
        }
        match &recv.kind {
            ExprKind::Ident(rh)
                if rh.path.len() == 1
                    && rh.path[0].selects.is_empty()
                    && self.module.classes.contains_key(&rh.path[0].name.name) =>
            {
                self.class_prop_string_shape(&rh.path[0].name.name, prop)
            }
            ExprKind::Index { expr: base, .. } => {
                let (ty, base_dims) = self.string_chain_ty(base)?;
                let _ = base_dims.checked_sub(1)?;
                let (ty, dims) = self.chain_member(ty, prop)?;
                Some((matches!(ty, StringChainTy::String), dims))
            }
            _ => None,
        }
    }

    /// `(holds string elements, unpacked dimensions)` of property `prop`
    /// declared by class `cn` or an ancestor (§8.13); `None` if none does.
    pub(super) fn class_prop_string_shape(&self, cn: &str, prop: &str) -> Option<(bool, usize)> {
        let mut cur = Some(cn);
        for _ in 0..64 {
            let cd = self.module.classes.get(cur?)?;
            let static_coll = cd.static_collections.iter().any(|(n, ..)| n == prop);
            let static_fixed = cd.static_fixed_arrays.iter().any(|(n, ..)| n == prop);
            if cd.properties.contains_key(prop)
                || cd.static_properties.contains(prop)
                || static_coll
                || static_fixed
            {
                let dims = if let Some(shape) = cd.prop_coll_shapes.get(prop) {
                    shape.dims.len()
                } else if let Some((d, _, _)) = cd.array_of_coll_properties.get(prop) {
                    d.len() + 1
                } else if let Some(d) = cd.param_sized_props.get(prop) {
                    d.len()
                } else if let Some((d, _)) = cd.array_nd_properties.get(prop) {
                    d.len()
                } else if cd.array_properties.contains_key(prop)
                    || cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop)
                    || static_coll
                    || static_fixed
                {
                    1
                } else {
                    0
                };
                return Some((
                    cd.string_properties.contains(prop)
                        || self.class_prop_typedef_is_string(cd, prop),
                    dims,
                ));
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// `(holds string elements, unpacked dimensions)` of the design or
    /// subroutine-local variable `h` names, from the collection registries;
    /// `None` when it is neither a string nor a collection.
    pub(super) fn var_string_shape(
        &self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<(bool, usize)> {
        let name = self.resolve_hier_name(h);
        let n: &str = &name;
        let bare = (h.path.len() == 1).then(|| h.path[0].name.name.as_str());
        // A typedef'd string array (`str3_t ts;`) is not registered as a
        // string by name; its declared type is.
        let decl_is_string = |nm: &str| {
            self.module
                .var_decl_types
                .get(nm)
                .is_some_and(|dt| match dt {
                    DataType::TypeReference { .. } => {
                        Self::is_string_data_type(&self.resolve_dt(dt))
                    }
                    _ => Self::is_string_data_type(dt),
                })
        };
        let is_string = self.string_signals.contains(n)
            || bare.is_some_and(|b| self.string_signals.contains(b))
            || decl_is_string(n)
            || bare.is_some_and(|b| b != n && decl_is_string(b));
        let dims = if let Some(shape) = self.root_coll_shape(n) {
            shape.dims.len()
        } else if self.has_queue_var(n)
            || self.has_dynamic_array(n)
            || self.has_assoc_entry(n)
        {
            1
        } else {
            self.unpacked_dims_of(n)
        };
        (is_string || dims > 0).then_some((is_string, dims))
    }

    /// `(holds string elements, unpacked dimensions)` of the struct member
    /// path `h` (`st.s`, `st.in.sa`), walked through the declared types.
    pub(super) fn struct_member_string_shape(
        &self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<(bool, usize)> {
        let mut dt = self
            .module
            .var_decl_types
            .get(&h.path[0].name.name)?
            .clone();
        let mut udims = Vec::new();
        for seg in &h.path[1..] {
            if !udims.is_empty() {
                return None;
            }
            (dt, udims) = self.member_decl_type(&dt, &seg.name.name)?;
        }
        Some((
            Self::is_string_data_type(&self.resolve_dt(&dt)),
            udims.len(),
        ))
    }

    /// Last resort for a receiver whose declaration could not be found (a
    /// member of a struct array element, a frame-local struct): a
    /// string-valued name that is not itself a collection is a scalar.
    pub(super) fn unresolved_string_shape(
        &mut self,
        root: &Expression,
    ) -> Option<(bool, usize, bool)> {
        if !self.expr_is_string_valued(root) {
            return None;
        }
        if let Some(fm) = self.flat_member_name(root) {
            if self.is_collection_store(&fm) {
                return None;
            }
        }
        if Self::operand_chain_effect_free(root) && self.expr_assoc_name(root).is_some() {
            return None;
        }
        Some((true, 0, true))
    }

    /// Peek a class-typed procedural local's heap handle WITHOUT mutating
    /// state.  Used by `class_member_is_string` (a `&self` method) to resolve
    /// `obj.<prop>` where `obj` is a local whose stored `Value` is the handle.
    pub(super) fn peek_local_handle(&self, name: &str) -> Option<usize> {
        // Innermost-out search of the active routine's frames.
        let base = self.method_local_base.last().copied().unwrap_or(0);
        for m in self.local_stack.get(base..).unwrap_or(&[]).iter().rev() {
            if let Some(v) = m.get(name) {
                return v.to_u64().map(|h| h as usize);
            }
        }
        // Class property of `this` shadows an outer/module variable (§23.9, §8.11).
        if let Some(Some(handle)) = self.this_stack.last() {
            if let Some(inst) = self.heap.get(*handle).and_then(|o| o.as_ref()) {
                let key = self
                    .shadowed_prop_key(name, false)
                    .unwrap_or_else(|| name.to_string());
                if let Some(v) = inst.read_prop(&key) {
                    return v.to_u64().map(|h| h as usize);
                }
                if self.class_declares_property(&inst.class_name, name) {
                    return None;
                }
            }
        }
        // A module-scope class-handle declaration (`holder h;` in a `module`,
        // assigned `h = new()` inside an initial block) lives in the signal
        // TABLE, not the legacy `signals` map — mirror `eval_ident_handle`'s
        // fallback so `h.q[idx]` string-classification can resolve the handle
        // from program scope too, not just inside a method.
        if let Some(&id) = self.signal_name_to_id.get(name) {
            return self.signal_table[id].to_u64().map(|h| h as usize);
        }
        // Fallback to the signal map (initial/always-block locals).
        self.sig_get(name)
            .and_then(|v| v.to_u64().map(|h| h as usize))
    }

    /// Determine whether a call's `func` expression resolves to a method
    /// whose declared return type is `string`. Handles bare method names
    /// (`sprint(x)` inside a class body), `this.method()`, `obj.method()`,
    /// and `Class::method()`. Walks the inheritance chain so a method
    /// inherited from a base class is recognised.
    pub(super) fn call_returns_string(&self, func: &Expression) -> bool {
        use crate::ast::decl::ClassMethodKind;
        use crate::ast::types::{DataType, SimpleType};
        // Use the same ownership rules as execution. A local SV declaration
        // can hide a bare imported alias while an explicit package stays bound.
        let package_key = self.package_dpi_call_key(func);
        let dpi_key = package_key.as_deref().map(std::borrow::Cow::Borrowed)
            .or_else(|| match &func.kind {
                ExprKind::Ident(h) if h.path.len() == 1 =>
                    self.resolve_dpi_call_name(&h.path[0].name.name, None),
                _ => None,
            });
        if let Some(spec) = dpi_key.and_then(|key| self.module.dpi_imports.get(key.as_ref())) {
            return matches!(&spec.proto, crate::ast::decl::DPIProto::Function(fd)
                if matches!(self.dpi_resolve_typedef(&fd.return_type),
                    DataType::Simple { kind: SimpleType::String, .. }));
        }
        // §21.2.1.2, §26.3: the package-qualified function's return type
        // determines the printable form, including within a class method.
        if let Some(key) = package_key.as_deref()
            && let Some((pkg, name)) = key.rsplit_once("::")
            && let Some(fd) = self.module.functions.get(key).or_else(|| {
                self.module.functions.get(name).filter(|_| {
                    self.module.pkg_subr_owner.get(name).is_some_and(|owner| owner == pkg)
                })
            })
        {
            return self.frame_formal_is_string_in(&fd.return_type, pkg);
        }
        // A plain module/package FUNCTION with a `string` return type
        // (`$display("%s", where_am_i())`) — not a class method at all.
        if let ExprKind::Ident(h) = &func.kind {
            if let Some(seg) = h.path.last() {
                if let Some(fd) = self.module.functions.get(&seg.name.name) {
                    if matches!(
                        fd.return_type,
                        DataType::Simple {
                            kind: SimpleType::String,
                            ..
                        }
                    ) {
                        return true;
                    }
                }
            }
        }
        // The class walk below answers true only for a name some class
        // declares as a string-returning function.
        let callee = match &func.kind {
            ExprKind::MemberAccess(bx_member_access11) => { let member = &bx_member_access11.member; Some(member.name.as_str()) },
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            _ => None,
        };
        if !callee.is_some_and(|m| self.class_member_names().string_methods.contains(m)) {
            return false;
        }
        // Extract (class_name, method_name).
        let (class_name, method_name): (Option<String>, Option<String>) = match &func.kind {
            ExprKind::MemberAccess(bx_member_access12) => {let (recv, member) = (&bx_member_access12.expr, &bx_member_access12.member);
                // Runtime resolution first (reads the actual class_name
                // from the heap handle — reliable for class-typed
                // procedural locals). Fall back to static analysis
                // when the handle isn't available (e.g. a null check
                // before construction, or a `super.method()` call).
                let cn = self
                    .runtime_recv_class(recv)
                    .or_else(|| self.get_expr_type_name(recv))
                    .or_else(|| self.class_context_stack.last().cloned().flatten());
                (cn, Some(member.name.clone()))
            }
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let cn = self.class_context_stack.last().cloned().flatten();
                (cn, Some(h.path[0].name.name.clone()))
            }
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                // `obj.method(args)` parsed as a flat hierarchical
                // path [obj, method]. Resolve `obj` as a runtime
                // handle first (reliable for class-typed locals),
                // then static type, then assume it's a class name
                // for `ClassName::method()` calls.
                let first = &h.path[0].name.name;
                // The receiver is the path without the method's name.
                let recv = Expression::new(ExprKind::Ident(Box::new(hier_prefix(h))), h.span);
                let cn = self
                    .runtime_recv_class(&recv)
                    .or_else(|| self.get_expr_type_name(&recv))
                    .or_else(|| self.var_class_types.get(first).cloned())
                    .or_else(|| Some(first.clone()));
                let mn = h.path.last().unwrap().name.name.clone();
                (cn, Some(mn))
            }
            _ => (None, None),
        };
        let (cn, mn) = match (class_name, method_name) {
            (Some(c), Some(m)) => (c, m),
            _ => return false,
        };
        // Walk the class hierarchy looking for the method's return type.
        let mut cur = Some(cn);
        while let Some(cname) = cur {
            if let Some(cd) = self.module.classes.get(&cname) {
                if let Some(cm) = cd.methods.get(&mn) {
                    if let ClassMethodKind::Function(fd)
                    | ClassMethodKind::Extern(fd)
                    | ClassMethodKind::PureVirtual(fd) = &cm.kind
                    {
                        return self.method_return_is_string(&fd.return_type);
                    }
                    // Task → never returns a string.
                    return false;
                }
                cur = cd.extends.clone();
            } else {
                break;
            }
        }
        false
    }

    /// Best-effort: resolve a receiver expression to its runtime class name
    /// by reading the handle from `local_stack`/`this_stack` and looking up
    /// the `ClassInstance.class_name` in the heap. Used by
    /// `call_returns_string` when static type analysis fails.
    pub(super) fn runtime_recv_class(&self, recv: &Expression) -> Option<String> {
        let handle = self.eval_handle_expr(recv)?;
        self.heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|inst| inst.class_name.to_string())
    }

    /// Format a string and report how many of `args` the format
    /// specifiers consumed, so `format_args` can continue the LRM §21.2.1.2
    /// argument walk (several format strings may interleave in one call).
    pub(super) fn format_string_consumed(
        &mut self,
        fmt: &str,
        args: &[Expression],
        _tn: &str,
    ) -> (String, usize) {
        let mut result = String::new();
        let mut ai = 0;
        let mut chars = fmt.chars().peekable();
        // §21.2.1.7 `%0p` (compact): the arm below marks where its output
        // starts; the rewrite runs here on the NEXT iteration (or after the
        // loop) because the arm has many early-continue exits.
        while let Some(c) = chars.next() {
            if c == '%' {
                // §21.2.1.2: %[flags][width][.precision]<spec>. Flags: '-'
                // left-justifies (pad spaces on the right), '+' forces a sign
                // on decimal/real output. A width with a leading '0' selects
                // the minimal (leading-zero-trimmed) form for b/o/h; a bare
                // `%0<spec>` means "minimal width, no padding". For decimal
                // it zero-pads only under `--relax-format-zero-pad`, an
                // opt-in divergence from §21.2.1.2/.3 (see the 'd' arm).
                let mut left_align = false;
                let mut plus_sign = false;
                loop {
                    match chars.peek() {
                        Some('-') => {
                            left_align = true;
                            chars.next();
                        }
                        Some('+') => {
                            plus_sign = true;
                            chars.next();
                        }
                        _ => break,
                    }
                }
                let mut width_str = String::new();
                while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                    width_str.push(chars.next().unwrap());
                }
                let mut precision: Option<usize> = None;
                if chars.peek() == Some(&'.') {
                    chars.next();
                    let mut p = String::new();
                    while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                        p.push(chars.next().unwrap());
                    }
                    precision = Some(p.parse().unwrap_or(0));
                }
                let pad_width: usize = width_str.parse().unwrap_or(0);
                let zero_pad = width_str.starts_with('0');
                let has_width = !width_str.is_empty();
                // Resolve the final field width/pad-char and justify `core`.
                // `default_width` applies only when no explicit width is given.
                // `sign_aware`: only numeric conversions place zero-fill
                // after a sign. Text conversions zero-fill in front of
                // the whole field (`%04c` of 'c' is `000c`, `%04s` of
                // "-a" is `00-a` — never the corrupted `-00a`).
                // `zero_allowed`: decimal passes the
                // `--relax-format-zero-pad` opt-in (§21.2.1.3 space-pads
                // by default); other conversions keep their zero-fill.
                let field = |core: String,
                             default_width: usize,
                             sign_aware: bool,
                             zero_allowed: bool|
                 -> String {
                    let (w, zero) = if has_width {
                        (pad_width, zero_pad && zero_allowed)
                    } else {
                        (default_width, false)
                    };
                    // Width counts characters, not UTF-8 bytes: a packed
                    // %s byte >= 0x80 is one character but two bytes.
                    let core_w = core.chars().count();
                    if core_w >= w {
                        return core;
                    }
                    let pad = w - core_w;
                    if left_align {
                        format!("{}{}", core, " ".repeat(pad))
                    } else if zero {
                        // Zero-padding goes between the sign and the
                        // digits for numeric conversions only.
                        match core.chars().next() {
                            Some(sign @ ('-' | '+')) if sign_aware => {
                                format!("{}{}{}", sign, "0".repeat(pad), &core[1..])
                            }
                            _ => format!("{}{}", "0".repeat(pad), core),
                        }
                    } else {
                        format!("{}{}", " ".repeat(pad), core)
                    }
                };
                let push_raw_spec = |out: &mut String, spec: Option<char>| {
                    out.push('%');
                    if left_align {
                        out.push('-');
                    }
                    if plus_sign {
                        out.push('+');
                    }
                    out.push_str(&width_str);
                    if let Some(p) = precision {
                        use std::fmt::Write as _;
                        let _ = write!(out, ".{}", p);
                    }
                    if let Some(s) = spec {
                        out.push(s);
                    }
                };
                if let Some(&spec) = chars.peek() {
                    chars.next();
                    match spec {
                        '%' => {
                            if left_align || plus_sign || has_width || precision.is_some() {
                                push_raw_spec(&mut result, Some('%'));
                            } else {
                                result.push('%');
                            }
                        }
                        't' | 'T' => {
                            if ai < args.len() {
                                // Evaluate the time in scope units (§20.3),
                                // then apply the display units and precision.
                                // $timeformat's min field width (default 20,
                                // §20.4.3) governs a bare %t; an explicit
                                // `%NNt` width overrides it, `%0t` is minimal.
                                let (body, tf_width) = match &args[ai].kind {
                                    // §20.3.3: `$realtime` is the current
                                    // time in any scope's unit; format it
                                    // from the tick counter.
                                    ExprKind::SystemCall(bx_system_call3)
                                        if matches!(
                                            bx_system_call3.name.as_str(),
                                            "$realtime" | "$__xz_realtime_at"
                                        ) =>
                                    {let _name = &bx_system_call3.name;
                                        self.format_current_time_parts()
                                    }
                                    // §3.14.2.3: a read in a package, class
                                    // or compilation-unit subroutine is in
                                    // the declaring scope's unit, which the
                                    // display then scales from, also inside
                                    // parentheses or arithmetic (#1689).
                                    _ if Self::scoped_time_unit(&args[ai]).is_some() => {
                                        let unit_exp =
                                            Self::scoped_time_unit(&args[ai]).unwrap_or(0);
                                        let value = self.eval_expr(&args[ai]);
                                        self.format_time_parts_in(&value, unit_exp)
                                    }
                                    _ => {
                                        let value = self.eval_expr(&args[ai]);
                                        self.format_time_parts(&value)
                                    }
                                };
                                result.push_str(&field(body, tf_width, false, true));
                                ai += 1;
                            }
                        }
                        'p' | 'P' => {
                            // §21.2.1.7 defines no width for `%p`; `%0p`
                            // prints as `%p` (#566, majority), not a
                            // brace-less list.
                            if ai < args.len() {
                                let arg = &args[ai];
                                ai += 1;
                                // §10.9: an unpacked typed pattern renders as a
                                // variable of its type.
                                if let Some(Some(s)) =
                                    self.with_typed_pattern_storage(arg, |sim, held| {
                                        let ExprKind::Ident(h) = &held.kind else {
                                            return None;
                                        };
                                        sim.p_top_level = true;
                                        sim.render_p_var(&h.path[0].name.name)
                                    })
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                self.p_top_level = true;
                                // §21.2.1.7: a packed typed pattern renders as a
                                // value of its own type.
                                if let ExprKind::TypedPattern { ty, .. } = &arg.kind
                                    && is_packed(ty, self)
                                {
                                    let v = self.eval_expr(arg);
                                    result.push_str(&self.render_p_value_typed(&v, ty));
                                    continue;
                                }
                                if let Some(core) = self.render_p_string_or_enum(arg) {
                                    result.push_str(&core);
                                    continue;
                                }
                                // §21.2.1.7: a parameter of a structure type.
                                if let ExprKind::Ident(h) = &arg.kind
                                    && h.path.len() == 1
                                    && h.path[0].selects.is_empty()
                                    && let Some(s) =
                                        self.render_p_struct_param(&h.path[0].name.name)
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                // §8.9: a static fixed array or a row of one
                                // (`Cls::S`, `C#(T)::S`, `h.S`, a bare `S`),
                                // or an element spelled `Cls::S[i]`.
                                if !self.module.classes.is_empty()
                                    && matches!(
                                        arg.kind,
                                        ExprKind::Ident(_)
                                            | ExprKind::MemberAccess(_)
                                            | ExprKind::Index { .. }
                                    )
                                    && let Some(s) = self.render_p_static_fixed_operand(arg)
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                // §21.2.1.7: a SUBROUTINE-local scalar variable
                                // (`int x; string s; T _t;` inside a task/
                                // function) does not live in the module `signals`
                                // map, so the name-based `render_p_var` path below
                                // reads nothing and prints `x`/empty. Its runtime
                                // value sits in the current `local_stack` frame,
                                // reachable through `eval_expr` (the same read the
                                // `%0d`/`%0h` arms use, which work). For a bare
                                // scalar local, evaluate it and render directly —
                                // quoting WHEN the declared type is `string`
                                // (resolving a type parameter `T` to its concrete
                                // bound, so `T=string` prints a quoted string and
                                // `T=int` prints a number).
                                if let ExprKind::Ident(h) = &arg.kind {
                                    if h.path.len() == 1
                                        && h.path[0].selects.is_empty()
                                        && !self.local_stack.is_empty()
                                    {
                                        let nm = &h.path[0].name.name;
                                        let is_local = self
                                            .local_stack
                                            .last()
                                            .is_some_and(|f| f.contains_key(nm));
                                        if is_local && !self.local_ident_is_collection(nm) {
                                            let is_str = self.p_local_is_string(nm);
                                            let v = self.eval_expr(arg);
                                            // A packed-struct or enum formal or
                                            // local renders from its declared type.
                                            if let Some(dt) = self.p_decl_type(arg) {
                                                if let Some(core) =
                                                    self.render_p_class_sized_struct(&dt, &v)
                                                {
                                                    result.push_str(&core);
                                                    continue;
                                                }
                                                if (matches!(self.resolve_dt(&dt), DataType::Struct(su) if su.packed)
                                                    || self.p_enum_label(&Value::zero(1), &dt).is_some())
                                                    && super::elaborate::resolve_type_width(
                                                        &dt,
                                                        Some(&self.module.parameters),
                                                        Some(&self.module.typedefs),
                                                    ) == v.width
                                                {
                                                    let core = self.render_p_value_typed(&v, &dt);
                                                    result.push_str(&core);
                                                    continue;
                                                }
                                            }
                                            let core = Self::render_p_value(&v, is_str);
                                            result.push_str(&core);
                                            continue;
                                        }
                                    }
                                }
                                // §21.2.1.7, §8.25 (#1842): a method call
                                // returning a packed struct sized by its
                                // class's parameters, from any scope.
                                if let Some(core) = self.render_p_class_call_sized_struct(arg) {
                                    result.push_str(&core);
                                    continue;
                                }
                                // §21.2.1.7, §8.25 (#1842): an element or
                                // member select of a class property, from any
                                // scope, at the owning object's widths.
                                if matches!(
                                    arg.kind,
                                    ExprKind::Index { .. } | ExprKind::MemberAccess(_)
                                ) || matches!(&arg.kind, ExprKind::Ident(h) if h.path.len() > 1)
                                {
                                    if let Some(core) = self.render_p_class_prop_path(arg) {
                                        result.push_str(&core);
                                        continue;
                                    }
                                }
                                // §21.2.1.7, §13.4.1: a call returning an
                                // unpacked array prints the elements it
                                // returns, as the same value in a variable.
                                if let Some(src) = self.ret_collection_operand(arg) {
                                    self.p_top_level = true;
                                    let core = src
                                        .and_then(|s| self.render_p_var(&s))
                                        .unwrap_or_else(|| "'{}".to_string());
                                    result.push_str(&core);
                                    continue;
                                }
                                // §21.2.1.7: a call returning an unpacked struct.
                                if let Some(core) = self.render_p_struct_call(arg) {
                                    result.push_str(&core);
                                    continue;
                                }
                                // §21.2.1.7: preserve expression types even without
                                // a named variable, including rebased interface members.
                                let string_expr = matches!(
                                    arg.kind,
                                    ExprKind::Call(_) | ExprKind::Concatenation(_)
                                        | ExprKind::SystemCall(_) | ExprKind::Conditional { .. }
                                        | ExprKind::Paren(_) | ExprKind::Replication(_)
                                ) && self.operand_has_string_type(arg);
                                if string_expr || self.vif_rebase_expr(arg)
                                    .is_some_and(|e| self.operand_has_string_type(&e))
                                {
                                    let v = self.eval_expr(arg);
                                    result.push_str(&Self::render_p_value(&v, true));
                                    continue;
                                }
                                // §7.12.1: an array LOCATOR call (`q.unique()`,
                                // `q.find with (…)`, `q.min()`) RETURNS a queue.
                                // Only the ASSIGNMENT path materialized that, so
                                // used directly as an argument the call fell
                                // through to scalar evaluation and printed 0 —
                                // `r = q.unique(); $display("%p", r);` was right
                                // while the one-liner was silently wrong.
                                if let Some((arr_name, mname, filter, iter_name)) =
                                    self.locator_call(arg)
                                {
                                    let idxs = self.locator_indices_named(
                                        &arr_name,
                                        &mname,
                                        filter.as_ref(),
                                        iter_name.as_deref(),
                                    );
                                    let tmp =
                                        self.materialize_locator_temp(&arr_name, &mname, &idxs);
                                    // An `_index` form yields indices: strings
                                    // only for a string-keyed array.
                                    let is_str = if mname.ends_with("_index") {
                                        self.is_string_keyed_array(&arr_name)
                                    } else {
                                        self.string_signals.contains(&arr_name)
                                            || self.class_coll_holds_strings(&arr_name)
                                    };
                                    // §21.2.1.6: an enum result (key or element
                                    // type) prints its labels.
                                    let enum_ty = if !mname.ends_with("_index") {
                                        self.class_member_coll_type(&arr_name)
                                            .cloned()
                                            .or_else(|| self.p_elem_type(&arr_name))
                                            .and_then(|dt| match dt {
                                                DataType::TypeReference { name, .. } => {
                                                    Some(name.qualified())
                                                }
                                                _ => None,
                                            })
                                    } else if self.is_associative_array(&arr_name) {
                                        self.assoc_key_type_name(&arr_name)
                                    } else {
                                        None
                                    };
                                    let members =
                                        enum_ty.as_deref().and_then(|t| self.enum_members_named(t));
                                    let mut parts: Vec<String> = Vec::with_capacity(idxs.len());
                                    for i in 0..idxs.len() {
                                        if let Some(v) = self
                                            .get_signal_value_by_name(&format!("{}[{}]", tmp, i))
                                        {
                                            let label =
                                                members.and_then(|m| Self::enum_label(m, &v));
                                            parts.push(label.unwrap_or_else(|| {
                                                Self::render_p_value(&v, is_str)
                                            }));
                                        }
                                    }
                                    self.cleanup_dyn_storage(&tmp);
                                    result.push_str(&format!("'{{{}}}", parts.join(", ")));
                                    continue;
                                }
                                if let Some(s) = self.render_p_tagged_union_expr(arg) {
                                    result.push_str(&s);
                                    continue;
                                }
                                if let ExprKind::Ident(h) = &arg.kind {
                                    let name = self.resolve_hier_name(h);
                                    if let Some(tag) = self.active_union_tag.get(&*name).cloned() {
                                        let v = self.eval_expr(arg);
                                        result.push_str(&format!(
                                            "'{{tagged {}:{}}}",
                                            tag,
                                            v.to_dec_string()
                                        ));
                                        continue;
                                    }
                                }
                                // §21.2.1.7: a fixed-array or unpacked-struct
                                // CLASS property renders from its declared type.
                                if !self.no_class_objects()
                                    && let Some((handle, prop)) = self.class_prop_receiver(arg)
                                    && let Some(s) = self.render_p_class_prop(handle, &prop)
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                // A class collection's row or unpacked-struct
                                // element renders from its instance cells.
                                if !self.no_class_objects()
                                    && let Some(s) = self
                                        .render_p_class_row(arg)
                                        .or_else(|| self.render_p_class_struct_elem(arg))
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                // §8.9/§8.25: a static collection named bare in
                                // a static method of a parameterized class is
                                // the specialization's store (`P#int::q`).
                                if let ExprKind::Ident(h) = &arg.kind
                                    && h.path.len() == 1
                                    && h.path[0].selects.is_empty()
                                    && let Some(k) = self
                                        .static_method_coll_key(&h.path[0].name.name)
                                        .or_else(|| {
                                            self.bare_static_coll(&h.path[0].name.name)
                                                .map(|(_, k)| k)
                                        })
                                    && let Some(s) = self.render_p_var(&k)
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                // §21.2.1.7: a class object prints its properties
                                // named, in declaration order (base first); a
                                // null handle prints `null`. Only a genuinely
                                // class-typed variable takes this path, so a
                                // plain int is never read as a handle, and a
                                // local array hides a property of its name.
                                if let ExprKind::Ident(h) = &arg.kind {
                                    if h.path.len() == 1
                                        && self.dyn_name_lookup(&h.path[0].name.name).is_none()
                                        && self.class_of_var(&h.path[0].name.name).is_some()
                                    {
                                        let handle = self.eval_expr(arg).to_u64().unwrap_or(0);
                                        if handle == 0 {
                                            result.push_str("null");
                                            continue;
                                        }
                                        if let Some(members) =
                                            self.class_object_members(handle as usize)
                                        {
                                            let parts: Vec<String> = members
                                                .iter()
                                                .filter_map(|(n, v, is_str)| {
                                                    let r = self.render_p_object_member(
                                                        handle as usize,
                                                        n,
                                                        v.as_ref(),
                                                        *is_str,
                                                    )?;
                                                    Some(format!("{}:{}", n, r))
                                                })
                                                .collect();
                                            result.push_str(&format!("'{{{}}}", parts.join(", ")));
                                            continue;
                                        }
                                    }
                                }
                                // A collection PROPERTY receiver (`o.q` where q
                                // is a native queue/assoc member) lives under the
                                // instance-scoped name `<handle>#<member>` — the
                                // flat path "o.q" matches nothing, so resolve it
                                // first or the fallback prints a raw 0.
                                if let Some(scoped) = self.expr_assoc_name(arg) {
                                    if let Some(s) = self.render_p_var(&scoped) {
                                        result.push_str(&s);
                                        continue;
                                    }
                                }
                                // §21.2.1.7 / §7.2: a WHOLE unpacked-struct
                                // CLASS property (`c.first` bound through a
                                // class type parameter, UVM's
                                // `uvm_built_in_pair #(s,s)` first/second).
                                // Its leaves live in the instance PropMap, not
                                // the flat signal namespace, so `render_p_var`
                                // treats `first` as an untyped strip and
                                // prints a raw packed value / x. Resolve the
                                // receiver + property and render member-wise.
                                if !self.no_class_objects()
                                    && let Some(((handle, recv_prop), su)) = self
                                        .class_prop_receiver(arg)
                                        .zip(self.class_prop_struct_of(arg))
                                {
                                    let rendered =
                                        self.render_p_class_prop_struct(handle, &recv_prop, &su);
                                    result.push_str(&rendered);
                                    continue;
                                }
                                // §6.16/§21.2.1.7: a STRING class property
                                // (`c.s`, or a type PARAMETER bound to
                                // `string` — UVM's `uvm_built_in_pair #(string,
                                // string)` first/second). Its value lives in
                                // the instance PropMap under the bare property
                                // name, but `render_p_var` treats `s` as an
                                // untyped strip and prints the first byte
                                // (`121` for "y"). Render it as a quoted
                                // string.
                                if !self.no_class_objects()
                                    && let Some((handle, prop)) = self.class_prop_receiver(arg)
                                    && (self.class_prop_type_name(handle, &prop).as_deref()
                                        == Some("string")
                                        || self.class_prop_declared_string(handle, &prop))
                                {
                                    if let Some(v) = self
                                        .heap
                                        .get(handle)
                                        .and_then(|o| o.as_ref())
                                        .and_then(|i| i.read_prop(&prop))
                                        .cloned()
                                    {
                                        result.push_str(&Self::render_p_value(&v, true));
                                        continue;
                                    }
                                }
                                // An ELEMENT of a class-property collection of
                                // unpacked structs keeps its leaves under the
                                // instance (`<h>#q[i].<m>`), not the flat name.
                                if !self.no_class_objects()
                                    && let Some(flat) = self.flat_member_name(arg)
                                    && let Some(cut) = flat.find('[')
                                    && flat.ends_with(']')
                                    && !flat[cut..].contains('.')
                                {
                                    let storage = self.resolve_locator_storage(&flat[..cut]);
                                    if storage != flat[..cut]
                                        && let Some(su) = self.queue_elem_struct(&storage)
                                    {
                                        let elem = format!("{}{}", storage, &flat[cut..]);
                                        let s = self.render_p_typed(&elem, &DataType::Struct(su));
                                        result.push_str(&s);
                                        continue;
                                    }
                                }
                                // §21.2.1.7, §8.25, §6.18 (#1764): a packed
                                // struct/union class property sized by a class
                                // parameter or constant renders under the
                                // owning object's specialization values.
                                if !self.p_operand_is_collection(arg)
                                    && let Some(s) = self.render_p_class_prop_sized_struct(arg)
                                {
                                    result.push_str(&s);
                                    continue;
                                }
                                // §21.2.1.7: a PACKED struct, union or enum
                                // operand the name-based paths do not type —
                                // a class property (handle, `this`, bare,
                                // static, specialized), an interface or
                                // virtual-interface member, an element of a
                                // collection of them, a queue slice, a
                                // function result or a subroutine formal —
                                // renders from its declared type. Each printed
                                // one flat decimal.
                                if !self.p_operand_is_collection(arg)
                                    && let Some(dt) = self.p_decl_type(arg)
                                    && let resolved = self.resolve_dt(&dt)
                                    && let in_class_packed = (matches!(
                                        self.class_context_stack.last(),
                                        Some(Some(_))
                                    ) && match &dt {
                                        DataType::TypeReference {
                                            name, dimensions, ..
                                        } if dimensions.is_empty() && !name.has_scope() => self
                                            .class_context_stack
                                            .last()
                                            .and_then(|c| c.as_deref())
                                            .and_then(|c| {
                                                self.class_typedef_target_chain(c, &name.name.name)
                                            })
                                            .is_some_and(
                                                |(_, t)| matches!(t, DataType::Struct(su) if su.packed),
                                            ),
                                        DataType::Struct(su) => su.packed,
                                        _ => false,
                                    })
                                    && (in_class_packed
                                        || matches!(&resolved, DataType::Struct(su) if su.packed)
                                        || self.p_enum_label(&Value::zero(1), &dt).is_some()
                                        || matches!(&dt, DataType::TypeReference { name, .. }
                                            if self.module.enum_members.contains_key(&name.qualified())
                                                || self.module.enum_members.contains_key(&name.name.name)))
                                {
                                    let w = super::elaborate::resolve_type_width(
                                        &dt,
                                        Some(&self.module.parameters),
                                        Some(&self.module.typedefs),
                                    );
                                    if let ExprKind::RangeSelect(bx_range_select) = &arg.kind
                                        && let Some(flat) = self.flat_member_name(&bx_range_select.expr)
                                    {let (_expr, left, right) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right);
                                        let l = self.eval_expr(left).to_u64().unwrap_or(0) as i64;
                                        let r = self.eval_expr(right).to_u64().unwrap_or(0) as i64;
                                        let (lo, hi) = (l.min(r), l.max(r));
                                        let parts: Vec<String> = (lo..=hi)
                                            .map(|i| self.render_p_typed(&format!("{flat}[{i}]"), &dt))
                                            .collect();
                                        result.push_str(&format!("'{{{}}}", parts.join(", ")));
                                        continue;
                                    }
                                    let v = self.eval_expr(arg);
                                    if let Some(s) = self.render_p_class_sized_struct(&dt, &v) {
                                        result.push_str(&s);
                                        continue;
                                    }
                                    if v.width == w || w == 0 {
                                        let s = self.render_p_value_typed(&v, &dt);
                                        result.push_str(&s);
                                        continue;
                                    }
                                }
                                // An indexed lane of a signed named integral type keeps
                                // its signing even if its flattened storage is unsigned.
                                if matches!(arg.kind, ExprKind::Index { .. })
                                    && self.packed_named_select_signed(arg)
                                {
                                    let mut v = self.eval_expr(arg);
                                    v.is_signed = true;
                                    result.push_str(&v.to_dec_string());
                                    continue;
                                }
                                // §21.2.1.7: type-directed recursive render —
                                // nested structs, unpacked arrays, enum labels,
                                // strings and reals, in declaration order.
                                if let Some(flat) = self.flat_member_name(arg) {
                                    // Whole variables AND flattened sub-paths
                                    // (`arr[0]`, `c.nodes`, `cmb[10].str`) are
                                    // rendered from their declared type.
                                    let mut rendered = self.render_p_var(&flat);
                                    if rendered.is_none()
                                        && self.signal_name_to_id.contains_key(flat.as_str())
                                    {
                                        // Untyped leaf: render the raw value.
                                        let is_str = self.string_signals.contains(&flat);
                                        rendered = self
                                            .get_signal_value_by_name(&flat)
                                            .map(|v| Self::render_p_value(&v, is_str));
                                    }
                                    if let Some(mut s) = rendered {
                                        // §21.2.1.7: an implementation may cap the
                                        // string (at least 1024 chars); on truncation
                                        // it must warn.
                                        const P_MAX_LEN: usize = 8192;
                                        if s.len() > P_MAX_LEN {
                                            s.truncate(P_MAX_LEN);
                                            s.push_str("...");
                                            self.stdout_writeln(
                                                "[xezim][warning] %p output truncated at 8192 characters (IEEE 1800-2017 §21.2.1.7)",
                                            );
                                        }
                                        result.push_str(&s);
                                        continue;
                                    }
                                }
                                // A hierarchical spelling (`host_mod.payload`
                                // from a bound checker, §23.8 upward naming)
                                // is not the storage key — resolve it and
                                // retry the type-directed render. Class-body
                                // code parses the same reference as a
                                // MemberAccess chain, so go through the flat
                                // name rather than requiring an Ident shape.
                                if let Some(flat) = self.flat_member_name(arg) {
                                    if flat.contains('.') {
                                        let ident = HierarchicalIdentifier {
                                            root: None,
                                            module_scoped: false,
                                            path: vec![HierPathSegment {
                                                name: crate::ast::Identifier {
                                                    name: flat.clone(),
                                                    span: arg.span,
                                                },
                                                selects: Vec::new(),
                                                scoped: false,
                                            }],
                                            span: arg.span,
                                            cached_signal_id: crate::ast::cache::SignalCache::new(None),
                                            cached_resolved_name: crate::ast::cache::NameCache::new(),
                                            bound: crate::ast::binding::Bound::UNSET,
                                        };
                                        let resolved = self.resolve_hier_name(&ident);
                                        if resolved != flat {
                                            if let Some(s) = self.render_p_var(&resolved) {
                                                result.push_str(&s);
                                                continue;
                                            }
                                        }
                                    }
                                }
                                // Fallback: one-level named members (declared
                                // somewhere we don't record a full type for).
                                if let Some(members) = self.struct_members_ordered(arg) {
                                    let mut parts = Vec::with_capacity(members.len());
                                    for (mname, fexpr) in &members {
                                        // A `string` member is tracked by its
                                        // dotted signal name.
                                        let is_str = match &fexpr.kind {
                                            ExprKind::Ident(fh) => {
                                                let n = self.resolve_hier_name(fh);
                                                self.string_signals.contains(&*n)
                                            }
                                            _ => false,
                                        };
                                        let v = self.eval_expr(fexpr);
                                        parts.push(format!(
                                            "{}:{}",
                                            mname,
                                            Self::render_p_value(&v, is_str)
                                        ));
                                    }
                                    result.push_str(&format!("'{{{}}}", parts.join(", ")));
                                    continue;
                                }
                                // Fallback: member order unknown (struct declared
                                // somewhere we don't record) — emit unnamed values
                                // rather than a flattened decimal / X.
                                if let Some(fields) = self.expand_struct_target(arg) {
                                    let mut parts = Vec::with_capacity(fields.len());
                                    for (_n, fexpr) in &fields {
                                        parts.push(self.eval_expr(fexpr).to_dec_string());
                                    }
                                    result.push_str(&format!("'{{{}}}", parts.join(", ")));
                                    continue;
                                }
                                // §21.2.1.7: a DIRECT queue/array slice
                                // (`$display("%p", q[1:3])`) — render the
                                // element range as a list, not the concatenated
                                // packed value the raw fallback would print.
                                if let ExprKind::RangeSelect(bx_range_select1) = &arg.kind
                                {let (expr, left, right, kind) = (&bx_range_select1.expr, &bx_range_select1.left, &bx_range_select1.right, &bx_range_select1.kind);
                                    if matches!(kind, RangeKind::Constant) {
                                        if let ExprKind::Ident(h) = &expr.kind {
                                            let nm = self.resolve_hier_name(h);
                                            let is_coll = self.has_array_entry(&*nm)
                                                || self.has_dynamic_array(&*nm);
                                            if is_coll {
                                                let is_dyn =
                                                    self.has_dynamic_array(&*nm);
                                                let (arr_lo, arr_hi) = self.array_bounds_opt(&*nm)
                                                    .map(|(lo, hi, _)| (lo, hi))
                                                    .unwrap_or((0, 0));
                                                // `$` in the slice resolves to the
                                                // last valid index (size-1 for a
                                                // queue/dynamic array).
                                                let upper = if is_dyn {
                                                    self.get_queue_size(&nm) as i64 - 1
                                                } else {
                                                    arr_hi
                                                };
                                                self.dollar_bound.push(upper);
                                                let mut l =
                                                    self.eval_expr(left).to_i64().unwrap_or(0);
                                                let mut r =
                                                    self.eval_expr(right).to_i64().unwrap_or(0);
                                                self.dollar_bound.pop();
                                                // §7.10.1: a queue slice `q[a:b]`
                                                // with a > b is empty.
                                                if is_dyn && l > r {
                                                    result.push_str("'{}");
                                                    continue;
                                                }
                                                if l > r {
                                                    std::mem::swap(&mut l, &mut r);
                                                }
                                                // Clamp to the collection's live
                                                // element range.
                                                l = l.max(arr_lo);
                                                r = r.min(upper);
                                                let is_str = self.string_signals.contains(&*nm);
                                                let mut parts: Vec<String> = Vec::new();
                                                for i in l..=r {
                                                    let en = format!("{}[{}]", nm, i);
                                                    if let Some(v) =
                                                        self.get_signal_value_by_name(&en)
                                                    {
                                                        parts
                                                            .push(Self::render_p_value(&v, is_str));
                                                    }
                                                }
                                                result.push_str(&format!(
                                                    "'{{{}}}",
                                                    parts.join(", ")
                                                ));
                                                continue;
                                            }
                                        }
                                    }
                                }
                                // §21.2.1.7: a class FIXED-ARRAY property
                                // (`c.arr`) renders as an element list — the
                                // scalar fallback below printed 0.
                                let obj_prop: Option<(usize, String)> = match &arg.kind {
                                    ExprKind::MemberAccess(bx_member_access13) => {let (b, member) = (&bx_member_access13.expr, &bx_member_access13.member);
                                        let hh = self.eval_expr(b).to_u64().unwrap_or(0) as usize;
                                        Some((hh, member.name.clone()))
                                    }
                                    ExprKind::Ident(ih)
                                        if ih.path.len() == 2
                                            && ih.path.iter().all(|s| s.selects.is_empty()) =>
                                    {
                                        let obj = ih.path[0].name.name.clone();
                                        self.eval_ident_handle(&obj)
                                            .map(|hv| (hv, ih.path[1].name.name.clone()))
                                    }
                                    _ => None,
                                };
                                if let Some((h, prop)) = obj_prop {
                                    if h != 0 && h < self.heap.len() {
                                        let mut cur = self
                                            .heap
                                            .get(h)
                                            .and_then(|o| o.as_ref())
                                            .map(|i| i.class_name.to_string());
                                        let mut range: Option<(i64, i64)> = None;
                                        let mut guard = 0;
                                        while let Some(c) = cur {
                                            guard += 1;
                                            if guard > 64 {
                                                break;
                                            }
                                            let Some(cd) = self.module.classes.get(&c) else {
                                                break;
                                            };
                                            if let Some(&(lo, hi, _w)) =
                                                cd.array_properties.get(&prop)
                                            {
                                                range = Some(self.inst_fixed_bounds(
                                                    cd,
                                                    h,
                                                    &prop,
                                                    (lo, hi),
                                                ));
                                                break;
                                            }
                                            cur = cd.extends.clone();
                                        }
                                        if let Some((lo, hi)) = range {
                                            let nm = format!("{}#{}", h, prop);
                                            let is_str = self.string_signals.contains(&nm);
                                            let mut parts: Vec<String> = Vec::new();
                                            // §21.2.1.7: `%p` lists the
                                            // elements left to right.
                                            let desc = self.module.descending_arrays.contains(&nm);
                                            for k in 0..=(hi - lo) {
                                                let i = if desc { hi - k } else { lo + k };
                                                let v = self
                                                    .get_signal_value_by_name(&format!(
                                                        "{}[{}]",
                                                        nm, i
                                                    ))
                                                    .unwrap_or_else(|| Value::zero(32));
                                                parts.push(Self::render_p_value(&v, is_str));
                                            }
                                            result.push_str(&format!("'{{{}}}", parts.join(", ")));
                                            continue;
                                        }
                                    }
                                }
                                let v = self.eval_expr(arg);
                                result.push_str(&v.to_dec_string());
                            }
                        }
                        'm' | 'M' => {
                            // %m: hierarchical name of the current scope. It
                            // consumes NO argument, so it must not be gated on
                            // one being available — `$display("%m")` printed
                            // nothing at all (issue #25).
                            result.push_str(&self.m_path());
                        }
                        'l' | 'L' => {
                            // §21.2.1 / §33.7: library.cell binding of the
                            // module instance containing the display. Like
                            // %m it consumes no argument; it printed the
                            // literal "%l" before.
                            result.push_str(&field(self.l_path(), 0, false, false));
                        }
                        _ => {
                            // §21.2.1: only a known specifier consumes an
                            // argument. Deciding that first keeps an unknown
                            // `%q` from evaluating the next actual (and its
                            // side effects, `f()` / `i++`) and then handing
                            // it back to the following specifier.
                            let consumes = matches!(
                                spec,
                                'd' | 'D'
                                    | 'b' | 'B'
                                    | 'o' | 'O'
                                    | 'h' | 'H'
                                    | 'x' | 'X'
                                    | 'f' | 'F'
                                    | 'e' | 'E'
                                    | 'g' | 'G'
                                    | 's' | 'S'
                                    | 'c' | 'C'
                                    | 'u' | 'U'
                                    | 'z' | 'Z'
                                    | 'v' | 'V'
                            );
                            if !consumes {
                                push_raw_spec(&mut result, Some(spec));
                            } else if ai < args.len() {
                                let v = self.eval_expr(&args[ai]);
                                ai += 1;
                                // §6.12.2: an integral letter prints a real as
                                // an integer (see `real_fmt_int`).
                                let v = if v.is_real
                                    && matches!(
                                        spec,
                                        'd' | 'D'
                                            | 'b'
                                            | 'B'
                                            | 'o'
                                            | 'O'
                                            | 'h'
                                            | 'H'
                                            | 'x'
                                            | 'X'
                                            | 'c'
                                            | 'C'
                                    ) {
                                    Self::real_fmt_int(&v)
                                } else {
                                    v
                                };
                                match spec {
                                    'd' | 'D' => {
                                        // §21.2.1.2: default field width is
                                        // the widest decimal the operand's
                                        // type can take (sign included).
                                        // %0d = minimum width; %0Nd and %Nd
                                        // space-pad (§21.2.1.3; zero-fill is
                                        // --relax-format-zero-pad only);
                                        // %-Nd left-justifies.
                                        let mut core = v.to_dec_string();
                                        if plus_sign && !core.starts_with('-') {
                                            core.insert(0, '+');
                                        }
                                        let dw = Self::dec_default_width(v.width, v.is_signed);
                                        // §21.2.1.2/.3: the width is a
                                        // plain decimal number (`02` is 2,
                                        // no zero-fill flag) and decimals
                                        // space-pad, so `%02d` of 0 is
                                        // ` 0` by default. The C-style
                                        // zero-fill UVM env naming relies
                                        // on (`master_agent[00]`) is the
                                        // opt-in `--relax-format-zero-pad`
                                        // divergence. `%0d` alone is the
                                        // minimum-width form (width 0,
                                        // nothing to pad) and `%-06d`
                                        // left-justifies with spaces either
                                        // way. Under the flag `field` places
                                        // the zeros after any sign (`%04d`
                                        // of -5 is `-005`). An unknown
                                        // value prints a bare x/z status
                                        // letter (§21.2.1.2), which
                                        // space-pads like inf/nan rather
                                        // than zero-padding to `000x`.
                                        let unknown = core
                                            .trim_start_matches(['-', '+'])
                                            .chars()
                                            .all(|c| matches!(c, 'x' | 'X' | 'z' | 'Z'));
                                        if unknown && zero_pad && !left_align {
                                            let w = if has_width { pad_width } else { dw };
                                            result.push_str(
                                                &" ".repeat(w.saturating_sub(core.len())),
                                            );
                                            result.push_str(&core);
                                        } else {
                                            result.push_str(&field(
                                                core,
                                                dw,
                                                true,
                                                relax_format_zero_pad(),
                                            ));
                                        }
                                    }
                                    'b' | 'B' => {
                                        let full = v.to_bin_string();
                                        if has_width {
                                            Self::push_radix(
                                                &mut result,
                                                &full,
                                                pad_width,
                                                left_align,
                                            );
                                        } else {
                                            result.push_str(&full);
                                        }
                                    }
                                    'h' | 'H' | 'x' | 'X' => {
                                        let full = v.to_hex_string();
                                        if has_width {
                                            Self::push_radix(
                                                &mut result,
                                                &full,
                                                pad_width,
                                                left_align,
                                            );
                                        } else {
                                            result.push_str(&full);
                                        }
                                    }
                                    'o' | 'O' => {
                                        // Full width is ceil(bits/3) digits
                                        // (§21.2.1.3).
                                        let full = Self::bin_to_oct_string(&v.to_bin_string());
                                        if has_width {
                                            Self::push_radix(
                                                &mut result,
                                                &full,
                                                pad_width,
                                                left_align,
                                            );
                                        } else {
                                            result.push_str(&full);
                                        }
                                    }
                                    'f' | 'F' | 'g' | 'G' | 'e' | 'E' => {
                                        let x = v.to_f64();
                                        let upper = matches!(spec, 'F' | 'G' | 'E');
                                        let mut core = Self::nonfinite_float(x, upper)
                                            .unwrap_or_else(|| match spec {
                                                'f' | 'F' => {
                                                    format!("{:.*}", precision.unwrap_or(6), x)
                                                }
                                                'g' | 'G' => {
                                                    Self::format_g(x, precision.unwrap_or(6), upper)
                                                }
                                                // C-style exponent: `1.0e+02`, two
                                                // exponent digits minimum (§21.2.1.2).
                                                _ => Self::c_style_exp(
                                                    x,
                                                    precision.unwrap_or(6),
                                                    upper,
                                                ),
                                            });
                                        // §21.2.1.2: the `+` flag forces a sign
                                        // on %f/%e/%g just as it does on %d.
                                        if plus_sign && !core.starts_with('-') {
                                            core.insert(0, '+');
                                        }
                                        if x.is_finite() {
                                            result.push_str(&field(core, 0, true, true));
                                        } else {
                                            // §21.2.1.1 Table 21-2 gives the real
                                            // specifiers C's formatting, and C ignores
                                            // the `0` flag for infinity and NaN: the
                                            // field is padded with spaces, never `0`.
                                            let w = if has_width { pad_width } else { 0 };
                                            let pad = " ".repeat(w.saturating_sub(core.len()));
                                            if left_align {
                                                result.push_str(&core);
                                                result.push_str(&pad);
                                            } else {
                                                result.push_str(&pad);
                                                result.push_str(&core);
                                            }
                                        }
                                    }
                                    's' | 'S' => {
                                        // A literal takes the same field
                                        // treatment as a string variable —
                                        // `%5s` of "ab" is "   ab". Pushing the
                                        // literal raw dropped the width only for
                                        // literals, so the same format applied
                                        // to `s = "ab"` and to "ab" printed
                                        // differently. (The literal still
                                        // bypasses `to_sv_string`, which would
                                        // lose a literal's embedded NULs.)
                                        if let ExprKind::StringLiteral(s) = &args[ai - 1].kind {
                                            let lit = s.clone();
                                            result.push_str(&field(lit, 0, false, true));
                                        } else if self.expr_is_string_valued(&args[ai - 1]) {
                                            result.push_str(&field(
                                                v.to_sv_string(),
                                                0,
                                                false,
                                                true,
                                            ));
                                        } else {
                                            // §21.2.1.3 (measured): %s of a PACKED
                                            // operand renders ceil(width/8) chars —
                                            // every byte prints, NUL as a space
                                            // ("[  Hi]", "[A B]"); %0s strips the
                                            // leading NULs (minimal form).
                                            let minimal = has_width && pad_width == 0;
                                            let nbytes = (v.width as usize).div_ceil(8);
                                            let mut bytes: Vec<u8> = Vec::with_capacity(nbytes);
                                            for bi in (0..nbytes).rev() {
                                                let mut byte = 0u8;
                                                for b in 0..8usize {
                                                    let idx = bi * 8 + b;
                                                    if idx < v.width as usize
                                                        && v.get_bit(idx) == LogicBit::One
                                                    {
                                                        byte |= 1 << b;
                                                    }
                                                }
                                                bytes.push(byte);
                                            }
                                            if minimal {
                                                while bytes.first() == Some(&0) {
                                                    bytes.remove(0);
                                                }
                                            }
                                            let s: String = bytes
                                                .iter()
                                                .map(|&b| if b == 0 { ' ' } else { b as char })
                                                .collect();
                                            result.push_str(&field(s, 0, false, true));
                                        }
                                    }
                                    'c' | 'C' => {
                                        let b = (v.to_u64().unwrap_or(0) & 0xff) as u8;
                                        result.push_str(&field(
                                            (b as char).to_string(),
                                            0,
                                            false,
                                            true,
                                        ));
                                    }
                                    'u' | 'U' => {
                                        // §21.2.1.4: unformatted 2-state dump —
                                        // the aval words as raw little-endian
                                        // bytes, x/z read as 0, padded to whole
                                        // 32-bit words.
                                        result.push_str(&Self::unformatted_2state(
                                            &v.to_bin_string(),
                                        ));
                                    }
                                    'z' | 'Z' => {
                                        // §21.2.1.4: unformatted 4-state dump —
                                        // per 32-bit word the bval (x/z mask)
                                        // word then the aval word, little-endian.
                                        result.push_str(&Self::unformatted_4state(
                                            &v.to_bin_string(),
                                        ));
                                    }
                                    'v' | 'V' => {
                                        // §21.2.1.5 strength format: driven
                                        // strength abbreviation + logic value;
                                        // `z` displays as HiZ.
                                        let s = self.strength_field(&args[ai - 1], &v);
                                        result.push_str(&field(s, 0, false, true));
                                    }
                                    _ => unreachable!("specifier admitted above"),
                                }
                            } else {
                                push_raw_spec(&mut result, Some(spec));
                            }
                        }
                    }
                } else {
                    push_raw_spec(&mut result, None);
                }
            } else {
                // Backslashes in string literals were already decoded by the lexer
                // (§5.9.1 / §21.2.1.1), so treat `\` as an ordinary literal character.
                result.push(c);
            }
        }
        (result, ai)
    }

    /// Format and emit each queued `$strobe` after NBAs have applied
    /// (called once per event-loop iteration). Drains the queue so
    /// future iters don't replay old strobes.
    #[inline]
    pub(super) fn drain_pending_strobes(&mut self) {
        // Idle: the body below would return at once.
        if self.pending_strobes.is_empty() {
            return;
        }
        self.drain_pending_strobes_slow()
    }

    #[inline(never)]
    fn drain_pending_strobes_slow(&mut self) {
        if self.pending_strobes.is_empty() {
            return;
        }
        let queued = std::mem::take(&mut self.pending_strobes);
        for (name, args, scope, suffix) in queued {
            // Reinstall the ARMING context (like the $monitor re-render): the
            // postponed-region drain runs under whatever process happened to
            // finish last, so `%m` and hierarchical argument names must
            // resolve against the instance that executed the $strobe — a
            // strobe in a module bound under `u_dut.x` names that path, not
            // the top module.
            let saved_block = std::mem::replace(&mut self.m_block_scope, scope.clone());
            let saved_active = self.monitor_m_active;
            let saved_suffix = std::mem::replace(&mut self.monitor_m_suffix, suffix);
            self.monitor_m_active = true;
            let saved_hint = self.name_resolve_hint.borrow().clone();
            if !scope.is_empty() {
                *self.name_resolve_hint.borrow_mut() = Some(scope);
            }
            if let Some(radix_suffix) = name.strip_prefix("$fstrobe") {
                // §21.2.2 $fstrobeX(fd, fmt, …): format with $strobeX radix
                // rules, write to the file descriptor in args[0].
                let tn = format!("$strobe{}", radix_suffix);
                let _ = self.write_file_handle_named(&args, true, &tn);
            } else {
                let m = self.format_args(&args, &name);
                self.record_output(m.clone());
                self.stdout_writeln(&m);
            }
            *self.name_resolve_hint.borrow_mut() = saved_hint;
            self.monitor_m_suffix = saved_suffix;
            self.monitor_m_active = saved_active;
            self.m_block_scope = saved_block;
        }
    }

    /// LRM §4.4 observed-region drain. Each registered probe gets its
    /// predicate re-evaluated against the post-NBA settled state; the
    /// boolean outcome is folded into the assertion stats keyed by the
    /// probe's `name` so a concurrent property's pass/fail count shows up
    /// alongside the immediate-assertion counters in the coverage DB.
    ///
    /// Today's behavior: drains and evaluates whatever's queued. With no
    /// producer wired yet (M9 deferred), the queue is empty in practice
    /// and this is an inexpensive no-op.
    /// LRM §4.4 reactive-region drain. Executes any `Statement`s
    /// queued by program-block code or other reactive-region producers.
    /// Today's behavior: drains and runs whatever's queued. With no
    /// producer wired yet, the queue is empty and this is a cheap no-op.
    #[inline]
    pub(super) fn drain_reactive_region(&mut self) {
        // Idle: the body below would return at once.
        if self.reactive_conts.is_empty() && self.pending_reactive.is_empty() {
            return;
        }
        self.drain_reactive_region_slow()
    }

    #[inline(never)]
    fn drain_reactive_region_slow(&mut self) {
        if !self.reactive_conts.is_empty() {
            self.drain_reactive_conts();
        }
        if self.pending_reactive.is_empty() {
            return;
        }
        let blocks = std::mem::take(&mut self.pending_reactive);
        self.late_resume_epoch += blocks.iter().map(|(b, _)| b.len() as u64).sum::<u64>();
        // Program-block (`program ... endprogram`, LRM §24) initial blocks
        // execute in the reactive region, but they must use the *same* statement
        // executor as module initials (`run_process_stmts`), not the bare
        // `exec_statement` loop. That executor carries the task/method
        // `this`-binding semantics. Routing through `run_process_stmts` makes
        // module-top and program-top behavior identical. Allocate a fresh pid
        // so process-scoped bookkeeping (disable labels, scope hints) has
        // somewhere to attach.
        let mut ended = Vec::new();
        for (stmts, scope) in blocks {
            if self.finished {
                break;
            }
            let pid = self.next_pid;
            self.next_pid += 1;
            if let Some(first) = stmts.first() {
                self.process_origin
                    .insert(pid, (first.span, "program initial block"));
            }
            // `%m` and bare names resolve in the program instance.
            self.current_scope.clone_from(&scope);
            self.program_pids.insert(pid);
            self.program_pid_scope.insert(pid, scope.clone());
            self.program_initial_pids.insert(pid);
            *self.program_initials_live.entry(scope.clone()).or_default() += 1;
            if !scope.is_empty() {
                self.process_scope_hint.insert(pid, scope);
            }
            let saved = std::mem::replace(&mut self.in_reactive_drain, true);
            // §9.3.2: route program-initial processes through the scheduled-
            // process wrapper so a process that suspends inside a class task
            // (`c.run()` with a `#delay`/`fork..join` in its body) parks its
            // `this`/local context for the resume. A bare `run_process_stmts`
            // call left that context on the simulator, the next process cleared
            // it, and the resumed method body read every member through a null
            // `this`.
            self.run_scheduled_process(pid, &ProcCont::from_vec(stmts));
            self.in_reactive_drain = saved;
            if !self.is_pid_suspended(pid) {
                ended.push(pid);
            }
        }
        // An initial procedure that ended without waiting ends after every
        // program has started, so the implicit `$finish` (§24.3) cannot come
        // before a later program's first statement.
        for pid in ended {
            self.child_finished(pid);
        }
        // A program initial that ran into `#0` resumes in Re-Inactive, still
        // within this Reactive region set.
        if self.take_program_wakeups() || self.take_program_reinactive() {
            self.drain_reactive_conts();
        }
    }

    /// §24.3 / §4.4: run the program-process continuations woken this slot
    /// (`reactive_conts`) in the Reactive region.
    #[cold]
    #[inline(never)]
    pub(super) fn drain_reactive_conts(&mut self) {
        let mut guard = 0u32;
        let mut guard_state = 0;
        while (!self.reactive_conts.is_empty()
            || self.take_program_wakeups()
            || self.take_program_reinactive())
            && !self.finished
        {
            let conts = std::mem::take(&mut self.reactive_conts);
            self.late_resume_epoch += conts.len() as u64;
            let saved = std::mem::replace(&mut self.in_reactive_drain, true);
            for (pid, cont) in conts {
                if self.finished {
                    break;
                }
                self.run_scheduled_process(pid, &cont);
                if !self.is_pid_suspended(pid) {
                    self.child_finished(pid);
                }
                self.break_flag = false;
                self.continue_flag = false;
                self.return_flag = false;
            }
            self.in_reactive_drain = saved;
            guard += 1;
            if guard > 10_000 && !self.fixpoint_window_progressed(&mut guard, &mut guard_state) {
                break;
            }
        }
    }

    /// §4.4.2.6 / §4.5: a program process woken by what the Reactive region
    /// just did (`-> e` from another program process) is a Reactive event of
    /// the same region set: it runs before the Re-Inactive and Re-NBA
    /// regions and before control returns to the Active region set, not
    /// after this slot's next NBA commit. Module processes woken here are
    /// Active events: they run in the Active region, after the Reactive
    /// region set. True when a program process was queued.
    pub(super) fn take_program_wakeups(&mut self) -> bool {
        if self.event_waiters.is_empty() || self.program_pids.is_empty() {
            return false;
        }
        let mut conts = self.drain_triggered_event_waiters();
        let mut any = false;
        for (pid, cont) in conts.drain(..) {
            if self.program_pids.contains(&pid) {
                self.reactive_conts.push((pid, cont));
                any = true;
            } else {
                self.event_queue.schedule(self.time, pid, cont);
            }
        }
        self.recycle_conts(conts);
        if any {
            self.late_resume_epoch += 1;
        }
        any
    }

    /// §4.4.2.7 / §4.5 Re-Inactive region: a `#0` made by a program
    /// process parks it in the Inactive queue, but its region is
    /// Re-Inactive, which is drained (back into Reactive) before the
    /// Re-NBA region and before control returns to the Active region set.
    /// Move such continuations into the Reactive queue; true when any was
    /// moved. Left in the Inactive queue, they resumed only after this
    /// slot's NBA commit, so a program `#0` saw a program NBA made before
    /// it, and a program process waiting on that NBA (`nba <= x; @(nba)`,
    /// UVM's `uvm_wait_for_nba_region`) resumed before another program
    /// process's `#0; #0;` chain had run.
    pub(super) fn take_program_reinactive(&mut self) -> bool {
        if self.inactive_queue.is_empty() || self.program_pids.is_empty() {
            return false;
        }
        let marked: Vec<bool> = self
            .inactive_queue
            .iter()
            .map(|(pid, _)| self.program_pids.contains(pid))
            .collect();
        if !marked.contains(&true) {
            return false;
        }
        let moved = self.inactive_queue.take_marked(&marked);
        self.late_resume_epoch += moved.len() as u64;
        self.reactive_conts.extend(moved);
        true
    }

    /// Resume processes waiting on NBA-region completion (such as
    /// `uvm_wait_for_nba_region`: `nba <= next_nba; @(nba)`). Resumes in the
    /// Reactive region after all active + inactive (`#0`) deltas have settled
    /// and `apply_nba` has committed the NBA region.
    #[inline]
    pub(super) fn drain_nba_region_waiters(&mut self) {
        // Idle: the body below would return at once.
        if self.nba_region_waiters.is_empty() {
            return;
        }
        self.drain_nba_region_waiters_slow()
    }

    #[inline(never)]
    fn drain_nba_region_waiters_slow(&mut self) {
        if self.nba_region_waiters.is_empty() {
            return;
        }
        // IEEE 1800-2017 §4.4.2/§4.5: the NBA region runs only after ALL
        // active and inactive work of this time slot has settled. A `fork ...
        // join_none` child still queued at the current time (scheduled, not
        // yet started: the parent parked on `@(nba)` right after forking)
        // must get its first slice, its `#0` continuations and its own NBA
        // commits BEFORE processes parked on `uvm_wait_for_nba_region`
        // resume. Running that queued work inline here would skip the
        // Inactive region and the NBA commit, so a child that hops itself
        // would resume before its own NBA lands. Instead, leave the waiters
        // parked while same-time Active or Inactive work remains; the next
        // delta runs it, commits the NBAs, and comes back here.
        // Reference-verified shape: UVM `execute_phase` forks
        // `master_phase_process` (traverse -> phase task ->
        // `raise_objection`), then parks on `uvm_wait_for_nba_region`.
        if self.event_queue.next_time() == Some(self.time) || !self.inactive_queue.is_empty() {
            return;
        }
        let waiters = std::mem::take(&mut self.nba_region_waiters);
        self.late_resume_epoch += waiters.len() as u64;
        for (pid, cont) in waiters {
            if self.finished {
                break;
            }
            self.run_scheduled_process(pid, &cont);
            if !self.is_pid_suspended(pid) {
                self.child_finished(pid);
            }
        }
    }

    /// Check whether any process, task, or function in the design invokes
    /// `$countdrivers` or `$dumpports` so `comb_compilation` only retains driver ASTs on demand.
    pub(super) fn design_uses_countdrivers(&self) -> bool {
        fn expr_has(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::SystemCall(bx_system_call4) => {let (name, args) = (&bx_system_call4.name, &bx_system_call4.args);
                    matches!(name.as_str(), "$countdrivers" | "$dumpports")
                        || args.iter().any(expr_has)
                }
                ExprKind::Paren(inner) => { expr_has(inner) },
            ExprKind::Unary { operand: inner, .. } => { expr_has(inner) },
            ExprKind::MemberAccess(bx_member_access14) => { let inner = &bx_member_access14.expr; expr_has(inner) },
                ExprKind::Index { expr, index } => expr_has(expr) || expr_has(index),
                ExprKind::RangeSelect(bx_range_select2) => { let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right); expr_has(expr) || expr_has(left) || expr_has(right) },
                ExprKind::Binary { left, right, .. } => expr_has(left) || expr_has(right),
                ExprKind::Conditional {
                    condition,
                    then_expr,
                    else_expr,
                } => expr_has(condition) || expr_has(then_expr) || expr_has(else_expr),
                ExprKind::Concatenation(parts) => parts.iter().any(expr_has),
                ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                    expr_has(count) || exprs.iter().any(expr_has)
                }
                ExprKind::Call(bx_call3) => { let (func, args) = (&bx_call3.func, &bx_call3.args); expr_has(func) || args.iter().any(expr_has) },
                _ => false,
            }
        }
        fn stmt_has(s: &Statement) -> bool {
            match &s.kind {
                StatementKind::Expr(e) => expr_has(e),
                StatementKind::BlockingAssign { lvalue, rvalue, .. }
                | StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                    expr_has(lvalue) || expr_has(rvalue)
                }
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    stmts.iter().any(stmt_has)
                }
                StatementKind::If {
                    condition,
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    expr_has(condition)
                        || stmt_has(then_stmt)
                        || else_stmt.as_deref().is_some_and(stmt_has)
                }
                StatementKind::For {
                    condition,
                    step,
                    body,
                    ..
                } => {
                    condition.as_ref().is_some_and(expr_has)
                        || step.iter().any(expr_has)
                        || stmt_has(body)
                }
                StatementKind::While { condition, body }
                | StatementKind::DoWhile { condition, body } => {
                    expr_has(condition) || stmt_has(body)
                }
                StatementKind::Repeat { count, body } => expr_has(count) || stmt_has(body),
                StatementKind::Forever { body } | StatementKind::Foreach { body, .. } => {
                    stmt_has(body)
                }
                StatementKind::TimingControl { stmt, .. } | StatementKind::Wait { stmt, .. } => {
                    stmt_has(stmt)
                }
                StatementKind::Case { expr, items, .. } => {
                    expr_has(expr)
                        || items
                            .iter()
                            .any(|it| it.patterns.iter().any(expr_has) || stmt_has(&it.stmt))
                }
                StatementKind::Return(Some(e)) => expr_has(e),
                StatementKind::VarDecl { declarators, .. } => declarators
                    .iter()
                    .any(|d| d.init.as_deref().is_some_and(expr_has)),
                _ => false,
            }
        }
        self.module.initial_blocks.iter().any(|b| stmt_has(&b.stmt))
            || self.module.final_blocks.iter().any(|b| stmt_has(&b.stmt))
            || self.module.always_blocks.iter().any(|a| stmt_has(&a.stmt))
            || self
                .module
                .functions
                .values()
                .any(|f| f.items.iter().any(stmt_has))
            || self
                .module
                .tasks
                .values()
                .any(|t| t.items.iter().any(stmt_has))
    }

    pub(super) fn collect_wres_driver_exprs(e: &Expression, out: &mut Vec<Expression>) {
        match &e.kind {
            ExprKind::Paren(inner) => Self::collect_wres_driver_exprs(inner, out),
            ExprKind::SystemCall(bx_system_call5)
                if matches!(
                    bx_system_call5.name.as_str(),
                    "$__wres" | "$__wres_tri" | "$__wres_pull" | "$__wand" | "$__wor"
                ) =>
            {let (_name, args) = (&bx_system_call5.name, &bx_system_call5.args);
                for a in args {
                    Self::collect_wres_driver_exprs(a, out);
                }
            }
            _ => out.push(e.clone()),
        }
    }

    /// §20.14 (#1839): `$countdrivers(net [, net_is_forced [, number_of_01x_drivers
    /// [, number_of_0_drivers [, number_of_1_drivers [, number_of_x_drivers]]]]])`.
    /// Inspects the net's resolved continuous-assignment drivers (flattening
    /// `$__wres*` / `$__wand` / `$__wor` trees) and retained combinational
    /// writer counts (`comb_writer_counts`), writes any supplied output
    /// arguments, and returns 1 if more than one active 0/1/x driver exists.
    pub(super) fn eval_countdrivers(&mut self, args: &[Expression]) -> Value {
        let Some(net_arg) = args.first() else {
            return Value::zero(1);
        };
        let (base_expr, bit_idx): (&Expression, Option<i64>) = match &net_arg.kind {
            ExprKind::Index { expr, index } => {
                let iv = self.eval_expr(index);
                (expr.as_ref(), (!iv.has_xz()).then(|| iv.to_i64()).flatten())
            }
            _ => (net_arg, None),
        };
        let raw_name: Option<String> = match &base_expr.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                Some(self.resolve_hier_name(h).into_owned())
            }
            _ => self.flat_member_name(base_expr),
        };
        let Some(raw_name) = raw_name else {
            return Value::zero(1);
        };
        let top_prefix = format!("{}.", self.module.name);
        let stripped = raw_name
            .strip_prefix(&top_prefix)
            .unwrap_or(&raw_name)
            .to_string();
        let resolved_name = if self.signal_name_to_id.contains_key(stripped.as_str()) {
            stripped
        } else if let Some(scoped) = self.hint_scoped(&stripped)
            && self.signal_name_to_id.contains_key(scoped.as_str())
        {
            scoped
        } else {
            stripped
        };
        let canon_name = self
            .module
            .alias_canon
            .get(&resolved_name)
            .cloned()
            .unwrap_or_else(|| resolved_name.clone());
        let sig_id = self
            .signal_name_to_id
            .get(canon_name.as_str())
            .or_else(|| self.signal_name_to_id.get(resolved_name.as_str()))
            .copied();

        let forced = sig_id.is_some_and(|id| self.forced_signals.contains_key(&id));
        let driver_exprs: Vec<(Expression, Option<usize>)> = sig_id
            .and_then(|id| self.net_driver_exprs.get(&id))
            .map(|list| {
                list.iter()
                    .filter_map(|(d, lhs_bit, _)| match (bit_idx, lhs_bit) {
                        (Some(want), Some(lb)) => (*lb == want).then(|| (d.clone(), Some(0))),
                        (Some(want), None) => {
                            usize::try_from(want).ok().map(|b| (d.clone(), Some(b)))
                        }
                        (None, Some(_)) => Some((d.clone(), Some(0))),
                        (None, None) => Some((d.clone(), None)),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut n0: u32 = 0;
        let mut n1: u32 = 0;
        let mut nx: u32 = 0;
        let mut n01x: u32 = 0;

        if !driver_exprs.is_empty() {
            for (d, sel_bit) in driver_exprs {
                let dv = self.eval_expr(&d);
                let bpos = sel_bit.unwrap_or(0);
                let bit = if bpos < dv.width as usize {
                    dv.get_bit(bpos)
                } else {
                    LogicBit::Z
                };
                match bit {
                    LogicBit::Zero => {
                        n0 += 1;
                        n01x += 1;
                    }
                    LogicBit::One => {
                        n1 += 1;
                        n01x += 1;
                    }
                    LogicBit::X => {
                        nx += 1;
                        n01x += 1;
                    }
                    LogicBit::Z => {}
                }
            }
        } else if let Some(id) = sig_id {
            let wc = self.comb_writer_counts.get(&id).copied().unwrap_or(0);
            if wc > 0 {
                let cur = &self.signal_table[id];
                let bpos = bit_idx.and_then(|b| usize::try_from(b).ok()).unwrap_or(0);
                let bit = if bpos < cur.width as usize {
                    cur.get_bit(bpos)
                } else {
                    LogicBit::Z
                };
                match bit {
                    LogicBit::Zero => {
                        n0 += wc;
                        n01x += wc;
                    }
                    LogicBit::One => {
                        n1 += wc;
                        n01x += wc;
                    }
                    LogicBit::X => {
                        nx += wc;
                        n01x += wc;
                    }
                    LogicBit::Z => {}
                }
            }
        }

        let assign_opt = |sim: &mut Self, idx: usize, v: u32| {
            if let Some(a) = args.get(idx)
                && !matches!(a.kind, ExprKind::Empty)
            {
                sim.assign_value(a, &Value::from_u64(v as u64, 32));
            }
        };
        assign_opt(self, 1, u32::from(forced));
        assign_opt(self, 2, n01x);
        assign_opt(self, 3, n0);
        assign_opt(self, 4, n1);
        assign_opt(self, 5, nx);

        Value::from_u64(u64::from(n01x > 1), 1)
    }

    fn current_interactive_scope_rel(&self) -> String {
        if let Some(ref s) = self.interactive_scope {
            return s.clone();
        }
        self.process_scope_hint
            .get(&self.current_pid)
            .cloned()
            .unwrap_or_default()
    }

    fn resolve_scope_arg_rel(&mut self, arg: &Expression) -> Option<String> {
        let raw = match &arg.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                self.resolve_hier_name(h).into_owned()
            }
            ExprKind::StringLiteral(s) => s.clone(),
            _ => return None,
        };
        let top = &self.module.name;
        if raw == *top || raw.is_empty() {
            return Some(String::new());
        }
        let top_prefix = format!("{top}.");
        let cand = raw.strip_prefix(&top_prefix).unwrap_or(&raw);
        if self.module.instances.iter().any(|i| i.path == cand) {
            return Some(cand.to_string());
        }
        let cur = self.current_interactive_scope_rel();
        if !cur.is_empty() {
            let nested = format!("{cur}.{cand}");
            if self.module.instances.iter().any(|i| i.path == nested) {
                return Some(nested);
            }
        }
        None
    }

    fn full_scope_display(&self, rel: &str) -> String {
        if rel.is_empty() {
            self.module.name.clone()
        } else {
            format!("{}.{}", self.module.name, rel)
        }
    }

    /// §21.2 / IEEE 1364 §17.5 (#1839): `$scope(hierarchical_name)` sets the
    /// current interactive scope for `$showscopes`, `$showvars`, and `$list`.
    fn exec_scope_task(&mut self, args: &[Expression]) {
        if let Some(arg) = args.first()
            && let Some(rel) = self.resolve_scope_arg_rel(arg)
        {
            self.interactive_scope = Some(rel);
        }
    }

    /// §21.2.3 (#1839): `$showscopes` / `$showscopes(n)` lists child scopes
    /// (or all descendant scopes when `n != 0`) below the current scope.
    fn exec_showscopes_task(&mut self, args: &[Expression]) {
        let recursive = args
            .first()
            .map(|a| self.eval_expr(a).to_i64().unwrap_or(0) != 0)
            .unwrap_or(false);
        let cur_rel = self.current_interactive_scope_rel();
        let cur_full = self.full_scope_display(&cur_rel);
        let mut lines: Vec<(String, String)> = Vec::new();
        if recursive {
            let cur_def = if cur_rel.is_empty() {
                self.module.name.clone()
            } else {
                self.module
                    .instances
                    .iter()
                    .find(|i| i.path == cur_rel)
                    .map(|i| i.def_name.to_string())
                    .unwrap_or_else(|| self.module.name.clone())
            };
            lines.push((cur_full.clone(), format!("module {} {}", cur_def, cur_full)));
        }
        let prefix = if cur_rel.is_empty() {
            String::new()
        } else {
            format!("{cur_rel}.")
        };
        for inst in &self.module.instances {
            let matches = if recursive {
                cur_rel.is_empty() || inst.path.starts_with(&prefix)
            } else {
                inst.parent == cur_rel
            };
            if matches {
                let full = self.full_scope_display(&inst.path);
                lines.push((
                    full.clone(),
                    format!("module {} {}", inst.def_name, full),
                ));
            }
        }
        lines.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, line) in lines {
            self.record_output(line.clone());
            self.stdout_writeln(&line);
        }
    }

    fn dump_scope_vars(&mut self, scope_rel: &str) {
        let prefix = if scope_rel.is_empty() {
            String::new()
        } else {
            format!("{scope_rel}.")
        };
        let mut rows: Vec<(String, String)> = Vec::new();
        let n = self.signal_table.len();
        for id in 0..n {
            let nm = self.name_for_id(id);
            // Nor the nets elaboration adds to carry delays (`<net>$drv<k>`,
            // `<net>$netdrv`), which are not design objects either.
            if nm.starts_with("__")
                || nm.contains(".__")
                || xezim_core::elaborate::is_delay_stage_net(nm)
            {
                continue;
            }
            let local_tail = if prefix.is_empty() {
                if nm.contains('.') {
                    continue;
                }
                nm
            } else {
                let Some(rest) = nm.strip_prefix(&prefix) else {
                    continue;
                };
                if rest.contains('.') {
                    continue;
                }
                rest
            };
            let kind = if self.module.nets.contains(nm) {
                "wire"
            } else {
                "reg"
            };
            let val = &self.signal_table[id];
            let w = val.width;
            let full = self.full_scope_display(nm);
            let vstr = if val.is_real {
                format!("{}", val.to_f64())
            } else if w <= 1 {
                val.to_bin_string()
            } else {
                format!("{}'b{}", w, val.to_bin_string())
            };
            let line = if w > 1 {
                format!("{} ({} [{}:0]) = {}", full, kind, w - 1, vstr)
            } else {
                format!("{} ({}) = {}", full, kind, vstr)
            };
            rows.push((local_tail.to_string(), line));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, line) in rows {
            self.record_output(line.clone());
            self.stdout_writeln(&line);
        }
    }

    /// §21.2.1 (#1839): `$showvars` / `$showvars(list_of_variables_or_scopes)`
    /// prints the current value of every signal in the current scope, or of
    /// each specified variable or scope subtree.
    fn exec_showvars_task(&mut self, args: &[Expression]) {
        if args.is_empty() {
            let scope_rel = self.current_interactive_scope_rel();
            self.dump_scope_vars(&scope_rel);
            return;
        }
        for arg in args {
            if let Some(rel) = self.resolve_scope_arg_rel(arg) {
                self.dump_scope_vars(&rel);
                continue;
            }
            let name = match &arg.kind {
                ExprKind::Ident(h) => self.resolve_hier_name(h).into_owned(),
                _ => self.flat_member_name(arg).unwrap_or_default(),
            };
            let val = self.eval_expr(arg);
            let kind = if self.module.nets.contains(name.as_str()) {
                "wire"
            } else {
                "reg"
            };
            let w = val.width;
            let vstr = if val.is_real {
                format!("{}", val.to_f64())
            } else if w <= 1 {
                val.to_bin_string()
            } else {
                format!("{}'b{}", w, val.to_bin_string())
            };
            let full = self.full_scope_display(
                name.strip_prefix(&format!("{}.", self.module.name))
                    .unwrap_or(&name),
            );
            let line = if w > 1 {
                format!("{} ({} [{}:0]) = {}", full, kind, w - 1, vstr)
            } else {
                format!("{} ({}) = {}", full, kind, vstr)
            };
            self.record_output(line.clone());
            self.stdout_writeln(&line);
        }
    }

    /// IEEE 1364 §17.5 (#1839): `$list` / `$list(scope)` prints the module
    /// definition and scope summary for the current or named scope.
    fn exec_list_task(&mut self, args: &[Expression]) {
        let rel = args
            .first()
            .and_then(|a| self.resolve_scope_arg_rel(a))
            .unwrap_or_else(|| self.current_interactive_scope_rel());
        let full = self.full_scope_display(&rel);
        let def = if rel.is_empty() {
            self.module.name.clone()
        } else {
            self.module
                .instances
                .iter()
                .find(|i| i.path == rel)
                .map(|i| i.def_name.to_string())
                .unwrap_or_else(|| self.module.name.clone())
        };
        let line = format!("module {} ({})", def, full);
        self.record_output(line.clone());
        self.stdout_writeln(&line);
    }
}
