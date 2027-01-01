//! Simulator compilation.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    fn has_structural_startup_event(
        &self,
        event: &EventControl,
        scope: Option<&str>,
        structural_outputs: &[bool],
    ) -> bool {
        let saved = self.name_resolve_hint.replace(scope.map(str::to_owned));
        let structural = !self.is_clocking_event(event)
            && self.resolve_sens_ids(&self.event_to_sens(event)).iter().any(|term| {
                !term.cell && (term.alias_t0 != 0
                    || structural_outputs.get(term.signal_id).copied().unwrap_or(false))
            });
        self.name_resolve_hint.replace(saved);
        structural
    }

    fn prearm_initial_structural_event_waits(&mut self, structural_outputs: &[bool]) {
        let eligible = |stmt: &Statement| {
            Self::plain_structural_event_head(stmt).is_some() && !Self::stmt_has_static_decl(stmt)
        };
        let mut initial = std::mem::take(&mut self.module.initial_blocks);
        let mut pending = std::mem::take(&mut self.module.pending_initial);
        let should_prearm = |ib: &xezim_core::elaborate::InitialBlock| {
            !Self::stmt_has_static_decl(&ib.stmt)
                && Self::plain_structural_event_head(&ib.stmt).is_some_and(|event| {
                    self.has_structural_startup_event(event, Some(&ib.scope), structural_outputs)
                })
        };
        let mut listeners: Vec<_> = initial.extract_if(.., |ib| should_prearm(ib)).collect();
        pending.retain(|pending| {
            if !eligible(&pending.source) {
                return true;
            }
            let ib = pending.clone().materialize();
            if should_prearm(&ib) {
                listeners.push(ib);
                false
            } else {
                true
            }
        });
        self.module.initial_blocks = initial;
        self.module.pending_initial = pending;

        for ib in listeners {
            let ib = self.cov_initial(ib);
            let pid = self.next_pid;
            self.next_pid += 1;
            self.process_origin.insert(pid, (ib.stmt.span, "initial block"));
            if !ib.scope.is_empty() {
                self.process_scope_hint.insert(pid, ib.scope);
            }
            self.run_scheduled_process(pid, &vec![ib.stmt].into());
        }
    }

    /// Allocate the SoA plane mirror of `signal_table` (`signal_inline_bits`,
    /// read by native code) from the table as it stands, with the SoA read
    /// eligibility and the native NBA side queue. Never resized afterwards:
    /// native code bakes its address.
    pub(super) fn alloc_inline_mirror(&mut self) {
        let n = self.signal_table.len();
        self.signal_inline_bits = Vec::with_capacity(n);
        for v in &self.signal_table {
            let (val_bits, xz_bits) = v.raw_bits();
            self.signal_inline_bits.push([val_bits, xz_bits]);
        }
        // SoA read eligibility: inline-width, non-real, non-string
        // signals may be read back from `signal_inline_bits` (their
        // declared width/signedness reconstructs the Value exactly).
        self.soa_read_ok = (0..n)
            .map(|i| {
                // width 0 = untracked class-handle placeholder — excluded.
                (1..=64).contains(&self.signal_widths[i])
                    && !self.signal_real[i]
                    && !self.signal_is_string.get(i).copied().unwrap_or(false)
            })
            .collect();
        // JIT Stage 4 Tier C Path C1: allocate the side queue
        // alongside signal_inline_bits since both are gated by
        // the same env var.  1M entries × 16 bytes = 16 MB.
        // NEVER resize after this point — the JIT will bake a
        // pointer that must remain valid.
        const JIT_NBA_SIDE_QUEUE_CAP: usize = 1024 * 1024;
        self.jit_nba_side_queue = Vec::with_capacity(JIT_NBA_SIDE_QUEUE_CAP);
        // Fill to capacity with sentinel entries so `Vec::as_ptr`
        // returns a valid pointer into a fully-initialized buffer.
        self.jit_nba_side_queue.resize(
            JIT_NBA_SIDE_QUEUE_CAP,
            JitNbaSideEntry {
                signal_id: 0,
                _pad: 0,
                val_bits: 0,
            },
        );
        self.jit_nba_side_len = 0;
    }

    pub fn compile(&mut self) {
        if self.compiled {
            return;
        }
        self.report_elab_system_tasks();
        if !self.compile_errors.is_empty() {
            return;
        }
        let _oom_scope = xezim_core::oom_trace::scope("compile bytecode", "", &self.module.name, "");
        self.checkpoint_muted = super::checkpoint::restore_pending();
        self.register_assertion_coverage();
        self.instrument_code_coverage();
        let trace_compile_phases = std::env::var_os("XEZIM_COMPILE_PHASES").is_some();
        let mut compile_phase_start = std::time::Instant::now();
        let mark_compile_phase = |label: &str, start: &mut std::time::Instant| {
            crate::rss_trace(label);
            if trace_compile_phases {
                eprintln!(
                    "[COMPILE-PHASE] {}: {:.1}ms",
                    label,
                    start.elapsed().as_secs_f64() * 1000.0
                );
            }
            *start = std::time::Instant::now();
        };
        // §13.4.1: a function's return variable is named after the function
        // and, for a packed-struct return type, has member layout — but it is
        // not a signal, so nothing registers one. Without it `mk.a = …;`
        // inside the body has no store path and the whole call stays on the
        // AST interpreter (measured 11x slower than the same function written
        // `return '{…}`). Register it once under a key that cannot collide
        // with a signal name.
        {
            let ret_layouts: Vec<(String, Vec<(String, u32, u32)>)> = self
                .module
                .functions
                .iter()
                .filter_map(|(name, fd)| {
                    let fields = super::elaborate::packed_struct_field_layout(
                        &fd.return_type,
                        &self.module.parameters,
                        &self.module.typedefs,
                        &self.module.typedef_types,
                    )?;
                    if fields.is_empty() {
                        return None;
                    }
                    let leaf = name.rsplit('.').next().unwrap_or(name).to_string();
                    Some((format!("fn ret:{}", leaf), fields))
                })
                .collect();
            for (k, v) in ret_layouts {
                class_metadata!(self.module.packed_struct_fields, insert_if_absent(k, || v));
            }
        }
        self.sanitize_class_hierarchy();
        // Answers memoized before the hierarchy was final do not hold.
        self.class_has_method_memo.borrow_mut().clear();
        self.is_static_method_memo.borrow_mut().clear();
        self.nonvirtual_target_cache.borrow_mut().clear();
        self.method_def_cache.borrow_mut().clear();
        self.class_is_a_cache.borrow_mut().clear();
        self.init_two_state_struct_members();
        self.init_static_struct_holders();
        self.has_static_class_arrays =
            (self.module.classes.values()).any(|cd| !cd.static_fixed_arrays.is_empty());
        self.static_vif_array_names = self.static_vif_array_name_set();
        self.may_bind_static_vif =
            !self.vif_capable_static_set().is_empty() || !self.static_vif_array_names.is_empty();
        // LRM §14.3 — populate clocking-block metadata: per-cb clock
        // signal + per-signal direction. `tick_clocking_blocks`
        // consumes this to maintain `clocking_snapshots`.
        let mut bound_mirrors: Vec<(String, Expression)> = Vec::new();
        let mut two_state_mirrors: Vec<String> = Vec::new();
        let mut element_mirrors: Vec<(String, u32)> = Vec::new();
        for (cb_name, cd) in self.module.clocking_blocks.iter() {
            // §14.3/§23.6: the clocking event may name its clock
            // hierarchically (`@(posedge top.clk)` in a nested program, or
            // `top.u.clk` from a sibling). The flattened signal table keys
            // the root scope's signals bare and instance signals by path
            // below the root, so a name that is not itself a signal
            // resolves by dropping leading scope segments until one is.
            let clk = cd.clock_signal.as_ref().map(|i| {
                let mut name = i.name.as_str();
                while !self.signal_name_to_id.contains_key(name) {
                    match name.split_once('.') {
                        Some((_, rest)) => name = rest,
                        None => break,
                    }
                }
                name.to_string()
            });
            let edge = match cd.clock_edge {
                Some(crate::ast::stmt::Edge::Negedge) => EdgeKind::Negedge,
                Some(crate::ast::stmt::Edge::Edge) => EdgeKind::LsbEdge,
                Some(crate::ast::stmt::Edge::Posedge) => EdgeKind::Posedge,
                None => EdgeKind::AnyEdge,
            };
            if let Some(clk) = clk {
                // §14.3 renaming: the meta/snapshot key on the RESOLVED NET;
                // `alias_map` translates the clocking-visible name to it.
                let mut alias_map: HashMap<String, String> = HashMap::default();
                let mut bound_sels: HashMap<String, Expression> = HashMap::default();
                let mut inouts: HashSet<String> = HashSet::default();
                let mut sigs: Vec<(String, bool)> = cd
                    .signals
                    .iter()
                    .map(|s| {
                        let is_input = matches!(
                            s.direction,
                            crate::ast::types::PortDirection::Input
                                | crate::ast::types::PortDirection::Inout
                        );
                        // §14.5: a clockvar may be bound to a select or a member
                        // of a signal (`input a = bus[3:0];`, `output b =
                        // s.m[1];`). The base net is the sampled/driven net;
                        // the select is kept.
                        let net = match s.bound_to.as_ref() {
                            Some(e) if let Some((net, select)) = self.bound_net(e) => {
                                alias_map.insert(s.name.name.clone(), net.clone());
                                if let Some(select) = select {
                                    bound_sels.insert(s.name.name.clone(), select);
                                }
                                net
                            }
                            // An unpacked array has no signal of its name.
                            Some(e)
                                if let Some(net) = Self::flatten_member_path(e)
                                    .filter(|segs| !segs.is_empty())
                                    .map(|segs| segs.join(".")) =>
                            {
                                alias_map.insert(s.name.name.clone(), net.clone());
                                net
                            }
                            _ => s.name.name.clone(),
                        };
                        if matches!(s.direction, crate::ast::types::PortDirection::Inout) {
                            inouts.insert(net.clone());
                        }
                        (net, is_input)
                    })
                    .collect();
                let mut vis: Vec<String> = cd.signals.iter().map(|s| s.name.name.clone()).collect();
                // §14.5: an input bound to an expression (`input sum = a + 1;`,
                // `input i = {op, ra, rb[3:1]};`) samples the value the
                // expression has from its operands' samples. Each operand net
                // is sampled as a hidden clocking input; the clockvar itself
                // samples nothing by name, so a same-named variable outside
                // the block is not read instead.
                let mut bound_exprs: HashMap<String, ClockingBoundExpr> = HashMap::default();
                for (i, s) in cd.signals.iter().enumerate() {
                    let Some(e) = s.bound_to.as_ref() else {
                        continue;
                    };
                    if !sigs[i].1
                        || Self::flatten_member_path(e).is_some()
                        || self.bound_net(e).is_some()
                    {
                        continue;
                    }
                    let mut nets = Vec::new();
                    Self::clocking_expr_operands(e, &self.signal_name_to_id, &mut nets);
                    let ops: Vec<(String, String)> = nets
                        .into_iter()
                        .enumerate()
                        .map(|(k, net)| {
                            (net, format!("{}{}.{}", CB_OPERAND_PREFIX, s.name.name, k))
                        })
                        .collect();
                    sigs[i].0 = format!("{}{}", CB_OPERAND_PREFIX, s.name.name);
                    for (net, hidden) in &ops {
                        sigs.push((net.clone(), true));
                        vis.push(hidden.clone());
                    }
                    bound_exprs.insert(s.name.name.clone(), (e.clone(), ops));
                }
                for (s, (net, is_input)) in cd.signals.iter().zip(&sigs) {
                    if !*is_input {
                        continue;
                    }
                    let elems = self.clocking_array_elems(net);
                    if elems.is_some() {
                        let vis = s.name.name.as_str();
                        self.clocking_array_leaves
                            .insert(vis.rsplit('.').next().unwrap_or(vis).to_string());
                    }
                    for (select, net) in
                        elems.unwrap_or_else(|| vec![(String::new(), net.clone())])
                    {
                        let Some(&id) = self.signal_name_to_id.get(net.as_str()) else {
                            continue;
                        };
                        let mirror =
                            format!("{}{}.{}{}", CB_SAMPLE_PREFIX, cb_name, s.name.name, select);
                        if !select.is_empty() {
                            element_mirrors.push((mirror.clone(), self.signal_widths[id]));
                        }
                        if self.signal_two_state.get(id).copied().unwrap_or(false) {
                            two_state_mirrors.push(mirror);
                        }
                    }
                }
                for (name, (e, _)) in &bound_exprs {
                    bound_mirrors.push((
                        format!("{}{}.{}", CB_SAMPLE_PREFIX, cb_name, name),
                        e.clone(),
                    ));
                }
                if !bound_exprs.is_empty() {
                    if cd.is_default {
                        self.clocking_sig_bound_expr
                            .insert("__xz_default_clocking".to_string(), bound_exprs.clone());
                    }
                    self.clocking_sig_bound_expr
                        .insert(cb_name.clone(), bound_exprs);
                }
                self.clocking_vis.insert(cb_name.clone(), vis);
                if !inouts.is_empty() {
                    if cd.is_default {
                        self.clocking_inouts
                            .insert("__xz_default_clocking".to_string(), inouts.clone());
                    }
                    self.clocking_inouts.insert(cb_name.clone(), inouts);
                }
                if !alias_map.is_empty() {
                    if cd.is_default {
                        self.clocking_sig_alias
                            .insert("__xz_default_clocking".to_string(), alias_map.clone());
                    }
                    self.clocking_sig_alias.insert(cb_name.clone(), alias_map);
                }
                if !bound_sels.is_empty() {
                    if cd.is_default {
                        self.clocking_sig_bound_sel
                            .insert("__xz_default_clocking".to_string(), bound_sels.clone());
                    }
                    self.clocking_sig_bound_sel
                        .insert(cb_name.clone(), bound_sels);
                }
                // §14.16: a clocking OUTPUT creates a driver on the net it
                // is bound to. Where that net has another driver, the clockvar
                // drives a stage of its own and the stage joins the net's
                // other drivers in the resolution fold.
                for ((cb, net), stage) in self.module.clocking_output_stages.iter() {
                    if cb == cb_name {
                        self.clocking_output_stages
                            .insert((cb_name.clone(), net.clone()), stage.clone());
                    }
                }
                // §14.11: alias the parser's reserved `##N` marker to the
                // `default clocking` block, so the desugared
                // `repeat (N) @(__xz_default_clocking)` resolves through the
                // same clocking_meta lookup as a named `@(cb)`.
                if cd.is_default {
                    if let Some((scope, _)) = cb_name.rsplit_once('.') {
                        for suffix in ["__xz_default_clocking", "__xz_default_clocking0"] {
                            let key = format!("{scope}.{suffix}");
                            self.clocking_meta.insert(key.clone(), (clk.clone(), sigs.clone()));
                            self.clocking_edge.insert(key, edge);
                        }
                    }
                    self.clocking_meta.insert(
                        "__xz_default_clocking".to_string(),
                        (clk.clone(), sigs.clone()),
                    );
                    self.clocking_edge
                        .insert("__xz_default_clocking".to_string(), edge);
                    // `##0` sync marker resolves through the same lookups.
                    self.clocking_meta.insert(
                        "__xz_default_clocking0".to_string(),
                        (clk.clone(), sigs.clone()),
                    );
                    self.clocking_edge
                        .insert("__xz_default_clocking0".to_string(), edge);
                    self.default_clocking_cb = Some(cb_name.clone());
                }
                // §14.3 `clocking_skew ::= edge_identifier [delay_control]`
                // on outputs. A per-signal skew replaces the block default,
                // edge included.
                let skew_edge = |e: crate::ast::stmt::Edge| match e {
                    crate::ast::stmt::Edge::Posedge => EdgeKind::Posedge,
                    crate::ast::stmt::Edge::Negedge => EdgeKind::Negedge,
                    crate::ast::stmt::Edge::Edge => EdgeKind::LsbEdge,
                };
                if let Some(e) = cd.default_output_edge {
                    if cd.is_default {
                        self.clocking_out_edge
                            .insert("__xz_default_clocking".to_string(), skew_edge(e));
                    }
                    self.clocking_out_edge.insert(cb_name.clone(), skew_edge(e));
                }
                let sig_edges: HashMap<String, Option<EdgeKind>> = cd
                    .signals
                    .iter()
                    .filter(|s| {
                        !matches!(
                            s.direction,
                            crate::ast::types::PortDirection::Input
                                | crate::ast::types::PortDirection::Inout
                        )
                    })
                    .filter(|s| s.skew.is_some() || s.skew_edge.is_some())
                    .map(|s| {
                        let clockvar = Self::clockvar_key(&s.name.name).to_string();
                        (clockvar, s.skew_edge.map(skew_edge))
                    })
                    .collect();
                if !sig_edges.is_empty() {
                    self.clocking_sig_out_edge.insert(cb_name.clone(), sig_edges);
                }
                self.clocking_in_indexed_scope |= cb_name.contains('[');
                self.clocking_meta.insert(cb_name.clone(), (clk, sigs));
                self.clocking_edge.insert(cb_name.clone(), edge);
                self.clocking_prev_clock.insert(cb_name.clone(), 2);
                self.clocking_snapshots
                    .insert(cb_name.clone(), HashMap::default());
            }
        }
        // §14.3, §14.13: a clocking event on another block's input
        // (`clocking c2 @(posedge c1.a);`), and an input bound to one, follow
        // that input's sample. Each key is looked up from the scope that
        // declares the block.
        let mut sampled_nets: Vec<(String, String, String)> = Vec::new();
        for (cb, (clk, sigs)) in &self.clocking_meta {
            let named = match &self.default_clocking_cb {
                Some(n) if cb.starts_with("__xz_default_clocking") => n.as_str(),
                _ => cb.as_str(),
            };
            let scope = named.rsplit_once('.').map(|(s, _)| s);
            for net in sigs.iter().filter(|s| s.1).map(|s| &s.0).chain([clk]) {
                if let Some(mirror) = self.clocking_net_sample(net, scope) {
                    sampled_nets.push((cb.clone(), net.clone(), mirror));
                }
            }
        }
        for (cb, net, mirror) in sampled_nets {
            let Some((clk, sigs)) = self.clocking_meta.get_mut(&cb) else {
                continue;
            };
            if *clk == net {
                clk.clone_from(&mirror);
            }
            for (n, _) in sigs.iter_mut().filter(|(n, _)| *n == net) {
                n.clone_from(&mirror);
            }
            if let Some(aliases) = self.clocking_sig_alias.get_mut(&cb) {
                for n in aliases.values_mut().filter(|n| **n == net) {
                    n.clone_from(&mirror);
                }
            }
        }
        // §14.3: an array's elements get their cells after the mirrors, whose
        // widths follow here.
        for (hidden, w) in element_mirrors {
            if let Some(&id) = self.signal_name_to_id.get(hidden.as_str())
                && self.signal_widths[id] != w
            {
                self.signal_widths[id] = w;
                self.signal_table[id] = Value::new(w);
            }
        }
        // §14.5: the `@(cb.sum)` mirror of an expression-bound input takes
        // the expression's width.
        for (hidden, e) in bound_mirrors {
            let Some(&id) = self.signal_name_to_id.get(hidden.as_str()) else {
                continue;
            };
            let w = self.lrm_self_width(&e).unwrap_or(1).max(1);
            if self.signal_widths[id] != w {
                self.signal_widths[id] = w;
                self.signal_table[id] = Value::new(w);
            }
        }
        // §6.4, §6.11.2: a clockvar of a two-state type starts at 0, so a first
        // sample of 0 is no event for `@(negedge cb.rst_n)`.
        for hidden in two_state_mirrors {
            if let Some(&id) = self.signal_name_to_id.get(hidden.as_str()) {
                self.signal_table[id] = Value::zero(self.signal_widths[id]);
            }
        }
        // §14.4 output skews: evaluate the per-cb default and per-signal
        // output-skew expressions to ticks. Collected first (clones) because
        // eval_delay_ticks needs &mut self.
        let skew_specs: Vec<(
            String,
            bool,
            Option<Expression>,
            Vec<(String, Expression)>,
            Option<Expression>,
            Vec<(String, Expression)>,
        )> = self
            .module
            .clocking_blocks
            .iter()
            .map(|(n, cd)| {
                let out_per_sig: Vec<(String, Expression)> = cd
                    .signals
                    .iter()
                    .filter(|s| {
                        !matches!(
                            s.direction,
                            crate::ast::types::PortDirection::Input
                                | crate::ast::types::PortDirection::Inout
                        )
                    })
                    .filter_map(|s| s.skew.clone().map(|e| (s.name.name.clone(), e)))
                    .collect();
                let in_per_sig: Vec<(String, Expression)> = cd
                    .signals
                    .iter()
                    .filter(|s| {
                        matches!(
                            s.direction,
                            crate::ast::types::PortDirection::Input
                                | crate::ast::types::PortDirection::Inout
                        )
                    })
                    .filter_map(|s| s.skew.clone().map(|e| (s.name.name.clone(), e)))
                    .collect();
                (
                    n.clone(),
                    cd.is_default,
                    cd.default_output_skew.as_deref().cloned(),
                    out_per_sig,
                    cd.default_input_skew.as_deref().cloned(),
                    in_per_sig,
                )
            })
            .collect();
        let skew_ticks = |slf: &mut Self, cb: &str, e: &Expression| -> u64 {
            if let ExprKind::Ident(h) = &e.kind
                && h.path.len() == 1
                && h.path[0].name.name == crate::ast::decl::CLOCKING_ONE_STEP
            {
                return CB_SKEW_1STEP;
            }
            // A `#1ns` skew is an ABSOLUTE time literal (stored in seconds);
            // convert against the global tick directly — eval_delay_ticks'
            // module-timescale context isn't established at compile time.
            // §3.14.1: by an exact power of ten (`secs / 1e-15` is not).
            if let ExprKind::Number(__n) = &e.kind
                && let crate::ast::expr::NumberLiteral::Time(secs) = &**__n
            {
                let ticks = super::elaborate::scale_pow10(*secs, -Self::secs_to_exp(slf.tick_s));
                return super::elaborate::round_time_units(ticks) as u64;
            }
            // §14.4: a plain number is in the time unit of the module or
            // interface declaring the block (unlike statement delays, the
            // elaborator does not pre-scale clocking skews).
            let scope = match cb.rsplit_once('.') {
                Some((inst, _)) => inst.to_string(),
                None => slf.module.name.clone(),
            };
            let saved = slf.timescale_scope_override.replace(scope);
            let (unit_exp, _) = slf.current_timescale_exp();
            slf.timescale_scope_override = saved;
            let v = slf.eval_expr(e);
            let f = if v.is_real {
                v.to_f64()
            } else {
                v.to_u64().unwrap_or(0) as f64
            };
            let scale = 10f64.powi(unit_exp - Self::secs_to_exp(slf.tick_s));
            (f * scale).round().max(0.0) as u64
        };
        for (cb, is_default, out_dskew, out_per_sig, in_dskew, in_per_sig) in skew_specs {
            // Process output skew. An output `#1step` skew drives one tick
            // (the global time precision) after the clocking event, as the
            // reference simulator does.
            let out_ticks = |t: u64| if t == CB_SKEW_1STEP { 1 } else { t };
            if let Some(e) = out_dskew {
                let t = out_ticks(skew_ticks(self, &cb, &e));
                if t > 0 {
                    self.clocking_out_skew.insert(cb.clone(), t);
                    if is_default {
                        self.clocking_out_skew
                            .insert("__xz_default_clocking".to_string(), t);
                    }
                }
            }
            let mut out_m: HashMap<String, u64> = HashMap::default();
            for (net, e) in out_per_sig {
                let t = out_ticks(skew_ticks(self, &cb, &e));
                out_m.insert(Self::clockvar_key(&net).to_string(), t);
            }
            if !out_m.is_empty() {
                self.clocking_sig_out_skew.insert(cb.clone(), out_m);
            }
            // Process input skew (§14.4): absent and `#1step` sample in the
            // Preponed region; an explicit `#0` samples in the Observed
            // region, so it is recorded too.
            if let Some(e) = in_dskew {
                let t = skew_ticks(self, &cb, &e);
                if t != CB_SKEW_1STEP {
                    self.clocking_in_skew.insert(cb.clone(), t);
                    if is_default {
                        self.clocking_in_skew
                            .insert("__xz_default_clocking".to_string(), t);
                    }
                }
            }
            let mut in_m: HashMap<String, u64> = HashMap::default();
            for (net, e) in in_per_sig {
                let t = skew_ticks(self, &cb, &e);
                in_m.insert(net, t);
            }
            // §14.5: the operands of an expression-bound input take its skew.
            if let Some(exprs) = self.clocking_sig_bound_expr.get(&cb) {
                for (name, (_, ops)) in exprs {
                    if let Some(&t) = in_m.get(name) {
                        for (_, hidden) in ops {
                            in_m.insert(hidden.clone(), t);
                        }
                    }
                }
            }
            if !in_m.is_empty() {
                self.clocking_sig_in_skew.insert(cb, in_m);
            }
        }
        // §14.4 `input #N`: track the history of every net some clocking
        // input samples with an explicit positive skew.
        let mut hist: Vec<(String, u64)> = Vec::new();
        for (cb, (_, sigs)) in self.clocking_meta.iter() {
            let dskew = self
                .clocking_in_skew
                .get(cb)
                .copied()
                .unwrap_or(CB_SKEW_1STEP);
            let vis = self.clocking_vis.get(cb);
            for (i, (net, is_input)) in sigs.iter().enumerate() {
                if !*is_input {
                    continue;
                }
                let v = vis.and_then(|l| l.get(i)).unwrap_or(net);
                let skew = self
                    .clocking_sig_in_skew
                    .get(cb)
                    .and_then(|m| m.get(v))
                    .copied()
                    .unwrap_or(dskew);
                if skew != 0 && skew != CB_SKEW_1STEP {
                    if let Some(elems) = [net.as_str(), v.as_str()]
                        .into_iter()
                        .find_map(|a| self.clocking_array_elems(a))
                    {
                        hist.extend(elems.into_iter().map(|(_, e)| (e, skew)));
                    } else {
                        hist.push((net.clone(), skew));
                    }
                }
            }
        }
        for (net, skew) in hist {
            let h = self.clocking_hist.entry(net).or_default();
            h.span = h.span.max(skew);
        }
        // Friendly fallback: `##N` with a single clocking block and no
        // explicit `default` — unambiguous, so use it (strict LRM would
        // demand the default declaration).
        if !self.clocking_meta.contains_key("__xz_default_clocking")
            && self.clocking_meta.len() == 1
        {
            self.default_clocking_cb = self.clocking_meta.keys().next().cloned();
            if let Some(v) = self.clocking_meta.values().next().cloned() {
                self.clocking_meta
                    .insert("__xz_default_clocking".to_string(), v.clone());
                self.clocking_meta
                    .insert("__xz_default_clocking0".to_string(), v);
            }
            if let Some((k, e)) = self
                .clocking_edge
                .iter()
                .next()
                .map(|(k, e)| (k.clone(), *e))
            {
                let _ = k;
                self.clocking_edge
                    .insert("__xz_default_clocking".to_string(), e);
                self.clocking_edge
                    .insert("__xz_default_clocking0".to_string(), e);
            }
        }
        // Seed the runtime string_signals set from the elab-time map so that
        // `expr_is_string_valued` recognises module-level `string` signals
        // BEFORE any procedural VarDecl has run (those add their own names
        // dynamically). Without this, `{a, b}` with `string a, b;` falls
        // into the bit-concat path and truncates to one operand's 1024-bit
        // width. LRM §6.16 / §11.4.12.
        for name in self.module.string_signals.iter() {
            class_metadata!(self.string_signals, insert(name.clone()));
        }

        // Register static member collections (`static T m[$]`, `static T
        // m[KEY]`) as a single shared global store under their bare name, so
        // queue/assoc ops and `inside {m}` resolve. riscv-dv's instruction
        // tables (instr_names, instr_template, ...) live here.
        // The `associative_arrays` bool is ``is the key `string`'' — seed it
        // from each declaring class's `static_assoc_key_types` so a
        // `static T map[string]` gets string storage (hashing the bare name
        // as NUMERIC would corrupt foreach()/first()/next()).
        // A static-collection bare name declared by TWO SIBLING classes must
        // be stored per DECLARING class (§8.9) — compute that set up front.
        // A static-collection name needs per-DECLARING-class storage whenever
        // two or more classes declare it (§8.9 each gets its own cell). This
        // covers sibling collisions (the four `uvm_cmdline_*` classes each
        // declaring `static … settings[$]`) AND a derived class that
        // REDECLARES a base's static collection (`d` extends `b`, both declare
        // `static m_q[$]` → `d::m_q` and `b::m_q` are separate). Inherited-ONLY
        // access (a single declarer further up the chain) is not a collision
        // and keeps the bare, shared store the runtime relies on.
        // `module.classes` is fully populated here.
        let outer_names = self.names_declared_outside_classes();
        let mut colliding_names: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let name_counts: std::collections::HashMap<String, Vec<String>> = self
            .module
            .classes
            .values()
            .fold(std::collections::HashMap::new(), |mut acc, cd| {
                let mut seen: Vec<&str> = Vec::new();
                for (nm, _, _) in cd.static_collections.iter() {
                    if !seen.contains(&nm.as_str()) {
                        acc.entry(nm.clone()).or_default().push(cd.name.clone());
                        seen.push(nm.as_str());
                    }
                }
                acc
            });
        // §8.9, §8.10: an object's own collection of the same name, in a class
        // that does not declare the static one: its methods name theirs.
        let object_colls: HashSet<&str> = self
            .module
            .classes
            .values()
            .flat_map(|cd| {
                cd.assoc_properties
                    .keys()
                    .chain(cd.queue_properties.keys())
                    .chain(cd.array_properties.keys())
                    .chain(cd.array_nd_properties.keys())
                    .filter(|nm| !cd.static_properties.contains(*nm))
            })
            .map(String::as_str)
            .collect();
        for (nm, classes) in &name_counts {
            // A single class may be materialised under several keys in
            // `module.classes` (parameterized specializations that collapse
            // to the same name); count DISTINCT class names so we detect true
            // cross-class collisions / redeclarations, not the same class
            // twice. The only names left are genuinely declared by 2+ classes.
            let mut uniq: Vec<&String> = classes.iter().collect();
            uniq.sort();
            uniq.dedup();
            // A variable declared outside every class owns the bare name.
            if uniq.len() >= 2 || outer_names.contains(nm) || object_colls.contains(nm.as_str()) {
                colliding_names.insert(nm.to_string());
            }
        }
        let mut clashing: HashSet<String> = colliding_names.iter().cloned().collect();
        for cd in self.module.classes.values() {
            for nm in cd
                .assoc_properties
                .keys()
                .chain(cd.queue_properties.keys())
                .chain(cd.array_properties.keys())
                .chain(cd.array_nd_properties.keys())
                .chain(cd.properties.keys())
            {
                if !clashing.contains(nm) && outer_names.contains(nm) {
                    clashing.insert(nm.clone());
                }
            }
        }
        for nm in &clashing {
            self.pkg_ambiguous_filter |= super::write_tracking::shape_bits(nm);
        }
        self.clashing_class_colls = clashing;
        self.colliding_static_colls = colliding_names.iter().cloned().collect();
        self.colliding_static_colls_ready = true;
        let mut static_cols = Vec::new();
        for cd in self.module.classes.values() {
            for (name, is_assoc, width) in cd.static_collections.iter() {
                let is_str = cd
                    .static_assoc_key_types
                    .get(name)
                    .map(|kt| kt == "string")
                    .unwrap_or(false);
                // A static collection name declared by MORE THAN ONE class
                // (e.g. the four sibling `uvm_cmdline_*` classes each
                // declaring `static … settings[$]`) must be stored per
                // DECLARING class so the classes don't share one cell (§8.9).
                // A uniquely-declared name keeps the bare store the rest of
                // the runtime relies on.
                let keyed = colliding_names.contains(name.as_str());
                static_cols.push((
                    if keyed {
                        format!("{}::{}", cd.name, name)
                    } else {
                        name.clone()
                    },
                    *is_assoc,
                    *width,
                    is_str,
                    cd.queue_property_names.contains(name),
                    cd.prop_coll_shapes.get(name).cloned(),
                    cd.array_prop_decl_dims.get(name).cloned(),
                    (*is_assoc
                        || cd
                            .prop_coll_shapes
                            .get(name)
                            .is_some_and(|s| s.dims.len() >= 2))
                    .then(|| self.class_prop_elem_type(cd, name).cloned())
                    .flatten(),
                    cd.queue_property_bounds.get(name).and_then(|bound| {
                        super::elaborate::const_eval_i64_with_params(
                            bound,
                            Some(&self.module.parameters),
                        )
                        .and_then(Self::bounded_queue_capacity)
                    }),
                ));
            }
        }
        // §7.8.5, §8.9: a static collection keyed by an unpacked struct is
        // keyed by it wherever it is named, `C::m[k]` at module scope as
        // `m[k]` in its class's methods (where the class context gave it its
        // key type, so the two spelled the key differently). Its rows, when
        // it is an associative array of associative arrays, are keyed as
        // its declaration names each level (§7.4.5), as a module array's.
        type StaticStructKey = (String, DataType, Option<String>, Option<CollShape>);
        let static_struct_keys: Vec<StaticStructKey> = self
            .module
            .classes
            .values()
            .flat_map(|cd| {
                let colliding = &colliding_names;
                cd.static_assoc_key_struct_props
                    .iter()
                    .map(move |(name, dt)| {
                        let store = if colliding.contains(name.as_str()) {
                            format!("{}::{}", cd.name, name)
                        } else {
                            name.clone()
                        };
                        let rows = cd.prop_coll_shapes.get(name).filter(|shape| {
                            shape.dims.len() >= 2
                                && shape.dims.iter().all(|d| matches!(d, Dim::Assoc(_)))
                        });
                        (
                            store,
                            dt.clone(),
                            cd.static_assoc_key_types.get(name).cloned(),
                            rows.cloned(),
                        )
                    })
            })
            .collect();
        for (store, dt, key_type, rows) in static_struct_keys {
            // A module variable of the same name is no static: it keeps its
            // own key type and shape.
            if self.module.var_decl_types.get(&store).is_some()
                || self.module.associative_arrays.contains_key(&store)
                || self.module.queue_vars.contains(&store)
                || self.module.dynamic_arrays.contains(&store)
                || self.module.coll_shapes.contains_key(&store)
            {
                continue;
            }
            if let Some(kt) = key_type {
                class_metadata!(self.module.assoc_key_type_names, entry(store.clone()))
                    .or_insert(kt);
            }
            if let Some(shape) = rows {
                class_metadata!(self.module.coll_shapes, entry(store.clone())).or_insert(shape);
            }
            class_metadata!(self.module.assoc_key_struct_types, entry(store)).or_insert(dt);
        }
        self.register_struct_member_collections();
        for (name, is_assoc, width, is_str, is_queue, shape, declared_dims, elem_type, capacity) in
            static_cols
        {
            // A variable outside the class keeps its own shape.
            let outer_variable = self.module.var_decl_types.get(&name).is_some()
                || self.module.queue_vars.contains(&name)
                || self.module.dynamic_arrays.contains(&name)
                || self.has_array_entry(&name);
            if is_queue {
                class_metadata!(self.module.queue_vars, insert(name.clone()));
                if let Some(capacity) = capacity {
                    class_metadata!(self.module.queue_max_sizes, insert(name.clone(), capacity));
                }
            }
            if is_assoc {
                class_metadata!(self.module.associative_arrays, entry(name.clone()))
                    .or_insert(is_str);
                // §7.8, §8.9: the shared store has the declaration's
                // element type, regardless of the value last written.
                class_metadata!(self.module.assoc_elem_widths, entry(name.clone()))
                    .or_insert(width);
                if let Some(dt) = elem_type {
                    self.module.var_decl_types.entry(name.clone()).or_insert(dt);
                }
                if let Some(shape) = shape {
                    class_metadata!(self.module.coll_shapes, entry(name.clone())).or_insert(shape);
                }
            } else {
                class_metadata!(self.module.dynamic_arrays, insert(name.clone()));
                class_metadata!(self.module.arrays, entry(name.clone())).or_insert((0, 63, width));
                // §7.4.5, §8.9: so do rows that are collections themselves
                // (`static int q[$][$]`).
                if let Some(shape) = &shape
                    && shape.dims.len() >= 2
                    && !outer_variable
                {
                    class_metadata!(self.module.coll_shapes, entry(name.clone()))
                        .or_insert_with(|| shape.clone());
                    if let Some(dt) = elem_type {
                        self.module.var_decl_types.entry(name.clone()).or_insert(dt);
                    }
                }
                if let Some(shape) = shape
                    && let Some((_, tail)) = shape.dims.split_first()
                    && let Some(mut dims) = tail
                        .iter()
                        .map(|d| match d {
                            Dim::Fixed(bounds) => *bounds,
                            _ => None,
                        })
                        .collect::<Option<Vec<_>>>()
                    && !dims.is_empty()
                {
                    // §7.4.5, §8.9: static collections of fixed-size rows use
                    // the same row layout as module collections.
                    class_metadata!(self.module.coll_shapes, insert(name.clone(), shape));
                    if let Some(declared) = declared_dims.filter(|d| d.len() == dims.len() + 1) {
                        class_metadata!(
                            self.module.unpacked_decl_dims,
                            insert(name.clone(), declared)
                        );
                    }
                    if dims.len() == 1 {
                        class_metadata!(
                            self.module.arrays_2d,
                            insert(name.clone(), ((0, 63), dims[0], width))
                        );
                    } else {
                        dims.insert(0, (0, 63));
                        class_metadata!(self.module.arrays_nd, insert(name.clone(), (dims, width)));
                    }
                }
                self.set_queue_size(&name, 0);
            }
        }

        // Fixed-size static array members (`static int S[3]`) share ONE store
        // per class (§8.9), so — like the collections above — they register
        // globally under the bare name rather than per-instance as
        // `<handle>#name`. Bounds are real (not the 0..63 queue buffer), and
        // every element is defaulted so an index read or `foreach` sees a
        // populated range instead of x.
        let static_fixed: Vec<(String, String, i64, i64, u32)> = self
            .module
            .classes
            .values()
            .flat_map(|c| {
                c.static_fixed_arrays
                    .iter()
                    .map(|(n, lo, hi, w)| (c.name.clone(), n.clone(), *lo, *hi, *w))
            })
            .collect();
        // §8.9: ONE copy per DECLARING class — the store is keyed
        // `{Class}::{member}` (each class's static_fixed_arrays lists only
        // its OWN declarations, so the key is by construction the declarer;
        // inherited access walks the chain via `static_fixed_key_in`). Two
        // classes declaring the same member name get separate stores.
        for (cls, name, lo, hi, width) in static_fixed {
            // §7.4.5: a multi-dimensional static array is registered below
            // with its full shape; a 1-D shape here would take its element
            // selects as bit selects of first-dimension cells.
            if self.static_nd_store_applies(&cls, &name) {
                continue;
            }
            let key = format!("{}::{}", cls, name);
            // §6.8: a 4-STATE element type defaults to x, not 0 — only
            // two-state elements (int/byte/bit...) start at zero. The
            // declared type is on the owning class's property table.
            let default = self.static_class_array_default(&cls, &name, width);
            class_metadata!(self.module.arrays, entry(key.clone())).or_insert((lo, hi, width));
            self.register_static_decl_dims(&cls, &name, &key, &[(lo, hi)]);
            for i in lo..=hi {
                let elem = format!("{}[{}]", key, i);
                self.widths.insert(elem.clone(), width);
                // `insert` (not the map's `entry`) keeps the element index
                // of `SignalMap` exact.
                if !self.sig_contains_key(&elem) {
                    self.sig_insert(elem, default.clone());
                }
            }
            self.seed_static_struct_array_leaves(&cls, &name, lo, hi);
        }

        // §7.4.5, §8.9: a MULTI-dimensional static fixed array
        // (`static int S[2][2]`) is one shared store of ELEMENTS: its key is
        // registered as a 2-D or N-D array, with a cell per element
        // (`C::S[1][0]`), as a module-scope array of that shape is.
        let static_nd: Vec<(String, String, Vec<(i64, i64)>, u32)> = self
            .module
            .classes
            .values()
            .flat_map(|c| {
                c.static_nd_arrays
                    .iter()
                    .map(|(n, (shape, w))| (c.name.clone(), n.clone(), shape.clone(), *w))
            })
            .collect();
        for (cls, name, shape, width) in static_nd {
            if !self.static_nd_store_applies(&cls, &name) {
                continue;
            }
            let key = format!("{}::{}", cls, name);
            self.register_static_nd_store(&cls, &name, &key, &shape, width);
        }

        // §8.9 (issue #423): a static fixed array property with an
        // INITIALIZER (`static int unsigned ARR [3] = '{10, 20, 30};`)
        // got its shape and default cells above, but the pattern's values
        // were never distributed — `Cls::ARR[i]` (and a static method's
        // bare `ARR[i]`) read the startup default (0/x) forever.
        // Evaluate the initializer per element into the cells.
        // Parameterized classes are skipped: their static initializers
        // run per specialization (see the static_call_inits note below)
        // and these shared cells cannot hold per-spec values.
        let static_fixed_inits: Vec<(String, String, Expression)> = self
            .module
            .classes
            .iter()
            .filter(|(cn, _)| !self.class_is_parameterized(cn))
            .flat_map(|(cn, cd)| {
                cd.property_inits
                    .iter()
                    .filter(|(p, _)| {
                        cd.static_fixed_arrays
                            .iter()
                            .any(|(n, ..)| n.as_str() == p.as_str())
                    })
                    .map(|(p, e)| (cn.clone(), p.clone(), e.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (cn, prop, init) in static_fixed_inits {
            if let Some((shape, width)) = self
                .module
                .classes
                .get(&cn)
                .and_then(|c| c.static_nd_arrays.get(&prop))
                .cloned()
                .filter(|_| self.static_nd_store_applies(&cn, &prop))
            {
                let key = format!("{}::{}", cn, prop);
                self.class_context_stack.push(Some(cn.clone()));
                self.this_stack.push(None);
                self.store_static_nd_init(&key, &init, &shape, width);
                self.this_stack.pop();
                self.class_context_stack.pop();
                continue;
            }
            self.initialize_class_fixed_array(&cn, &prop, &init);
        }

        // §8.9, §6.8: a static dynamic array, queue or associative array
        // with an initializer (`static sew_e set[] = '{SEW8, SEW16};`,
        // `static int q[$] = {1, 2};`, `static int m[string] = '{"a": 1};`)
        // has the one store registered empty above, and nothing ran its
        // initializer: `Cls::set.size()` read 0 and a constraint
        // `v inside {set}` had no solution. Run each initializer once, in
        // its declaring class's static context, into that store (the
        // `Class::name` key when two classes declare the name): a pattern
        // or queue concatenation element by element, as the per-instance
        // path does (`N{expr}` items expanded, §10.9.1), an associative-
        // array pattern with its `default:` (§7.9.11), and any other
        // expression, such as a call that returns the whole collection, as
        // the assignment `name = init;`.
        // Parameterized classes are skipped, as for the fixed arrays above.
        let mut seen_coll_inits: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        let static_coll_inits: Vec<(String, String, bool, u32, Expression)> = self
            .module
            .classes
            .iter()
            .filter(|(cn, _)| !self.class_is_parameterized(cn))
            .flat_map(|(_, cd)| {
                cd.static_collections
                    .iter()
                    .filter_map(|(name, is_assoc, width)| {
                        cd.property_inits.get(name).map(|init| {
                            (
                                cd.name.clone(),
                                name.clone(),
                                *is_assoc,
                                *width,
                                init.clone(),
                            )
                        })
                    })
                    .collect::<Vec<_>>()
            })
            // A module class is listed under its instance-qualified name and
            // an alias; both are one declaration.
            .filter(|(cn, name, ..)| seen_coll_inits.insert((cn.clone(), name.clone())))
            .collect();
        for (cn, name, is_assoc, width, init) in static_coll_inits {
            let store = if colliding_names.contains(name.as_str()) {
                format!("{}::{}", cn, name)
            } else {
                name.clone()
            };
            let signature = self.canonicalize_spec_sig(&cn, "");
            let saved_spec = self.current_spec.replace((cn.clone(), signature));
            let elem_type = self
                .module
                .classes
                .get(&cn)
                .and_then(|class| self.class_prop_elem_type(class, &name))
                .cloned();
            self.class_context_stack.push(Some(cn));
            self.this_stack.push(None);
            let (pattern, assoc_items) = match &self.unpacked_pattern(&init).kind {
                ExprKind::AssignmentPattern(items) if is_assoc => (true, Some(items.clone())),
                ExprKind::AssignmentPattern(_) | ExprKind::Concatenation(_) => (true, None),
                _ => (false, None),
            };
            if let Some(items) = assoc_items {
                self.assign_assoc_pattern_of_type(&store, width, &items, elem_type);
            } else if pattern && !is_assoc {
                self.populate_queue_from_init(&store, &init, elem_type);
            } else {
                let lhs = super::property_initialization::prop_ident_expr(&name);
                let stmt = Statement::new(
                    StatementKind::BlockingAssign {
                        lvalue: lhs.clone(),
                        rvalue: init.clone(),
                    },
                    init.span,
                );
                self.exec_stmt_blocking_assign(&stmt, &lhs, &init);
            }
            self.this_stack.pop();
            self.class_context_stack.pop();
            self.current_spec = saved_spec;
        }

        // Run static property initializers that call functions, e.g. riscv-dv's
        // per-instruction `static bit _ = riscv_instr::register(NAME)` (the
        // DEFINE_INSTR registration). The lazy static-init path only stores the
        // const-evaluated value (0 for a call), so the side effect — populating
        // instr_registry — would never happen. Execute them once at startup
        // with each declaring class's static context (no `this`).
        let static_call_inits: Vec<(String, String, Expression)> = self
            .module
            .classes
            .iter()
            // §6.8 / §8.9: a module class's compatibility alias is the
            // same type as its instance-qualified entry, not a second
            // declaration whose initializer may execute again.
            .filter(|(cn, cd)| {
                cd.declaring_module.is_none()
                    || *cn == &cd.name
                    || !self.module.classes.get(&cd.name).is_some_and(|canonical| {
                        // Cached designs reconstruct separate Arcs for
                        // aliases; declaration identity survives that.
                        canonical.name == cd.name
                            && canonical.declaring_module == cd.declaring_module
                    })
            })
            .flat_map(|(cn, cd)| {
                cd.property_inits
                    .iter()
                    .filter(|(p, e)| {
                        cd.static_properties.contains(*p)
                            // A static collection's initializer ran above,
                            // element by element, into its store.
                            && !cd.static_collections.iter().any(|(n, ..)| n == *p)
                            && !cd.static_fixed_arrays.iter().any(|(n, ..)| n == *p)
                            && (Self::expr_contains_call(e)
                                // bare `= new` (no parens) parses as an Ident,
                                // not a Call — `static C inst = new;` must
                                // still construct (§8.9)
                                || matches!(&e.kind, ExprKind::Ident(h)
                                    if h.path.len() == 1 && h.path[0].name.name == "new"))
                    })
                    .map(|(p, e)| (cn.clone(), p.clone(), e.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        // §6.8 / §8.9: a package class is listed under `pkg::C` and `C`.
        // Its initializer runs once, and every spelling's cell holds the
        // result. Keyed by declaration (name, property, initializer span) so
        // cached designs, which rebuild separate Arcs, dedupe too.
        let decl_of =
            |classes: &HashMap<String, Arc<crate::compiler::elaborate::ElaboratedClass>>,
             cn: &String,
             prop: &String,
             init: &Expression| {
                let name = classes
                    .get(cn)
                    .map_or_else(|| cn.clone(), |cd| cd.name.clone());
                (
                    name,
                    prop.clone(),
                    init.span.start as usize,
                    init.span.end as usize,
                )
            };
        let mut spellings: HashMap<(String, String, usize, usize), Vec<String>> =
            HashMap::default();
        for (cn, prop, init) in &static_call_inits {
            spellings
                .entry(decl_of(&self.module.classes, cn, prop, init))
                .or_default()
                .push(cn.clone());
        }
        for (cn, prop, init) in static_call_inits {
            let decl = decl_of(&self.module.classes, &cn, &prop, &init);
            let Some(names) = spellings.remove(&decl) else {
                continue;
            };
            // Run under the class's own name when it is registered: other
            // static cells the initializer writes (`m_policy_names[...]` in
            // uvm_reg_field) are read through that spelling.
            let cn = if names.contains(&decl.0) { decl.0 } else { cn };
            // A parameterized class's static initializers must NOT run here
            // with no active specialization (`current_spec` is None at
            // startup). Doing so collapses every value specialization
            // (e.g. `special_comp#(1)` and `#(2)`) onto ONE bare-typedef
            // typeid, because the class-local typedef
            // `typedef special_comp#(N) special_comp_type;` cannot resolve
            // its value parameter `N` without a spec. Instead, these run
            // per-specialization via `ensure_spec_statics`, triggered when
            // each specialization is first instantiated (see
            // `instantiate_class_with_type_args`).
            if self.class_is_parameterized(&cn) {
                continue;
            }
            if self.initialize_static_struct(&cn, &prop, &init) {
                continue;
            }
            // A STATIC mailbox/semaphore with `= new()` (e.g. class
            // `static mailbox m_box = new();`) must be allocated as a
            // real container — eval_expr of bare new() doesn't create one, so
            // try_put/get silently fail.
            let cont_kind = self
                .module
                .classes
                .get(&cn)
                .and_then(|cd| cd.properties.get(&prop))
                .and_then(|s| s.type_name.as_deref())
                .and_then(|t| self.builtin_container_kind(t));
            let (is_new, ctor_args): (bool, Vec<Expression>) = match &init.kind {
                ExprKind::Call(bx_call)
                    if matches!(&bx_call.func.kind, ExprKind::Ident(h)
                        if h.path.len() == 1 && h.path[0].name.name == "new") =>
                {let (_func, args) = (&bx_call.func, &bx_call.args);
                    (true, args.clone())
                }
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new" => {
                    (true, Vec::new())
                }
                _ => (false, Vec::new()),
            };
            // Seed before evaluating: a constructor or initializer function
            // can read this static while it still holds its default. Unseeded,
            // the lazy read ran the initializer again (a second constructor
            // call, whose own read of the handle saw x).
            let seed = self
                .module
                .classes
                .get(&cn)
                .and_then(|cd| cd.properties.get(&prop))
                .map(|p| p.value.to_value())
                .unwrap_or_else(|| Value::zero(32));
            let cells: Vec<String> = names
                .iter()
                .flat_map(|n| {
                    std::iter::once(format!("{}::{}", n, prop))
                        .chain(self.static_prop_key(n, &prop))
                })
                .collect();
            for key in &cells {
                if !self.class_statics.contains_key(key) {
                    self.class_statics.insert(key.clone(), seed.clone());
                }
            }
            let v = if let (Some(kind), true) = (cont_kind, is_new) {
                // §15.3.1/§15.4.1: the constructor argument is the initial
                // key count / the bound — allocating a zero-key semaphore
                // made the first `get()` block forever.
                let typed = self
                    .module
                    .classes
                    .get(&cn)
                    .and_then(|cd| cd.property_types.get(&prop))
                    .is_some_and(|dt| self.mailbox_decl_is_typed(dt));
                let ch = self.alloc_typed_container(kind, &ctor_args, typed);
                Value::from_u64(ch as u64, 32)
            } else if is_new {
                // A CLASS-typed static with `= new(...)`/`= new` constructs
                // the shared instance once at startup (§8.9) — eval_expr of a
                // bare `new` has no receiver class and yielded 0 (null).
                self.class_context_stack.push(Some(cn.clone()));
                self.this_stack.push(None);
                let v = self
                    .construct_static_property(&cn, &prop, &ctor_args)
                    .unwrap_or_else(|| Value::zero(32));
                self.this_stack.pop();
                self.class_context_stack.pop();
                v
            } else {
                self.class_context_stack.push(Some(cn.clone()));
                self.this_stack.push(None);
                let v = self.eval_expr(&init);
                self.this_stack.pop();
                self.class_context_stack.pop();
                v
            };
            for key in cells {
                self.sync_static_proxy_init(&key, &v);
                self.class_statics.insert(key, v.clone());
            }
        }

        // §6.8/§8.25: a referenced specialization's static initialization
        // precedes initial processes, including a typedef whose only effect
        // is a constructor registering its shared instance. Class-local
        // aliases of a generic class are resolved only under a concrete spec.
        let mut referenced = self.referenced_class_typedefs.clone();
        for cd in self.module.classes.values() {
            if !self.class_is_parameterized(&cd.name) {
                referenced.extend(cd.typedef_targets.values().cloned());
            }
        }
        let mut referenced_specs: Vec<(String, String)> = referenced
            .iter()
            .filter_map(|dt| self.spec_from_typedef_dt(dt))
            .collect();
        // §8.25: so does a typedef that gives no parameters (`typedef P #() PD;`)
        // of a class whose static arrays the default specialization holds.
        referenced_specs.extend(referenced.iter().filter_map(|dt| {
            let DataType::TypeReference {
                name, type_args, ..
            } = dt
            else {
                return None;
            };
            let class = self.module.classes.get(&name.name.name)?;
            if !type_args.is_empty() || class.static_fixed_arrays.is_empty() {
                return None;
            }
            Some((
                class.name.clone(),
                self.spec_sig_for_args(&class.name, None)?,
            ))
        }));
        // §8.9, §8.13: so does `class E extends P #(12)`, whose objects never
        // construct a `P #(12)` that would set up its static arrays,
        // collections and objects. An argument that may name a parameter of
        // a module with several instances waits for `new`, which knows the
        // instance (§23.9).
        let per_instance = self.any_multi_modclass();
        referenced_specs.extend(self.module.classes.iter().filter_map(|(name, cd)| {
            self.inherited_setup_spec(name).filter(|(_, sig)| {
                !(per_instance && cd.declaring_module.is_some())
                    || !sig.contains(|c: char| c.is_ascii_alphabetic() || c == '_')
            })
        }));
        for (name, args) in &self.module.class_type_args {
            if let Some(base) = self
                .module
                .signals
                .get(name)
                .and_then(|s| s.type_name.as_ref())
            {
                if self.class_is_parameterized(base) {
                    let frags: Option<Vec<String>> =
                        args.iter().map(|e| self.expr_to_spec_fragment(e)).collect();
                    if let Some(frags) = frags {
                        referenced_specs.push((
                            base.to_string(),
                            self.canonicalize_spec_sig(base, &frags.join(",")),
                        ));
                    }
                }
            }
        }
        referenced_specs.sort();
        referenced_specs.dedup();
        for (base, sig) in referenced_specs {
            self.ensure_spec_statics(&base, &sig);
        }

        // Evaluate parameter expressions whose initializers contained function
        // calls and were deferred by the elaborator.
        let deferred: Vec<(String, Expression)> = self.module.deferred_param_exprs.clone();
        self.in_const_param_eval = true;
        for (pname, expr) in deferred {
            let v = self.eval_expr(&expr);
            let w = self.lookup_signal_width(&pname).unwrap_or(v.width);
            let rv = v.resize(w);
            self.set_signal_value_by_name(&pname, rv);
        }
        self.in_const_param_eval = false;
        mark_compile_phase("runtime metadata and static init", &mut compile_phase_start);
        self.classify_always_blocks();
        mark_compile_phase("classify always blocks", &mut compile_phase_start);
        // Signal table is final here: optionally widen the NBA index's dense
        // prefix so unnamed array elements (SRAM/memory cells) take the O(1)
        // path instead of hashing into the sparse tail. Opt-in because the
        // prefix costs 4 B per signal — on c906 that is 35 M signals = 140 MB —
        // and for a design whose live array-NBA set is small, a compact hash
        // map can cache better than sparse probes into a 140 MB array. Measure
        // per design rather than assuming.
        if std::env::var_os("XEZIM_NBA_DENSE").is_some() {
            self.nba_fast_index.extend_dense(self.signal_table.len());
        }
        // JIT-redesign Stage 1: allocate `signal_inline_bits` BEFORE
        // `compile_edge_blocks` so the JIT module gets a non-empty
        // pointer in `set_inline_bits_storage`.  Otherwise Stage 2's
        // inline LoadSignal codegen falls back to the FFI path because
        // the storage is empty at JIT-compile time.
        // SoA planes are allocated for JIT runs (XEZIM_JIT), where the native
        // load paths read them, and on explicit XEZIM_INLINE_BITS=1. In the
        // default interpreter/two-state run the mirror only adds a 16-byte
        // store per signal write (560 MB on c906) that the two-state loads
        // do not need: keeping it off measured 2.6 % fewer cycles on the
        // c906 memcpy run. XEZIM_INLINE_BITS=0 forces it off everywhere.
        let want_mirror = match std::env::var("XEZIM_INLINE_BITS").ok().as_deref() {
            Some("0") => false,
            Some(_) => true,
            None => std::env::var("XEZIM_JIT")
                .map(|v| v != "0" && !v.is_empty())
                .unwrap_or(false),
        };
        // On-demand native compilation needs the mirror from its first
        // batch on (`jit_compile_hot`); until then it would only cost every
        // store a mirror write. A run where no block gets hot never pays.
        #[cfg(feature = "jit")]
        let want_mirror = if want_mirror
            && std::env::var_os("XEZIM_INLINE_BITS").is_none()
            && Self::jit_hot_threshold().is_some()
        {
            self.jit_mirror_deferred = true;
            false
        } else {
            want_mirror
        };
        if want_mirror && self.signal_inline_bits.is_empty() {
            self.alloc_inline_mirror();
        }
        self.collapse_identity_port_nets();
        // §9.2.2.2 / §7.2: identity copies re-point member names at their
        // sources. Build whole-struct sensitivity after the final collapse,
        // or it waits on the old member ids, which no longer change.
        self.unpacked_struct_sens = self.build_unpacked_struct_sens();
        mark_compile_phase("identity port-net collapse", &mut compile_phase_start);
        self.compile_edge_blocks();
        self.drop_compiled_edge_block_asts();
        // Intern each edge block's instance scope to a dense u32 so the `%m`
        // tracking in `exec_bytecode` compares integers, not strings. Blocks
        // sharing an instance share an id, which is what lets consecutive
        // fires in one scope skip the buffer copy entirely.
        {
            let mut ids = Vec::with_capacity(self.edge_blocks.len());
            let mut intern: HashMap<&str, u32> = HashMap::default();
            for b in self.edge_blocks.iter() {
                let next = intern.len() as u32;
                let id = *intern.entry(b.scope.as_str()).or_insert(next);
                ids.push(id);
            }
            self.edge_block_scope_id = ids;
        }
        mark_compile_phase("compile edge blocks", &mut compile_phase_start);
        // Apply SDF / specify delays BEFORE building comb entries — the fused-gate
        // fast path bails out on signals with nonzero delay, so the delay must be
        // visible at build time or cont_assigns to delayed signals will be fused
        // and bypass `schedule_delayed`.
        // Lazy-allocate sdf_delays only when there's an annotation or
        // specify_delays — saves 8 × num_signals B (288 MB on c910)
        // when neither is present (the common case).
        // `+nospecify`: module path delays from specify blocks are suppressed
        // (SDF annotation given explicitly via --sdf still applies — the CLI
        // warns when both are combined, since that pairing contradicts itself).
        // `+delay_mode_zero` forces ALL structural delays to 0 (a superset of
        // +nospecify that also drops SDF back-annotation) — fast functional GLS.
        // `+delay_mode_unit` collapses every nonzero structural delay to 1 tick.
        let dmode = delay_mode();
        self.build_instance_delay_modes();
        if dmode == 1 && self.sdf_annotation.is_some() {
            eprintln!(
                "Warning: +delay_mode_zero forces all structural delays to 0 — SDF back-annotation is ignored."
            );
            self.sdf_annotation = None;
        }
        let use_specify = !nospecify() && dmode != 1 && !self.module.specify_delays.is_empty();
        let need_sdf = self.sdf_annotation.is_some() || use_specify;
        if need_sdf && self.sdf_delays.len() != self.signal_table.len() {
            self.sdf_delays.resize(self.signal_table.len(), 0);
            // Gate read masks assume no delays (`comb_entry_read_masks`).
            self.comb_dep_edges.clear();
        }
        if use_specify {
            for (sig_name, &delay) in &self.module.specify_delays {
                if let Some(&id) = self.signal_name_to_id.get(sig_name.as_str()) {
                    let mode = self.directive_delay_mode(sig_name);
                    let delay = apply_delay_mode(super::delay_mode_directives::mode_delay(mode, delay));
                    self.sdf_delays[id] = self.sdf_delays[id].max(delay);
                }
            }
            self.build_module_paths(apply_delay_mode);
        }
        self.apply_sdf_path_delays();
        // §28.11 gate fall delays: resolve names to ids once. Honours the same
        // delay-mode overrides as the rise delay (`+delay_mode_zero` etc.), so
        // a zero-delay GLS run stays zero-delay on both edges.
        if !self.module.gate_fall_delays.is_empty() && dmode != 1 {
            let pairs: Vec<(usize, u64)> = self
                .module
                .gate_fall_delays
                .iter()
                .filter_map(|(n, &d)| {
                    let mode = self.directive_delay_mode(n);
                    (mode != 1).then_some(())?;
                    self.signal_name_to_id.get(n.as_str()).map(|&id| {
                        (id, apply_delay_mode(super::delay_mode_directives::mode_delay(mode, d)))
                    })
                })
                .collect();
            self.gate_fall_delay_by_id.extend(pairs);
        }
        mark_compile_phase("structural delay setup", &mut compile_phase_start);
        self.build_comb_entries();
        self.dump_comb_graph();
        #[cfg(feature = "jit")]
        self.jit_compile_comb_entries();
        #[cfg(feature = "jit")]
        self.aot_compile_proc_fsms();
        mark_compile_phase("build combinational entries", &mut compile_phase_start);
        if let Ok(w) = std::env::var("XEZIM_DUMP_ENTRY") {
            let probes: Vec<usize> = if w == "all" {
                (0..self.comb_entries.len()).collect()
            } else {
                let want: usize = w.parse().unwrap_or(0);
                vec![want, want + 1]
            };
            for probe in probes {
                if let Some(e) = self.comb_entries.get(probe) {
                    let rn: Vec<&str> = e
                        .cold
                        .read_signal_ids
                        .iter()
                        .filter_map(|&i| self.name_opt(i as usize))
                        .collect();
                    let wn: Vec<&str> = e
                        .cold
                        .write_signal_ids
                        .iter()
                        .filter_map(|&i| self.name_opt(i as usize))
                        .collect();
                    eprintln!(
                        "[ENTRY] #{} kind={} unresolved={} reads={:?} writes={:?}",
                        probe,
                        match &e.item {
                            CombItem::CompiledContAssign { .. } => "cca",
                            CombItem::ContAssign { .. } => "ca",
                            CombItem::DirectCopy { .. } => "dc",
                            CombItem::FastDirectCopy { .. } => "fdc",
                            CombItem::BulkArrayCopy { .. } => "bac",
                            CombItem::CompiledAlwaysBlock { .. } => "cab",
                            CombItem::AlwaysBlock { .. } => "ab",
                            _ => "other",
                        },
                        e.has_unresolved_reads,
                        rn,
                        wn
                    );
                    if let CombItem::ContAssign { lhs, rhs, .. } = &e.item {
                        eprintln!("[ENTRY]   lhs={lhs:?}");
                        eprintln!("[ENTRY]   rhs={rhs:?}");
                    }
                    // Full instruction stream for compiled entries — the tool
                    // for "the block fires but its writes don't land".
                    if let CombItem::CompiledAlwaysBlock { compiled, .. }
                    | CombItem::CompiledContAssign { compiled } = &e.item
                    {
                        for (k, insn) in compiled.instructions.iter().enumerate() {
                            eprintln!("[ENTRY]   {:>4}: {:?}", k, insn);
                        }
                    }
                }
            }
        }
        if std::env::var_os("XEZIM_SETTLE_LEVELS").is_some() || self.bsp_settle || self.bsp_shadow {
            self.report_comb_levels();
        }
        if self.activity_mon {
            self.activity_counts = vec![0u64; self.comb_entries.len()];
        }
        // Collect all edge-sensitive signal names for targeted prev
        // snapshots. We work off `resolved_sensitivities` (populated
        // during classify_always_blocks) and recover names from
        // `id_to_name` — the unresolved `Sensitivity` mirror is gone.
        // Collect edge sensitivity ids; need to materialise names into a
        // local Vec first so we can release the &self.id_to_name borrow
        // before mutating self.edge_signal_names.
        let mut edge_sens: Vec<(String, usize)> = Vec::new();
        for block in self.edge_blocks.iter() {
            for sens in &block.resolved_sensitivities {
                if sens.signal_id < self.id_to_name.named_id_bound() {
                    edge_sens.push((self.name_for_id(sens.signal_id).to_string(), sens.signal_id));
                }
            }
        }
        for (name, sig_id) in edge_sens {
            self.edge_signal_names.insert(name);
            self.edge_signal_ids.push(sig_id);
        }
        // Dropped-cell early warning: a flop clock/reset that is an IMPLICIT
        // (undeclared) net means the driver instance was dropped — almost
        // always an unresolved vendor cell (see the '-v resolution summary'
        // notes). The X clock/reset then silently corrupts everything
        // downstream (dead clocks, dividers stuck in reset), which shows up
        // hours later as a hang or an oracle mismatch. Say it up front, once,
        // with the offending nets, so the missing library is fixed instead of
        // debugged. (Same family as the UDP-terminal IMPLICIT-NET note, but
        // for RTL edge blocks and always-on rather than --primitive-verbose.)
        if !self.module.implicit_nets.is_empty() {
            let mut hit: HashMap<String, usize> = HashMap::default();
            for block in self.edge_blocks.iter() {
                for sens in &block.resolved_sensitivities {
                    let name = self.name_for_id(sens.signal_id);
                    if self.module.implicit_nets.contains(name) {
                        *hit.entry(name.to_string()).or_default() += 1;
                    }
                }
            }
            if !hit.is_empty() {
                let mut names: Vec<(&String, &usize)> = hit.iter().collect();
                names.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                let shown: Vec<String> = names
                    .iter()
                    .take(8)
                    .map(|(n, c)| format!("'{}' ({} block(s))", n, c))
                    .collect();
                eprintln!(
                    "[xezim][warning] {} edge-block clock/reset input(s) are IMPLICIT \
                     (undeclared) nets — the driving instance was likely DROPPED as an \
                     unresolved cell (see 'unresolved definition' notes above). These \
                     clocks/resets stay X and everything they clock is dead: {}{}",
                    hit.len(),
                    shown.join(", "),
                    if names.len() > 8 {
                        format!(", … and {} more", names.len() - 8)
                    } else {
                        String::new()
                    }
                );
            }
        }
        // Also collect from event waiters that are registered at time 0
        self.edge_signal_ids.sort_unstable();
        self.edge_signal_ids.dedup();
        // Reverse map: signal id -> its position in the (now sorted, stable)
        // edge_signal_ids, or -1. Bound it by the highest edge signal rather
        // than the full signal table; sparse memories otherwise make this
        // auxiliary lookup much larger than its useful working set. Used by
        // the dirty-driven edge
        // detect (opt-in) AND by the always-on edge-exec write recording
        // (blocking writes made DURING edge-block execution must trigger a
        // re-detect pass — see drain_edge_exec_rescan).
        let edge_lookup_len = self
            .edge_signal_ids
            .last()
            .copied()
            .map_or(0, |sid| sid.saturating_add(1));
        self.sig_to_edge_pos = vec![-1i32; edge_lookup_len];
        self.quiet_valid = false;
        self.gate_lane_valid = false;
        for (pos, &sid) in self.edge_signal_ids.iter().enumerate() {
            if sid < self.sig_to_edge_pos.len() {
                self.sig_to_edge_pos[sid] = pos as i32;
            }
        }
        self.edge_exec_seen = vec![false; self.edge_signal_ids.len()];
        self.edge_exec_writer = vec![EDGE_EXEC_WRITER_MANY; self.edge_signal_ids.len()];
        if self.dirty_edge || self.dirty_edge_shadow {
            self.edge_pos_seen = vec![false; self.edge_signal_ids.len()];
        }
        // Cache each clock generator's position inside edge_signal_ids so
        // fire_clock_generators can populate toggled_clock_positions in O(1)
        // (binary search would be O(log N) per call — small N, but this path
        // runs once per iter on busy designs).
        for cg in &mut self.clock_generators {
            cg.edge_signal_position = self
                .edge_signal_ids
                .binary_search(&cg.signal_id)
                .unwrap_or(usize::MAX);
        }
        self.build_clock_tree();
        // Build the non-clock-edge-signal lookup table.  Dense Vec<bool>
        // indexed by signal_id and bounded by the highest edge signal so the
        // hot per-write check stays a single bounds-check + load. Tags
        // every edge-sensitive signal except the clocks (those toggle every
        // iter and are accounted for separately via
        // `toggled_clock_positions`).
        let total_signals = self.signal_table.len();
        self.is_edge_signal_non_clock = vec![false; edge_lookup_len];
        let mut clock_sids: HashSet<usize> = HashSet::default();
        for cg in &self.clock_generators {
            clock_sids.insert(cg.signal_id);
        }
        for &sid in &self.edge_signal_ids {
            if sid < self.is_edge_signal_non_clock.len() && !clock_sids.contains(&sid) {
                self.is_edge_signal_non_clock[sid] = true;
            }
        }
        self.build_edge_sig_groups();
        // C1 hot-signal-arena diagnostic (HOT-ARENA-NOTES.md falsification
        // check #2): compute the hot working set + how many hot signals
        // are array members.  Decides whether the arena remap can skip
        // arrays (simpler) or must handle array-atomicity.  Gated by
        // XEZIM_HOT_STATS=1.
        if std::env::var("XEZIM_HOT_STATS").is_ok() {
            let mut is_hot = vec![false; total_signals];
            let mut hot_count = 0usize;
            for &sid in &self.edge_signal_ids {
                if sid < total_signals && !is_hot[sid] {
                    is_hot[sid] = true;
                    hot_count += 1;
                }
            }
            for &sid in &clock_sids {
                if sid < total_signals && !is_hot[sid] {
                    is_hot[sid] = true;
                    hot_count += 1;
                }
            }
            for entry in &self.comb_entries {
                for &sid in entry
                    .cold
                    .read_signal_ids
                    .iter()
                    .chain(entry.cold.write_signal_ids.iter())
                {
                    let sid = sid as usize;
                    if sid < total_signals && !is_hot[sid] {
                        is_hot[sid] = true;
                        hot_count += 1;
                    }
                }
            }
            // Build a sid → is-array-member bitmap by iterating arrays
            // ONCE (marking each array's sid range), then count hot
            // signals that fall inside an array.  O(total_signals +
            // sum_of_array_lengths) instead of O(signals × arrays).
            let mut in_array_bm = vec![false; total_signals];
            for &(first, lo, hi) in self.array_first_id.values() {
                let len = (hi - lo + 1).max(0) as usize;
                for s in first..(first + len).min(total_signals) {
                    in_array_bm[s] = true;
                }
            }
            let mut hot_in_array = 0usize;
            let mut hot_standalone = 0usize;
            for sid in 0..total_signals {
                if !is_hot[sid] {
                    continue;
                }
                if in_array_bm[sid] {
                    hot_in_array += 1;
                } else {
                    hot_standalone += 1;
                }
            }
            let named_count = self.id_to_name.legacy_len();
            eprintln!(
                "[HOT_STATS] total={} hot={} ({:.2}%) hot_in_array={} hot_standalone={} \
                 named_count={} arrays={}",
                total_signals,
                hot_count,
                100.0 * hot_count as f64 / total_signals.max(1) as f64,
                hot_in_array,
                hot_standalone,
                named_count,
                self.array_first_id.len(),
            );
        }
        // JIT-redesign Stage 1: allocate `signal_inline_bits` parallel
        // (signal_inline_bits is now allocated earlier, before
        // compile_edge_blocks, so the JIT can bake a stable pointer.
        // See the earlier allocation site for context.)
        // Build reverse index parallel to `edge_signal_ids` (position-indexed,
        // not signal_id-indexed). Dense signal_id indexing would allocate one
        // empty Vec per signal — on c910-scale designs with ~585K signals and
        // only a few thousand edge-sensitive ones, the dense layout wasted
        // ~14 MB on empty Vec stubs. Walk blocks once into a temp HashMap,
        // then materialize in edge_signal_ids order.
        #[derive(Default)]
        struct EdgeFanoutBuild {
            posedge: Vec<u32>,
            negedge: Vec<u32>,
            anyedge: Vec<u32>,
            lsbedge: Vec<u32>,
        }
        let mut by_sid: HashMap<usize, EdgeFanoutBuild> = HashMap::default();
        for (block_idx, block) in self.edge_blocks.iter().enumerate() {
            let b = block_idx as u32;
            for sid in &block.resolved_sensitivities {
                let fanout = by_sid.entry(sid.signal_id).or_default();
                match sid.edge {
                    EdgeKind::Posedge => fanout.posedge.push(b),
                    EdgeKind::Negedge => fanout.negedge.push(b),
                    EdgeKind::AnyEdge => fanout.anyedge.push(b),
                    EdgeKind::LsbEdge => fanout.lsbedge.push(b),
                }
            }
        }
        let batch_armed_edges =
            std::env::var("XEZIM_ARMED_EDGE_BATCH").ok().as_deref() == Some("1");
        let edge_block_count = self.edge_blocks.len();
        self.edge_blocks_by_sig = self
            .edge_signal_ids
            .iter()
            .map(|sid| {
                let b = by_sid.remove(sid).unwrap_or_default();
                let (posedge_batches, negedge_batches) = if batch_armed_edges {
                    (
                        edges::EdgeBatch::build(&b.posedge, edge_block_count),
                        edges::EdgeBatch::build(&b.negedge, edge_block_count),
                    )
                } else {
                    (Box::default(), Box::default())
                };
                EdgeFanout {
                    posedge: b.posedge.into_boxed_slice(),
                    negedge: b.negedge.into_boxed_slice(),
                    posedge_batches,
                    negedge_batches,
                    anyedge: b.anyedge.into_boxed_slice(),
                    lsbedge: b.lsbedge.into_boxed_slice(),
                }
            })
            .collect();
        if batch_armed_edges {
            let mut fanouts = 0;
            let mut members = 0;
            let mut windows = 0;
            for fanout in &self.edge_blocks_by_sig {
                for (blocks, batches) in [
                    (&fanout.posedge, &fanout.posedge_batches),
                    (&fanout.negedge, &fanout.negedge_batches),
                ] {
                    if !batches.is_empty() {
                        fanouts += 1;
                        members += blocks.len();
                        windows += batches.len();
                    }
                }
            }
            chatter!(
                "[EVENT-EDGE] Batch plan: {} fanouts, {} members, {} windows",
                fanouts,
                members,
                windows
            );
        }
        // Record which edge blocks carry an `iff` guard so check_edges can
        // evaluate it (LRM §9.4.2.3) without scanning every block each tick.
        self.edge_blocks_with_iff = self
            .edge_blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.resolved_sensitivities.iter().any(|s| s.iff.is_some()))
            .map(|(i, _)| i)
            .collect();
        mark_compile_phase(
            "build edge and dependency indexes",
            &mut compile_phase_start,
        );
        // §6.18: reject assigning a non-class value (an enum member or integer
        // literal) to a class-handle variable before any initializer executes.
        // Must stay side-effect free (no `resolve_hier_name` cache pollution).
        self.check_class_handle_assignment_type();
        if !self.compile_errors.is_empty() {
            return;
        }
        // §6.8, §6.21, §9.2, §10.5: execute package/module static initializers
        // and synthesized module-level declaration initializers BEFORE hoisting
        // and running block-local `static` variable initializers, so a block-local
        // `static int s = b + 1;` observes module-level `int b = a + 5;` before
        // time 0 (`capture_sampled_defaults`, edge snapshots, and process start)
        // without generating a time-0 event (#1716).
        let mut pre_inits = std::mem::take(&mut self.module.static_init_blocks);
        pre_inits.extend(
            self.module
                .initial_blocks
                .extract_if(.., |ib| Self::is_synthesized_decl_init(ib)),
        );
        // §10.5: always-block-local `static` declaration initializers observe
        // module/package non-constant decl inits, so they run after them —
        // flush the hoists collected during `classify_always_blocks` here so
        // they land behind the module decl inits in pre_inits (#1872 §10.5).
        // Also hoist `final`-block statics so they observe module decl inits
        // too and initialize at time 0 with those values in view.
        {
            let finals = std::mem::take(&mut self.module.final_blocks);
            for fb in &finals {
                self.hoist_static_decls_deferred(&fb.stmt, &fb.scope);
            }
            self.module.final_blocks = finals;
        }
        pre_inits.extend(std::mem::take(&mut self.deferred_always_static_hoists));
        // §10.5: subroutine-static `initialize` statements and other late
        // statics also observe module/package decl inits.
        pre_inits.extend(std::mem::take(&mut self.module.late_static_init_blocks));
        {
            let init_blocks = std::mem::take(&mut self.module.initial_blocks);
            for ib in &init_blocks {
                self.hoist_static_decls(&ib.stmt, &ib.scope);
            }
            self.module.initial_blocks = init_blocks;
        }
        pre_inits.extend(std::mem::take(&mut self.module.static_init_blocks));
        self.exec_pre_time0_init_blocks(pre_inits, false);
        // §6.17: `event done = ack;` merged the two events before any
        // procedure starts; record it for the static event controls.
        self.record_static_event_merges();
        // §10.5/§8.9: class static property initializers (call-based, `= new`,
        // and plain expressions like `static int sc = pk::p2 + 1;`) must run
        // AFTER the package/module non-constant decl inits, exactly once at
        // time 0. The lazy read path would otherwise evaluate the initializer
        // on first use — re-evaluating against a later-mutated package var.
        // Run them here, once, after the package values are final.
        self.exec_class_static_property_inits();
        // §16.5.1: a sampled-value function's default sampled values are the
        // values before time 0 — declaration initializers, else type
        // defaults — so take them before the time-0 settle drives any net or
        // continuously assigned variable. The procedural watches read theirs
        // when they register.
        self.capture_sampled_defaults();
        self.capture_clocking_levels();
        // §16.14.6: the clocks whose time-step start a procedural concurrent
        // assertion's registration reads.
        self.collect_sva_clock_watch();
        // §16.13.6: the end-point sites of the sequences whose `triggered` or
        // `matched` a process reads run from the first clock tick.
        self.register_seq_endpoints();
        // §16.9.3: pre-register sampled-value watches BEFORE the initial
        // blocks are consumed into scheduled processes, so clock-edge
        // history accumulates from the first edge.
        self.register_sampled_watches();
        if !self.sampled_defaults.is_empty() || !self.sampled_watches.is_empty() {
            self.mark_deferred_inits();
        }
        // IEEE 1800: at time 0, always_comb blocks execute unconditionally.
        // always @* blocks do NOT execute at time 0 unless inputs change.
        // Only seed dirty IDs that have combinational dependents. Large
        // unpacked memory arrays can add tens of millions of signal IDs, but
        // most cells have no continuous/always_comb fanout, so marking every
        // ID dirty only burns time and memory bandwidth before settling.
        self.dirty_list.clear();
        let dep_len = self.comb_dep_offsets.len().saturating_sub(1);
        for i in 0..dep_len {
            if self.comb_dep_offsets[i] != self.comb_dep_offsets[i + 1] {
                self.dirty_signals[i] = true;
                self.dirty_list.push(i);
            }
        }
        for seg in 0..self.packed_seg_deps.len() {
            if !self.packed_seg_deps[seg].is_empty()
                && seg < self.packed_seg_dirty.len()
                && !self.packed_seg_dirty[seg]
            {
                self.packed_seg_dirty[seg] = true;
                self.dirty_packed_segs.push(seg);
            }
        }
        for &(first_id, _, _) in &self.sig_range_deps {
            if first_id < self.dirty_signals.len() && !self.dirty_signals[first_id] {
                self.dirty_signals[first_id] = true;
                self.dirty_list.push(first_id);
            }
        }
        self.dirty_any = !self.dirty_list.is_empty()
            || !self.dirty_packed_segs.is_empty()
            || !self.comb_time0_idx.is_empty();
        let t_settle0 = std::time::Instant::now();
        let entries_before = self.entry_evals;
        let iters_before = self.settle_iters;
        let dc_ns_before = self.prof_settle_dc_ns;
        let dc_count_before = self.prof_settle_dc_count;
        let ca_ns_before = self.prof_settle_ca_ns;
        let ca_count_before = self.prof_settle_ca_count;
        let ab_ns_before = self.prof_settle_ab_ns;
        let ab_count_before = self.prof_settle_ab_count;
        // Baseline edge snapshot BEFORE the time-0 settle: prev values = the
        // PRE-settle actual state (x for uninitialized regs, z for undriven
        // nets, declared initializers already applied). A signal the settle
        // never touches compares equal (x==x — no phantom edge, which is what
        // the old zero-initialized prev arrays got wrong), while a signal a
        // cont-assign RESOLVES during the settle (`wire one = 1'b1`, X→1) is
        // a genuine §10.3 update the first edge scan must deliver: the C910
        // IDU's `always @(dep_bit)` decode blocks are clocked by exactly such
        // constant nets, and the reference fires them once at t0. Snapshotting
        // AFTER the settle erased that change and the blocks never ran.
        self.snapshot_edge_signals_full();
        self.hold_time0_effect_entries();
        self.in_pre_process_settle = true;
        // §9.2.2.1: a plain leading event control only parks its process.
        // Arm it before the structural settle, so the first transition can
        // wake that process even when its body can suspend.
        let startup_waiters = std::mem::take(&mut self.t0_structural_wait_heads);
        // Use the compiled write targets, which include bit and part select
        // drivers of a vector and UDP outputs. A whole-net driver table alone
        // misses those.
        let mut structural_outputs = vec![false; self.signal_table.len()];
        for entry in &self.comb_entries {
            if !matches!(
                entry.item,
                CombItem::AlwaysBlock { .. } | CombItem::CompiledAlwaysBlock { .. }
                    | CombItem::TimingCheck { .. }
            ) && !entry.cold.time0_effects && !entry.defer_at_time0
            {
                for &id in &entry.cold.write_signal_ids {
                    if let Some(driven) = structural_outputs.get_mut(id as usize) {
                        *driven = true;
                    }
                }
            }
        }
        // A process FSM flushes pending combinational work when it parks.
        // Hold that flush until every startup listener has registered.
        let was_settling = std::mem::replace(&mut self.settling, true);
        if !startup_waiters.is_empty() {
            for (pid, continuation) in self.event_queue.remove(0) {
                let structural_wait = startup_waiters.contains(&pid) && {
                    let event = if let Some(fsm) = self.proc_fsm.get(&pid) {
                        fsm.waits.first().map(|(event, _, _)| event)
                    } else if let Some(Statement { kind: StatementKind::Forever { body }, .. }) =
                        continuation.first()
                    {
                        Self::plain_structural_event_head(body)
                    } else {
                        None
                    };
                    event.is_some_and(|event| self.has_structural_startup_event(
                        event,
                        self.process_scope_hint.get(&pid).map(String::as_str),
                        &structural_outputs,
                    ))
                };
                if structural_wait {
                    self.run_scheduled_process(pid, &continuation);
                } else {
                    self.event_queue.schedule(0, pid, continuation);
                }
            }
        }
        self.prearm_initial_structural_event_waits(&structural_outputs);
        drop(structural_outputs);
        self.settling = was_settling;
        self.settle_combinatorial();
        self.fire_time0_input_port_blocks();
        self.record_time0_port_edges();
        // These listeners were armed against the pre-settle net values.
        // Capture the wakeups before any later startup pass changes their
        // baselines, then resume them through the normal Active queue.
        let structural_wakeups = self.drain_triggered_event_waiters();
        self.in_pre_process_settle = false;
        self.time0_settled = true;
        mark_compile_phase("time-0 settle", &mut compile_phase_start);
        let dt = t_settle0.elapsed();
        if dt.as_millis() > 100 {
            chatter!(
                "[PHASE] time-0 settle: {:.1}ms ({} entry_evals, {} settle_iters, {} comb_entries, {} signals)",
                dt.as_secs_f64() * 1000.0,
                self.entry_evals - entries_before,
                self.settle_iters - iters_before,
                self.comb_entries.len(),
                self.signal_table.len()
            );
            chatter!(
                "[PHASE] time-0 settle breakdown: DC {:.1}ms/{} ({:.1}µs), CA {:.1}ms/{} ({:.1}µs), AB {:.1}ms/{} ({:.1}µs)",
                (self.prof_settle_dc_ns - dc_ns_before) as f64 / 1e6,
                self.prof_settle_dc_count - dc_count_before,
                if self.prof_settle_dc_count > dc_count_before {
                    (self.prof_settle_dc_ns - dc_ns_before) as f64
                        / (self.prof_settle_dc_count - dc_count_before) as f64
                        / 1e3
                } else {
                    0.0
                },
                (self.prof_settle_ca_ns - ca_ns_before) as f64 / 1e6,
                self.prof_settle_ca_count - ca_count_before,
                if self.prof_settle_ca_count > ca_count_before {
                    (self.prof_settle_ca_ns - ca_ns_before) as f64
                        / (self.prof_settle_ca_count - ca_count_before) as f64
                        / 1e3
                } else {
                    0.0
                },
                (self.prof_settle_ab_ns - ab_ns_before) as f64 / 1e6,
                self.prof_settle_ab_count - ab_count_before,
                if self.prof_settle_ab_count > ab_count_before {
                    (self.prof_settle_ab_ns - ab_ns_before) as f64
                        / (self.prof_settle_ab_count - ab_count_before) as f64
                        / 1e3
                } else {
                    0.0
                }
            );
        }
        // Consume initial_blocks: after scheduling they're no longer needed,
        // so take ownership (drops the Vec when this scope ends) instead of
        // cloning — saves significant memory on large testbenches with
        // memory-init initial blocks holding tens of thousands of statements.
        //
        // #7 lazy-prefix path: also drain `pending_initial` one-at-a-time.
        // A pending block is materialized just before scheduling and dropped
        // after, so peak memory is at most one materialized InitialBlock.
        let pending_initial = std::mem::take(&mut self.module.pending_initial);
        let initial_blocks = std::mem::take(&mut self.module.initial_blocks);
        if std::env::var("XEZIM_TRACE_INIT").ok().as_deref() == Some("1") {
            eprintln!(
                "[xezim] {} initial blocks to schedule ({} from pending lazy-prefix)",
                initial_blocks.len() + pending_initial.len(),
                pending_initial.len()
            );
        }
        // Streaming chain: pending materializes one at a time, dropped after
        // the loop body consumes its `stmt`. No intermediate Vec staging.
        // §6.21/§9.3.4: an instance's process (the lazy-prefix ones) keeps
        // its locals' bare names while its module items carry the instance
        // path, so a local there was the same variable in every instance of
        // the module (or any process declaring that name), and one named
        // like a TOP item was that item: rename those, its top-level block
        // included.
        let mut shadow_n = 0usize;
        let claim_set: HashSet<String> = if pending_initial.is_empty() {
            HashSet::default()
        } else {
            // A local claimed elsewhere: by a top item, or by another
            // process (another instance of the module included).
            let mut counts: HashMap<&str, usize> = HashMap::default();
            let mut scoped_conflicts = HashSet::default();
            let m = &self.module;
            for p in &pending_initial {
                Self::for_each_decl_name(&p.source, &mut |name, _| {
                    *counts.entry(name).or_insert(0) += 1;
                    // A local may shadow an instance parameter even when
                    // its bare name is unused anywhere else in the design.
                    if m.parameters.contains_key(&format!("{}{name}", p.ctx.prefix))
                        || (!p.gen_scope.is_empty()
                            && m.parameters.contains_key(&format!(
                                "{}{}.{name}", p.ctx.prefix, p.gen_scope
                            )))
                    {
                        scoped_conflicts.insert(name.to_string());
                    }
                });
            }
            for b in &initial_blocks {
                Self::for_each_decl_name(&b.stmt, &mut |n, _| *counts.entry(n).or_insert(0) += 1);
            }
            // Or by a task's frame, typed under the same bare name (#1727).
            let task_names = Self::task_frame_names(m, &|n| counts.contains_key(n));
            scoped_conflicts.extend(
                counts
                    .into_iter()
                    .filter(|&(n, c)| {
                        c >= 2
                            || task_names.contains(n)
                            || self.signal_name_to_id.contains_key(n)
                            || m.parameters.contains_key(n)
                            || m.arrays.contains_key(n)
                            || m.associative_arrays.contains_key(n)
                            || m.dynamic_arrays.contains(n)
                            || m.queue_vars.contains(n)
                    })
                    .map(|(n, _)| n.to_string()),
            );
            scoped_conflicts
        };
        let claims = |nm: &str| claim_set.contains(nm);
        let mut rename_pending = |p: super::elaborate::PendingInitial| {
            let mut ib = p.materialize();
            let scope = ib.scope.clone();
            Self::rename_nested_shadowed(
                &mut ib.stmt,
                &claims,
                &mut Vec::new(),
                &mut shadow_n,
                "p",
                1,
                &scope,
                &mut Vec::new(),
            );
            ib
        };
        // §6.21: the static variables of every process block are created
        // and initialized before any process starts. An instance's initial
        // block is renamed for its instance first, so materialize the pending
        // ones up front when one of them declares such a variable (otherwise
        // they stream as before).
        let hoist_pending = pending_initial
            .iter()
            .any(|p| Self::stmt_has_static_decl(&p.source));
        let mut early: Vec<super::elaborate::InitialBlock> = Vec::new();
        let pending_initial = if hoist_pending {
            early = pending_initial
                .into_iter()
                .map(&mut rename_pending)
                .collect();
            Vec::new()
        } else {
            pending_initial
        };
        for ib in early.iter() {
            self.hoist_static_decls(&ib.stmt, &ib.scope);
        }
        let late_statics = std::mem::take(&mut self.module.static_init_blocks);
        if !late_statics.is_empty() {
            self.exec_pre_time0_init_blocks(late_statics, true);
        }
        // §16.5/§16.14: declarative concurrent assertions exist before
        // Active processes run, including an initial clock's time-zero edge.
        // Extract only synthetic assertion blocks, retaining the existing
        // storage and streaming behavior of ordinary pending processes.
        // Procedural sites still capture locals when their procedure executes.
        let declarative = |st: &Statement| matches!(&st.kind, StatementKind::Assertion(a) if a.is_property && !a.procedural);
        let mut initial_blocks = initial_blocks;
        let mut pending_initial = pending_initial;
        let saved_pid = self.current_pid;
        let saved_scope = self.current_scope.clone();
        let saved_hint = self.name_resolve_hint.borrow_mut().take();
        let saved_activation = self.activation_scope.borrow_mut().take();
        // §21.2.1.7: a declarative assertion is not a comb/edge block, so the
        // scope the time-0 settle last recorded must not leak into its
        // registration (and so into the site's `%m` chain / action), as a
        // process run clears it (see `run_process`).
        let saved_block_scope = std::mem::take(&mut self.m_block_scope);
        let saved_block_scope_id = std::mem::replace(&mut self.m_block_scope_id, u32::MAX);
        let saved_block_active = std::mem::replace(&mut self.m_block_active, false);
        for ib in initial_blocks
            .extract_if(.., |ib| declarative(&ib.stmt))
            .chain(early.extract_if(.., |ib| declarative(&ib.stmt)))
            .chain(
                pending_initial
                    .extract_if(.., |p| declarative(&p.source))
                    .map(&mut rename_pending),
            )
        {
            self.current_pid = self.next_pid;
            self.next_pid += 1;
            self.current_scope.clone_from(&ib.scope);
            self.process_scope_hint
                .insert(self.current_pid, ib.scope.clone());
            *self.name_resolve_hint.borrow_mut() = Some(ib.scope.clone());
            *self.activation_scope.borrow_mut() = Some(ib.scope);
            self.exec_statement(&ib.stmt);
        }
        self.current_pid = saved_pid;
        self.current_scope = saved_scope;
        *self.name_resolve_hint.borrow_mut() = saved_hint;
        *self.activation_scope.borrow_mut() = saved_activation;
        self.m_block_scope = saved_block_scope;
        self.m_block_scope_id = saved_block_scope_id;
        self.m_block_active = saved_block_active;
        // §16.9.5 (#1717): standalone (not-by-an-assertion) sequence and
        // property declarations are evaluated as clocked monitors so their
        // names are real events (`@(seq)`, `seq.triggered`/`.ended`).
        self.register_sequence_monitors();
        enum InitItem {
            Materialized(super::elaborate::InitialBlock),
            Lazy(super::elaborate::PendingInitial),
        }
        // An instance's initial block shares its source with every other
        // instance of the module until it is materialized for its own
        // (`PendingInitial`). Materializing all of them here kept one owned
        // copy of the body per instance queued at once: 512 instances of a
        // 512-statement block took setup from 52 MB to 350 MB. A block is
        // instead queued by its pending form and materialized when its
        // process starts (`run_process_payload`), wherever nothing below
        // needs the materialized statements first:
        // - code coverage instruments them (`cov_initial`);
        // - the clock-generator shape (two statements) is detected on them;
        // - a body with an event control may become a process FSM, as may
        //   any body with a wait under XEZIM_PROC_FSM=1;
        // - a call in statement position blocks or not by the callee the
        //   instance's own names resolve to, which decides the block's place
        //   in the time-0 order (`t0_timing_free`).
        let fsm_all = self.proc_fsm_mode == 1;
        let can_defer_initial = |p: &super::elaborate::PendingInitial| -> bool {
            if self.code_cov.is_some() || fsm_all {
                return false;
            }
            if matches!(&p.source.kind, StatementKind::SeqBlock { stmts, .. } if stmts.len() == 2) {
                return false;
            }
            !Self::stmt_contains_event_control(&p.source)
                && !Self::source_ends_in_delay_forever(&p.source)
                && !Self::stmt_has_call_statement(&p.source)
        };
        let (deferred_pending, direct_pending): (Vec<_>, Vec<_>) =
            pending_initial.into_iter().partition(can_defer_initial);
        for item in early
            .into_iter()
            .chain(direct_pending.into_iter().map(&mut rename_pending))
            .chain(initial_blocks)
            .map(InitItem::Materialized)
            .chain(deferred_pending.into_iter().map(InitItem::Lazy))
        {
            let (scope, span, block_label, is_blocking, lazy_entry, stmts): (
                String,
                crate::ast::Span,
                Option<String>,
                bool,
                Option<super::elaborate::PendingInitial>,
                Option<Vec<Statement>>,
            ) = match item {
                InitItem::Materialized(ib) => {
                    let ib = self.cov_initial(ib);
                    let scope = ib.scope;
                    let span = ib.stmt.span;
                    let block_label = match &ib.stmt.kind {
                        StatementKind::SeqBlock { name, .. } => {
                            name.as_ref().map(|n| n.name.clone())
                        }
                        _ => None,
                    };
                    let stmts = match ib.stmt.kind {
                        StatementKind::SeqBlock { stmts, .. } => stmts,
                        other => vec![Statement::new(other, ib.stmt.span)].into(),
                    };
                    let is_blocking = stmts.iter().any(|st| self.stmt_is_blocking(st));
                    (scope, span, block_label, is_blocking, None, Some(stmts.into_vec()))
                }
                InitItem::Lazy(p) => {
                    let scope = p.scope();
                    let span = p.source.span;
                    let block_label = match &p.source.kind {
                        StatementKind::SeqBlock { name, .. } => {
                            name.as_ref().map(|n| n.name.clone())
                        }
                        _ => None,
                    };
                    let is_blocking = self.stmt_is_blocking(&p.source);
                    (scope, span, block_label, is_blocking, Some(p), None)
                }
            };
            if let Some(stmts) = &stmts {
                // Clock-generator fast path:
                //     initial begin VAR = CONST; forever #d VAR = ~VAR; end
                // Otherwise each half-period would schedule a new process
                // (~2.5ms per toggle on c910). Detect this pattern, apply
                // the seed assignment immediately, and register a ClockGen
                // so `fire_clock_generators` can toggle the signal O(1).
                // The detection below EVALUATES the block's seed RHS, and that
                // eval memoizes each bare name's resolution on its AST node. It
                // must therefore run under THIS block's scope — the hint still
                // holds whatever the previous block (or any earlier compile-time
                // eval) left, and a bare wildcard-imported constant resolved once
                // under a sibling's scope stays wrong for the whole run: `user`'s
                // enum member `C` permanently read `shadower`'s local `int C`.
                *self.name_resolve_hint.borrow_mut() = (!scope.is_empty()).then(|| scope.clone());
                if let Some(cg) = self.try_extract_initial_clock_gen(stmts) {
                    self.clock_gen_src.push((
                        self.clock_generators.len(),
                        scope.clone(),
                        span.start as usize,
                    ));
                    self.clock_generators.push(cg);
                    if !self.sva_sites.is_empty() {
                        // §16.5.1: keep the seed in Active so the slot-entry
                        // Preponed snapshot precedes it, just like an ordinary
                        // blocking assignment. The periodic toggles stay fast.
                        let pid = self.next_pid;
                        self.next_pid += 1;
                        if !scope.is_empty() {
                            self.process_scope_hint.insert(pid, scope);
                        }
                        self.process_origin.insert(pid, (span, "initial block"));
                        self.event_queue
                            .schedule(0, pid, vec![stmts[0].clone()].into());
                    }
                    continue;
                }
                // Roadmap 12 (opt-in XEZIM_PROC_FSM=1): a compilable initial body
                // with waits becomes a process FSM. The cheap timing-control
                // count runs first so memory-init megablocks skip without the
                // SeqBlock rebuild.
                {
                    // 1 = every compilable initial body; 0 = none; unset = the
                    // plain-stimulus shape below (a testbench's clocked stimulus
                    // loop ran 8.6x slower on the AST path than as an FSM).
                    let fsm_mode = self.proc_fsm_mode;
                    let timing = stmts.iter().map(Self::count_timing_controls).sum::<usize>();
                    // A task the block enables can carry the waits (the `run()`
                    // stimulus task), so both the opt-in mode and the default
                    // arm below count one level into the callee.
                    let calls_delay_task = self.stmts_call_delay_task(stmts);
                    let admit = (timing >= 1 || calls_delay_task)
                        && match fsm_mode {
                            1 => true,
                            0 => false,
                            _ => {
                                // Clock-driven only: a body with at least one `@`
                                // wait is the hot stimulus loop; delay-only
                                // sequences (reset scripts, UDP/stall probes,
                                // ordering tests) stay on the AST path, whose
                                // per-statement waiter and UDP evaluation order
                                // their pinned traces rely on. A labeled block is
                                // a hierarchical scope (`disable lbl`, `lbl.v`)
                                // the FSM does not model. A delay-only
                                // `forever` after untimed set-up is not such a
                                // sequence but a free-running loop, the
                                // `always` form that compiles by default
                                // (§9.2.2.1) — and so is the task-called form:
                                // the block enables a delay-only stimulus task
                                // (`run_clocked()`), which inlines into the FSM
                                // with its waits. So is a replay of timed
                                // real-valued stimulus: delay loops that end
                                // and write a real (`stmts_hold_delay_loops`),
                                // in a design where no gate or UDP sees a
                                // write before the process suspends.
                                std::env::var_os("XEZIM_VALUE_TRACE").is_none()
                                    && block_label.is_none()
                                    && ((stmts.iter().any(Self::stmt_contains_event_control)
                                        && stmts.iter().all(|st| self.stmt_is_plain_stimulus(st)))
                                        || self.stmts_end_in_delay_loop(stmts)
                                        || (self.stmts_hold_delay_loops(stmts, &scope)
                                            && !self.proc_writes_settle_eagerly())
                                        || (calls_delay_task
                                            && stmts
                                                .iter()
                                                .all(|st| self.stmt_is_plain_stimulus(st))))
                            }
                        };
                    if admit {
                        let wrapped = Statement::new(
                            StatementKind::SeqBlock {
                                name: None,
                                stmts: stmts.clone().into(),
                            },
                            span,
                        );
                        if self.try_register_proc_fsm(&wrapped, &scope, false, "initial block") {
                            continue;
                        }
                    }
                }
            }
            let pid = self.next_pid;
            self.next_pid += 1;
            if !is_blocking {
                self.t0_timing_free.insert(pid);
            }
            if !scope.is_empty() {
                self.process_scope_hint.insert(pid, scope);
            }
            self.process_origin.insert(pid, (span, "initial block"));
            if let Some(l) = &block_label {
                // The outermost `begin/end` is flattened away below, so keep
                // the label for `%m` here — see `process_m_label`.
                self.process_m_label.insert(pid, l.clone());
                self.register_disable_label(l, pid);
            }
            if let Some(p) = lazy_entry {
                self.lazy_initial.insert(pid, p);
                self.event_queue.schedule(0, pid, ProcCont::empty());
            } else {
                let stmts = stmts.unwrap();
                self.event_queue.schedule(0, pid, stmts.into());
            }
        }
        self.order_time0_processes();
        for (pid, continuation) in structural_wakeups {
            self.event_queue.schedule(0, pid, continuation);
        }
        // LRM §24: `program` initial blocks execute in the reactive region.
        // Stash each program-initial's statements into `pending_reactive` so
        // `drain_reactive_region` picks them up at the first time-0 reactive
        // pass. Synchronous drain matches the basic-coverage scope — any
        // deeper sub-events scheduled by these statements re-enter the
        // normal active queue and behave correctly.
        // §24.3: each initial block is a process of its own, so one that
        // waits does not hold up the next.
        for ib in std::mem::take(&mut self.module.program_initial_blocks) {
            let stmts = match ib.stmt.kind {
                StatementKind::SeqBlock { stmts, .. } => stmts,
                other => vec![Statement::new(other, ib.stmt.span)].into(),
            };
            self.pending_reactive.push((stmts.into_vec(), ib.scope));
        }
        // The reactive region of time 0 runs at the end of the time-0 slot;
        // make sure that slot exists even when no module process starts
        // at time 0 (a design whose only module activity is a clock).
        if !self.pending_reactive.is_empty() {
            let pid = self.next_pid;
            self.next_pid += 1;
            self.event_queue
                .schedule(0, pid, Vec::<Statement>::new().into());
        }
        // Open the XTrace dump (if requested) AFTER initial-block scheduling
        // and time-0 settle so the dictionary captures all elaborated signals
        // and the snapshot reflects post-settle initial values.
        if self.xtrace_file.is_some() {
            self.xtrace_start_dump();
        }
        if self.fst_file.is_some() {
            self.fst_start_dump();
        }
        self.auto_partition_by_clock();
        self.auto_partition_by_scope();
        mark_compile_phase("schedule initial blocks", &mut compile_phase_start);
        self.init_value_trace();
        self.rebuild_signal_commit_plans();
        // `scope_parents_by_leaf` is only consulted while compiling comb/process
        // sensitivity; release the full-namespace index once compilation ends.
        self.scope_parents_by_leaf = HashMap::default();
        self.compiled = true;
    }

    /// True if `ib` is an elaborator-synthesized variable declaration
    /// initializer (`Span::dummy()` on either the statement or its blocking
    /// assignment lvalue, containing only blocking assignments).
    fn is_synthesized_decl_init(ib: &super::elaborate::InitialBlock) -> bool {
        let dummy = |sp: crate::ast::Span| sp.start == 0 && sp.end == 0;
        let s = &ib.stmt;
        let synth_span = dummy(s.span)
            || matches!(&s.kind, StatementKind::BlockingAssign { lvalue, .. } if dummy(lvalue.span));
        if !synth_span {
            return false;
        }
        fn all_blocking(st: &Statement) -> bool {
            match &st.kind {
                StatementKind::BlockingAssign { .. } => true,
                StatementKind::SeqBlock { name: None, stmts } => {
                    !stmts.is_empty() && stmts.iter().all(all_blocking)
                }
                _ => false,
            }
        }
        all_blocking(s)
    }

    /// Is `expr` a compile-time constant (only literals, parameters and
    /// operators on those)? A plain (non-call, non-`= new`) class static with a
    /// constant initializer is already seeded correctly by the elaborator's
    /// const-folded default (`bit [7:0] s8 = '1` -> `ff`, `string nm = "q"` ->
    /// `q`), so seeding it again at time 0 would be both redundant and wrong (a
    /// 1-bit fill value, or a string re-padded out to the 1024-bit max string
    /// width). Only non-constant plain statics — ones that reference a
    /// package/module STATIC VARIABLE whose runtime value the elaborator cannot
    /// see — need the eager time-0 seed here.
    fn class_static_init_is_plain_const(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::Null
            | ExprKind::Dollar
            | ExprKind::This => true,
            ExprKind::Ident(h) => {
                // A parameter / localparam reference is constant. Build both
                // the bare head and the full qualified spelling and consult
                // `module.parameters`. Anything else (`pk::p2` where `p2` is a
                // package STATIC VARIABLE, a class static read, an enum-of-
                // variable) is runtime state and must be seeded eagerly.
                let names: Vec<String> =
                    h.path.iter().map(|p| p.name.name.clone()).collect();
                let head = names[0].clone();
                let qual = names.join("::");
                self.module.parameters.contains_key(&head)
                    || self.module.parameters.contains_key(&qual)
            }
            ExprKind::Unary { operand, .. } => {
                self.class_static_init_is_plain_const(operand)
            }
            ExprKind::Binary { left, right, .. } => {
                self.class_static_init_is_plain_const(left)
                    && self.class_static_init_is_plain_const(right)
            }
            ExprKind::Paren(inner) => self.class_static_init_is_plain_const(inner),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.class_static_init_is_plain_const(condition)
                    && self.class_static_init_is_plain_const(then_expr)
                    && self.class_static_init_is_plain_const(else_expr)
            }
            ExprKind::MemberAccess(bx_member_access) => {let expr = &bx_member_access.expr;
                self.class_static_init_is_plain_const(expr)
            }
            ExprKind::Index { expr, index } => {
                self.class_static_init_is_plain_const(expr)
                    && self.class_static_init_is_plain_const(index)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right);
                self.class_static_init_is_plain_const(expr)
                    && self.class_static_init_is_plain_const(left)
                    && self.class_static_init_is_plain_const(right)
            }
            ExprKind::Concatenation(parts) => {
                parts.iter().all(|p| self.class_static_init_is_plain_const(p))
            }
            ExprKind::Replication(bx_replication) => {let (count, exprs) = (&bx_replication.count, &bx_replication.exprs);
                self.class_static_init_is_plain_const(count)
                    && exprs
                        .iter()
                        .all(|p| self.class_static_init_is_plain_const(p))
            }
            // Calls, system calls, patterns, etc. -> not a constant.
            _ => false,
        }
    }

    /// Execute class static property initializers once at time 0, AFTER the
    /// package/module non-constant declaration initializers have run (§10.5,
    /// §8.9). Covers call-based initializers (`static bit _ = register(NAME)`),
    /// `= new` constructions, and plain expressions that previously relied on a
    /// lazy read path (`static int sc = pk::p2 + 1;`). Running them lazily
    /// re-evaluated the initializer on first use — against a later-mutated
    /// package var — and never matched the reference's at-time-0 seed. Each
    /// declaring class's static context is pushed (no `this`).
    fn exec_class_static_property_inits(&mut self) {
        let static_call_inits: Vec<(String, String, Expression)> = self
            .module
            .classes
            .iter()
            // §6.8 / §8.9: a module class's compatibility alias is the
            // same type as its instance-qualified entry, not a second
            // declaration whose initializer may execute again.
            .filter(|(cn, cd)| {
                cd.declaring_module.is_none()
                    || *cn == &cd.name
                    || !self.module.classes.get(&cd.name).is_some_and(|canonical| {
                        // Cached designs reconstruct separate Arcs for
                        // aliases; declaration identity survives that.
                        canonical.name == cd.name
                            && canonical.declaring_module == cd.declaring_module
                    })
            })
            .flat_map(|(cn, cd)| {
                cd.property_inits
                    .iter()
                    .filter(|(p, e)| {
                        cd.static_properties.contains(*p)
                            // A static collection's / fixed-array initializer
                            // runs separately, element by element, into its
                            // store.
                            && !cd.static_collections.iter().any(|(n, ..)| n == *p)
                            && !cd.static_fixed_arrays.iter().any(|(n, ..)| n == *p)
                            // §10.5: seed PLAIN (non-call, non-`= new`)
                            // statics only — the call/`= new` initializers
                            // have already run in `compile()` before the
                            // spec/process stages. A plain initializer such as
                            // `static int sc = pk::p2 + 1;` must be seeded here
                            // AFTER the package/module decl inits (its runtime
                            // value), because the lazy read path re-evaluated
                            // it on first use against a later-mutated package
                            // var, and the elaborator's const-folded default
                            // cannot see a package STATIC's runtime value.
                            // CONSTANT plain statics are left to the
                            // elaborator's const-folded default / lazy read,
                            // which already hold the correct value.
                            && !Self::expr_contains_call(e)
                            && !matches!(&e.kind, ExprKind::Ident(h)
                                if h.path.len() == 1 && h.path[0].name.name == "new")
                            && !self.class_static_init_is_plain_const(e)
                    })
                    .map(|(p, e)| (cn.clone(), p.clone(), e.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        // §6.8 / §8.9: a package class is listed under `pkg::C` and `C`.
        // Its initializer runs once, and every spelling's cell holds the
        // result. Keyed by declaration (name, property, initializer span) so
        // cached designs, which rebuild separate Arcs, dedupe too.
        let decl_of =
            |classes: &HashMap<String, Arc<crate::compiler::elaborate::ElaboratedClass>>,
             cn: &String,
             prop: &String,
             init: &Expression| {
                let name = classes
                    .get(cn)
                    .map_or_else(|| cn.clone(), |cd| cd.name.clone());
                (
                    name,
                    prop.clone(),
                    init.span.start as usize,
                    init.span.end as usize,
                )
            };
        let mut spellings: HashMap<(String, String, usize, usize), Vec<String>> =
            HashMap::default();
        for (cn, prop, init) in &static_call_inits {
            spellings
                .entry(decl_of(&self.module.classes, cn, prop, init))
                .or_default()
                .push(cn.clone());
        }
        for (cn, prop, init) in static_call_inits {
            let decl = decl_of(&self.module.classes, &cn, &prop, &init);
            let Some(names) = spellings.remove(&decl) else {
                continue;
            };
            // Run under the class's own name when it is registered: other
            // static cells the initializer writes (`m_policy_names[...]` in
            // uvm_reg_field) are read through that spelling.
            let cn = if names.contains(&decl.0) { decl.0 } else { cn };
            // A parameterized class's static initializers must NOT run here
            // with no active specialization (`current_spec` is None at
            // startup). Doing so collapses every value specialization
            // (e.g. `special_comp#(1)` and `#(2)`) onto ONE bare-typedef
            // typeid, because the class-local typedef
            // `typedef special_comp#(N) special_comp_type;` cannot resolve
            // its value parameter `N` without a spec. Instead, these run
            // per-specialization via `ensure_spec_statics`, triggered when
            // each specialization is first instantiated (see
            // `instantiate_class_with_type_args`).
            if self.class_is_parameterized(&cn) {
                continue;
            }
            if self.initialize_static_struct(&cn, &prop, &init) {
                continue;
            }
            // A STATIC mailbox/semaphore with `= new()` (e.g. class
            // `static mailbox m_box = new();`) must be allocated as a
            // real container — eval_expr of bare new() doesn't create one, so
            // try_put/get silently fail.
            let cont_kind = self
                .module
                .classes
                .get(&cn)
                .and_then(|cd| cd.properties.get(&prop))
                .and_then(|s| s.type_name.as_deref())
                .and_then(|t| self.builtin_container_kind(t));
            let (is_new, ctor_args): (bool, Vec<Expression>) = match &init.kind {
                ExprKind::Call(bx_call1)
                    if matches!(&bx_call1.func.kind, ExprKind::Ident(h)
                        if h.path.len() == 1 && h.path[0].name.name == "new") =>
                {let (_func, args) = (&bx_call1.func, &bx_call1.args);
                    (true, args.clone())
                }
                ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].name.name == "new" => {
                    (true, Vec::new())
                }
                _ => (false, Vec::new()),
            };
            // Seed before evaluating: a constructor or initializer function
            // can read this static while it still holds its default. Unseeded,
            // the lazy read ran the initializer again (a second constructor
            // call, whose own read of the handle saw x).
            let seed = self
                .module
                .classes
                .get(&cn)
                .and_then(|cd| cd.properties.get(&prop))
                .map(|p| p.value.to_value())
                .unwrap_or_else(|| Value::zero(32));
            // Only seed statics that are NOT already materialized. A static
            // already seeded by an earlier mechanism (e.g. `ensure_spec_statics`
            // constructing a parameterized class's `inst`, whose constructor
            // incremented a shared `ledger::calls`) must keep that value; an
            // unconditional overwrite here would reset constructor side effects
            // back to the elaborator's default (0).
            let fresh: Vec<String> = names
                .iter()
                .flat_map(|n| {
                    std::iter::once(format!("{}::{}", n, prop))
                        .chain(self.static_prop_key(n, &prop))
                })
                .filter(|key| !self.class_statics.contains_key(key))
                .collect();
            for key in &fresh {
                self.class_statics.insert(key.clone(), seed.clone());
            }
            let v = if let (Some(kind), true) = (cont_kind, is_new) {
                // §15.3.1/§15.4.1: the constructor argument is the initial
                // key count / the bound — allocating a zero-key semaphore
                // made the first `get()` block forever.
                let typed = self
                    .module
                    .classes
                    .get(&cn)
                    .and_then(|cd| cd.property_types.get(&prop))
                    .is_some_and(|dt| self.mailbox_decl_is_typed(dt));
                let ch = self.alloc_typed_container(kind, &ctor_args, typed);
                Value::from_u64(ch as u64, 32)
            } else if is_new {
                // A CLASS-typed static with `= new(...)`/`= new` constructs
                // the shared instance once at startup (§8.9) — eval_expr of a
                // bare `new` has no receiver class and yielded 0 (null).
                self.class_context_stack.push(Some(cn.clone()));
                self.this_stack.push(None);
                let v = self
                    .construct_static_property(&cn, &prop, &ctor_args)
                    .unwrap_or_else(|| Value::zero(32));
                self.this_stack.pop();
                self.class_context_stack.pop();
                v
            } else {
                self.class_context_stack.push(Some(cn.clone()));
                self.this_stack.push(None);
                let v = self.eval_expr(&init);
                self.this_stack.pop();
                self.class_context_stack.pop();
                // A plain runtime initializer (`static int sc = pk::p2 + 1`)
                // is stored at the width `eval_expr` produced. Constant-typed
                // statics (which `resize`ping here would corrupt, e.g. a string
                // re-padded to the 1024-bit max width) are excluded above by
                // class_static_init_is_plain_const.
                v
            };
            for key in fresh {
                self.class_statics.insert(key, v.clone());
            }
        }
    }

    /// Execute static and synthesized declaration initializer blocks before
    /// time 0 (`compile()`), cleaning up transient process state and dirty
    /// tracking so initialization generates no time-0 change events (§6.8).
    fn exec_pre_time0_init_blocks(
        &mut self,
        blocks: Vec<super::elaborate::InitialBlock>,
        refresh_edge_snap: bool,
    ) {
        if blocks.is_empty() {
            return;
        }
        let self_ptr = self as *mut Simulator;
        let active_sim = ActiveSimGuard::enter(self_ptr);

        let saved_pid = self.current_pid;
        let saved_scope = self.current_scope.clone();
        let saved_hint = self.name_resolve_hint.borrow_mut().take();
        let saved_activation = self.activation_scope.borrow_mut().take();
        let saved_block_scope = std::mem::take(&mut self.m_block_scope);
        let saved_block_scope_id = std::mem::replace(&mut self.m_block_scope_id, u32::MAX);
        let saved_block_active = std::mem::replace(&mut self.m_block_active, false);
        self.in_pre_time0_init = true;

        for ib in blocks {
            if self.finished {
                break;
            }
            let tmp_pid = self.next_pid;
            self.next_pid += 1;
            self.current_pid = tmp_pid;
            self.current_scope.clone_from(&ib.scope);
            *self.name_resolve_hint.borrow_mut() =
                (!ib.scope.is_empty()).then(|| ib.scope.clone());
            *self.activation_scope.borrow_mut() =
                (!ib.scope.is_empty()).then(|| ib.scope.clone());
            self.m_block_scope.clear();
            self.m_block_scope_id = u32::MAX;
            self.m_block_active = false;
            if !ib.scope.is_empty() {
                self.process_scope_hint.insert(tmp_pid, ib.scope);
            }
            self.exec_statement(&ib.stmt);
            if !self.has_direct_children(tmp_pid) {
                self.process_scope_hint.remove(&tmp_pid);
                self.process_m_scope.remove(&tmp_pid);
                self.process_m_label.remove(&tmp_pid);
                self.process_origin.remove(&tmp_pid);
                self.pid_src_file.remove(&tmp_pid);
                self.process_contexts.remove(&tmp_pid);
                self.finished_pids.remove(&tmp_pid);
                self.killed_pids.remove(&tmp_pid);
            }
        }

        self.in_pre_time0_init = false;
        self.current_pid = saved_pid;
        self.current_scope = saved_scope;
        *self.name_resolve_hint.borrow_mut() = saved_hint;
        *self.activation_scope.borrow_mut() = saved_activation;
        self.m_block_scope = saved_block_scope;
        self.m_block_scope_id = saved_block_scope_id;
        self.m_block_active = saved_block_active;
        drop(active_sim);

        if refresh_edge_snap {
            for &id in &self.dirty_list {
                if id < self.prev_val.len() && id < self.signal_table.len() {
                    let (v, x) = self.signal_table[id].raw_bits();
                    self.prev_val[id] = v;
                    self.prev_xz[id] = x;
                    if self.signal_widths.get(id).copied().unwrap_or(0) > 64 {
                        self.prev_wide.insert(id, self.signal_table[id].clone());
                    }
                }
            }
            // §6.21, §10.3.2: these initializers run after the time-0 settle,
            // so carry their writes into continuous assignments and
            // `always_comb` here. As in that settle, a plain `always` is not
            // waiting on its event control yet (§9.2.2.1) and the time-0
            // entries, which already ran, are not seeded again.
            let fired = std::mem::replace(&mut self.comb_time0_fired, false);
            let time0 = std::mem::take(&mut self.comb_time0_idx);
            self.settle_combinatorial();
            self.comb_time0_idx = time0;
            self.comb_time0_fired = fired;
        }
        for id in self.dirty_list.drain(..) {
            if id < self.dirty_signals.len() {
                self.dirty_signals[id] = false;
            }
        }
        self.dirty_any = false;
        self.table_modified = false;
        for p in self.changed_edge_pos.drain(..) {
            if p < self.edge_pos_seen.len() {
                self.edge_pos_seen[p] = false;
            }
        }
    }
}
