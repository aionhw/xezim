//! Process contexts, fork child contexts and fork scopes.

use super::*;

impl Simulator {
    pub(in crate::compiler::simulator) fn snapshot_process_context(&self) -> ProcessContext {
        self.snapshot_process_context_with_blocks(true)
    }

    pub(in crate::compiler::simulator) fn snapshot_process_context_with_blocks(
        &self,
        include_blocks: bool,
    ) -> ProcessContext {
        ProcessContext {
            this_stack: self.this_stack.clone(),
            local_stack: self.local_stack.clone(),
            block_scope_saves: if include_blocks {
                self.block_scope_saves.clone()
            } else {
                Vec::new()
            },
            local_gen_stack: self.local_gen_stack.clone(),
            local_type_stack: self.local_type_stack.clone(),
            class_context_stack: self.class_context_stack.clone(),
            current_spec: self.current_spec.clone(),
            spec_scope_stack: self.spec_scope_stack.clone(),
            cg_this: self.cg_this,
            return_value: self.return_value.clone(),
            break_flag: self.break_flag,
            continue_flag: self.continue_flag,
            return_flag: self.return_flag,
            local_iface_aliases: self.local_iface_aliases.clone(),
            ref_binding_stack: self.ref_binding_stack.clone(),
            ref_alias_stack: self.ref_alias_stack.clone(),
            ref_identity_stack: self.ref_identity_stack.clone(),
            queue_frame_saves: self.queue_frame_saves.clone(),
            task_cleanup: self.task_cleanup.clone(),
            local_dyn: self.local_dyn.clone(),
            formal_dyn: self.formal_dyn.clone(),
            static_local_syncs: self.static_local_syncs.clone(),
            method_local_base: self.method_local_base.clone(),
            current_static_task: self.current_static_task.clone(),
            current_auto_task: self.current_auto_task.clone(),
            task_string_formals: self.task_string_formals.clone(),
            local_meta_claims: self.local_meta_claims.clone(),
        }
    }

    /// Move the active execution context out without cloning it. This is used
    /// by retained simple timed assignments, whose body cannot suspend and has
    /// no process-local state of its own. A behavioral clock can fire while a
    /// task is inside `run_events_until`; moving the task context aside avoids
    /// cloning its local arrays on every clock edge.
    /// A `String` holding `text`, reusing a pooled buffer when one exists.
    #[inline]
    pub(in crate::compiler::simulator) fn pooled_string(
        pool: &mut Vec<String>,
        text: &str,
    ) -> String {
        match pool.pop() {
            Some(mut s) => {
                s.clear();
                s.push_str(text);
                s
            }
            None => text.to_string(),
        }
    }

    /// Return a hint string to the pool (bounded so a burst cannot pin memory).
    #[inline]
    pub(in crate::compiler::simulator) fn recycle_string(
        pool: &mut Vec<String>,
        s: Option<String>,
    ) {
        if let Some(s) = s {
            if pool.len() < 64 {
                pool.push(s);
            }
        }
    }

    /// True when every field `take_process_context` would move out is
    /// already empty/false — the state a top-level wake-up starts from.
    #[inline]
    pub(in crate::compiler::simulator) fn process_context_is_default(&self) -> bool {
        self.this_stack.is_empty()
            && self.local_stack.is_empty()
            && self.block_scope_saves.is_empty()
            && self.local_gen_stack.is_empty()
            && self.local_type_stack.is_empty()
            && self.class_context_stack.is_empty()
            && self.current_spec.is_none()
            && self.spec_scope_stack.is_empty()
            && self.cg_this.is_none()
            && self.return_value.is_none()
            && !self.break_flag
            && !self.continue_flag
            && !self.return_flag
            && self.local_iface_aliases.is_empty()
            && self.ref_binding_stack.is_empty()
            && self.ref_alias_stack.is_empty()
            && self.ref_identity_stack.is_empty()
            && self.queue_frame_saves.is_empty()
            && self.task_cleanup.is_empty()
            && self.local_dyn.is_empty()
            && self.formal_dyn.is_empty()
            && self.static_local_syncs.is_empty()
            && self.method_local_base.is_empty()
            && self.current_static_task.is_none()
            && self.current_auto_task.is_none()
            && self.task_string_formals.is_empty()
            && self.local_meta_claims.is_empty()
            && !self.ref_redirect_hot
    }

    pub(in crate::compiler::simulator) fn take_process_context(&mut self) -> ProcessContext {
        // §13.5.2: the aliased leaves of a `ref` struct formal reach their
        // actuals before another process runs.
        self.ref_frame_flush();
        if self.static_frame_copies {
            self.sync_static_frames(true);
        }
        self.park_struct_members(!self.quiet_member_switch);
        // The ref stacks leave with the context; nothing can redirect until
        // a context is restored or a new ref frame is pushed.
        self.ref_redirect_hot = false;
        ProcessContext {
            this_stack: std::mem::take(&mut self.this_stack),
            local_stack: std::mem::take(&mut self.local_stack),
            block_scope_saves: std::mem::take(&mut self.block_scope_saves),
            local_gen_stack: std::mem::take(&mut self.local_gen_stack),
            local_type_stack: std::mem::take(&mut self.local_type_stack),
            class_context_stack: std::mem::take(&mut self.class_context_stack),
            current_spec: self.current_spec.take(),
            spec_scope_stack: std::mem::take(&mut self.spec_scope_stack),
            cg_this: self.cg_this.take(),
            return_value: self.return_value.take(),
            break_flag: std::mem::replace(&mut self.break_flag, false),
            continue_flag: std::mem::replace(&mut self.continue_flag, false),
            return_flag: std::mem::replace(&mut self.return_flag, false),
            local_iface_aliases: std::mem::take(&mut self.local_iface_aliases),
            ref_binding_stack: std::mem::take(&mut self.ref_binding_stack),
            ref_alias_stack: std::mem::take(&mut self.ref_alias_stack),
            ref_identity_stack: std::mem::take(&mut self.ref_identity_stack),
            queue_frame_saves: std::mem::take(&mut self.queue_frame_saves),
            task_cleanup: std::mem::take(&mut self.task_cleanup),
            local_dyn: std::mem::take(&mut self.local_dyn),
            formal_dyn: std::mem::take(&mut self.formal_dyn),
            static_local_syncs: std::mem::take(&mut self.static_local_syncs),
            method_local_base: std::mem::take(&mut self.method_local_base),
            current_static_task: self.current_static_task.take(),
            current_auto_task: self.current_auto_task.take(),
            task_string_formals: std::mem::take(&mut self.task_string_formals),
            local_meta_claims: std::mem::take(&mut self.local_meta_claims),
        }
    }

    pub(in crate::compiler::simulator) fn restore_process_context(&mut self, ctx: ProcessContext) {
        // A context replaced where it stands was not taken first.
        self.park_struct_members(!self.quiet_member_switch);
        self.this_stack = ctx.this_stack;
        self.local_stack = ctx.local_stack;
        self.block_scope_saves = ctx.block_scope_saves;
        self.local_gen_stack = ctx.local_gen_stack;
        self.local_type_stack = ctx.local_type_stack;
        self.class_context_stack = ctx.class_context_stack;
        self.current_spec = ctx.current_spec;
        self.spec_scope_stack = ctx.spec_scope_stack;
        self.cg_this = ctx.cg_this;
        self.return_value = ctx.return_value;
        self.break_flag = ctx.break_flag;
        self.continue_flag = ctx.continue_flag;
        self.return_flag = ctx.return_flag;
        self.local_iface_aliases = ctx.local_iface_aliases;
        self.ref_binding_stack = ctx.ref_binding_stack;
        self.ref_alias_stack = ctx.ref_alias_stack;
        self.ref_identity_stack = ctx.ref_identity_stack;
        self.refresh_ref_redirect_hot();
        self.queue_frame_saves = ctx.queue_frame_saves;
        self.task_cleanup = ctx.task_cleanup;
        self.local_dyn = ctx.local_dyn;
        self.formal_dyn = ctx.formal_dyn;
        self.unpark_struct_members();
        self.static_local_syncs = ctx.static_local_syncs;
        self.method_local_base = ctx.method_local_base;
        self.current_static_task = ctx.current_static_task;
        self.current_auto_task = ctx.current_auto_task;
        self.task_string_formals = ctx.task_string_formals;
        self.local_meta_claims = ctx.local_meta_claims;
        if !self.local_meta_cache.is_empty() && !self.local_meta_claims.is_empty() {
            self.reapply_local_meta();
        }
        if !self.task_cleanup.is_empty() {
            self.reinstall_struct_formal_meta();
        }
        if self.static_frame_copies {
            self.sync_static_frames(false);
        }
        self.ref_frame_refresh();
    }

    /// Capture the current process context, including the current
    /// values of automatic `for`-loop variables (`auto_loop_vars`) by value into
    /// the child's context so each fork child sees the loop index at fork time
    /// (LRM §9.3.2). Used when spawning fork children.
    /// §21.2.1.7 / §9.3.5: a fork child runs inside the forking process's
    /// named blocks and inside the fork block itself, named or not, so its
    /// `%m` chain starts with the parent's chain (plus the fork's label).
    pub(in crate::compiler::simulator) fn inherit_fork_m_scope(
        &mut self,
        child: usize,
        parent: usize,
        fork_name: Option<&crate::ast::Identifier>,
    ) {
        // §24.3: a fork child of a program process is a program process.
        if !self.program_pids.is_empty() && self.program_pids.contains(&parent) {
            self.program_pids.insert(child);
            if let Some(scope) = self.program_pid_scope.get(&parent).cloned() {
                self.program_pid_scope.insert(child, scope);
            }
        }
        if let Some(l) = self.process_m_label.get(&parent) {
            let l = l.clone();
            self.process_m_label.insert(child, l);
        }
        if self.m_scope_stack.is_empty() && fork_name.is_none() {
            return;
        }
        let mut chain = self.m_scope_stack.clone();
        if let Some(f) = fork_name {
            chain.push(f.name.clone());
        }
        self.process_m_scope.insert(child, chain);
    }

    /// `a[i][j]` -> (`a`, 2): the operand under its constant-or-not index
    /// selects (not part selects), and how many there are.
    pub(in crate::compiler::simulator) fn peel_index_selects(
        e: &Expression,
    ) -> Option<(Expression, usize)> {
        let mut k = 0usize;
        let mut cur = e;
        while let ExprKind::Index { expr, .. } = &cur.kind {
            k += 1;
            cur = expr;
        }
        if let ExprKind::Ident(h) = &cur.kind {
            let last = h.path.last()?;
            if !last.selects.is_empty() {
                if last
                    .selects
                    .iter()
                    .any(|x| matches!(x.kind, ExprKind::Range(..) | ExprKind::RangeSelect(_)))
                {
                    return None;
                }
                k += last.selects.len();
                let mut hb = h.clone();
                hb.path.last_mut()?.selects.clear();
                hb.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                hb.cached_resolved_name = crate::ast::cache::NameCache::new();
                return Some((Expression::new(ExprKind::Ident(Box::new(*hb)), cur.span), k));
            }
        }
        (k > 0).then(|| (cur.clone(), k))
    }

    pub(in crate::compiler::simulator) fn int_lit_expr(
        n: i64,
        span: crate::ast::Span,
    ) -> Expression {
        Expression::new(
            ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                size: None,
                signed: true,
                base: crate::ast::expr::NumberBase::Decimal,
                value: n.to_string(),
                cached_val: Default::default(),
            })),
            span,
        )
    }

    /// §7.4.2 / §20.7: an object's store `scoped` of a fixed-array member
    /// with a descending dimension (`int ds[3:1]`) keeps its declared
    /// direction, as a module array does (`array_prop_decl_dims`).
    pub(in crate::compiler::simulator) fn note_member_decl_dims(
        &mut self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        scoped: &str,
        specialized: Option<&[(i64, i64)]>,
    ) {
        if let Some(bounds) = specialized
            && let Some(mut shape) = cdef.prop_coll_shapes.get(prop).cloned()
        {
            for (dim, &(left, right)) in shape.dims.iter_mut().zip(bounds) {
                *dim = super::elaborate::Dim::Fixed(Some((left.min(right), left.max(right))));
            }
            class_metadata!(self.module.coll_shapes, insert(scoped.to_string(), shape));
        }
        if let Some(dd) =
            specialized.or_else(|| cdef.array_prop_decl_dims.get(prop).map(Vec::as_slice))
        {
            if dd.first().is_some_and(|&(l, r)| l > r) {
                class_metadata!(self.module.descending_arrays, insert(scoped.to_string()));
            }
            class_metadata!(
                self.module.unpacked_decl_dims,
                insert(scoped.to_string(), dd.to_vec())
            );
        }
    }

    pub(in crate::compiler::simulator) fn inherit_fork_child_context(&mut self, pid: usize) {
        let mut ctx = self.snapshot_process_context_with_blocks(false);
        // The parent's open block scopes close in the parent's stream, never
        // in the child's.
        let mut local_scopes = self.fork_local_scopes.get(&self.current_pid)
            .cloned().unwrap_or_default();
        Self::overlay_fork_local_scopes(&mut local_scopes, &self.block_scope_saves);
        self.fork_local_scopes.insert(pid, local_scopes);
        // §6.21/§9.3.2: automatic block-locals (no call frame) live in
        // `self.signals` and are listed in `auto_loop_vars`. Copy their
        // current VALUES into the child's `local_stack` so each child gets
        // its own snapshot (the child's reads consult its top frame first).
        // Record WHICH names were captured from `signals` so the propagate
        // path can write the child's changed values back into `self.signals`
        // — the storage the parent actually reads from. Without this
        // write-back, the child's writes are stranded in its private frame
        // and the parent sees the stale pre-fork value (§6.21 violation).
        let mut signal_caps: Vec<String> = Vec::new();
        if !self.auto_loop_vars.is_empty() {
            let mut caps: HashMap<String, Value> = HashMap::default();
            for nm in &self.auto_loop_vars {
                if ctx.local_stack.last().is_some_and(|top| top.contains_key(nm)) {
                    continue;
                }
                if let Some(v) = self.sig_get(nm) {
                    caps.insert(nm.clone(), v.clone());
                    signal_caps.push(nm.clone());
                }
            }
            if !caps.is_empty() {
                // Merge into the top frame if one exists (don't shadow the
                // forking process's other locals — reads consult only the top
                // frame); otherwise this becomes the child's first frame.
                if let Some(top) = ctx.local_stack.last_mut() {
                    let top_map = top.make_mut();
                    for (k, v) in caps {
                        top_map.insert(k, v);
                    }
                } else {
                    ctx.local_stack.push(LocalFrame::from_map(caps));
                    // A capture frame, not a call frame (see
                    // `in_process_block_scope`).
                    let g = self.next_frame_gen();
                    self.loop_frame_gens.insert(g);
                    ctx.local_gen_stack.push(g);
                }
            }
        }
        let collections: HashSet<String> = ctx
            .local_dyn
            .iter()
            .chain(ctx.formal_dyn.iter())
            .flat_map(|frame| frame.iter().map(|(_, key)| key))
            .filter(|key| key.starts_with('@'))
            .chain(ctx.queue_frame_saves.iter().flatten().filter_map(|(_, s)| s.owner.as_ref()))
            .cloned()
            .collect();
        // Index the child under every activation it holds, for the sibling
        // write broadcast in `run_scheduled_process_inner`.
        for &g in &ctx.local_gen_stack {
            self.fork_gen_pids.entry(g).or_default().insert(pid);
        }
        self.fork_pid_gens.insert(pid, ctx.local_gen_stack.clone());
        if !collections.is_empty() {
            for key in &collections {
                *self.fork_capture_refs.entry(key.clone()).or_default() += 1;
            }
            self.fork_collection_captures.insert(pid, collections);
        }
        let trivial = ctx.this_stack.is_empty()
            && ctx.local_stack.is_empty()
            && ctx.class_context_stack.is_empty()
            && ctx.cg_this.is_none()
            && ctx.return_value.is_none()
            && !ctx.break_flag
            && !ctx.continue_flag
            && !ctx.return_flag
            && ctx.local_dyn.is_empty()
            && ctx.static_local_syncs.is_empty()
            && ctx.method_local_base.is_empty();
        if trivial {
            self.process_contexts.remove(&pid);
        } else {
            // §9.3.2 baseline: snapshot the child's local frames as forked so
            // `propagate_fork_locals_to_parent` can merge only the keys the
            // child later WRITES (value changes), not keys it merely inherited
            // (which the parent may have modified in the meantime — e.g. a
            // mailbox-get delivery into `phase` while this child runs).
            self.fork_baselines
                .insert(pid, Arc::new(ctx.local_stack.clone()));
            self.insert_fork_signal_captures(pid, signal_caps);
            self.process_contexts.insert(pid, ctx);
        }
    }

    /// Record a non-empty captured-signal list for fork child `pid` and index
    /// each name in `fork_signal_capture_pids`.
    pub(in crate::compiler::simulator) fn insert_fork_signal_captures(
        &mut self,
        pid: usize,
        signal_caps: Vec<String>,
    ) {
        if signal_caps.is_empty() {
            return;
        }
        for name in &signal_caps {
            self.fork_signal_capture_pids
                .entry(name.clone())
                .or_default()
                .push(pid);
        }
        self.fork_signal_captures.insert(pid, signal_caps);
    }

    /// Remove `pid`'s captured-signal record and unlink it from `fork_signal_capture_pids`.
    pub(in crate::compiler::simulator) fn remove_fork_signal_captures(&mut self, pid: usize) {
        let Some(caps) = self.fork_signal_captures.remove(&pid) else {
            return;
        };
        for name in caps {
            if let Some(pids) = self.fork_signal_capture_pids.get_mut(&name) {
                if let Some(pos) = pids.iter().position(|&p| p == pid) {
                    pids.swap_remove(pos);
                }
                if pids.is_empty() {
                    self.fork_signal_capture_pids.remove(&name);
                }
            }
        }
    }

    /// Rebuild `fork_signal_capture_pids` from `fork_signal_captures` after restore.
    pub(in crate::compiler::simulator) fn rebuild_fork_signal_capture_index(&mut self) {
        self.fork_signal_capture_pids.clear();
        for (&pid, caps) in &self.fork_signal_captures {
            for name in caps {
                self.fork_signal_capture_pids
                    .entry(name.clone())
                    .or_default()
                    .push(pid);
            }
        }
    }

    /// Push live values of shared enclosing-scope frame locals from the
    /// currently-running parent activation into any parked fork descendants
    /// that share both the frame generation and the lexical block scope.
    /// Called before parking/switching away from the parent or exiting a loop/
    /// block scope so nested child reads see live enclosing automatic values
    /// while distinct per-fork / per-iteration declarations stay isolated.
    pub(in crate::compiler::simulator) fn sync_parent_frames_to_fork_children(&mut self) {
        if self.fork_gen_pids.is_empty() || self.local_stack.is_empty() {
            return;
        }
        let parent_pid = self.current_pid;
        // §6.21, §9.3.2: only a live descendant shares this process's frames.
        // Without a child there is none, and the walk below would look at
        // every fork child of the design that has a frame in common with it.
        if !self.has_direct_children(parent_pid) {
            return;
        }
        let needs_wait_check = !self.condition_waiters.is_empty();
        let mut written = Vec::new();
        let mut vif_changed_pids = Vec::new();
        let mut visits = 0;
        let local_stack = &self.local_stack;
        let local_iface_aliases = &self.local_iface_aliases;
        let local_gen_stack = &self.local_gen_stack;
        let block_scope_saves = &self.block_scope_saves;
        let fork_gen_pids = &self.fork_gen_pids;
        let fork_local_scopes = &self.fork_local_scopes;
        let process_parents = &self.process_parents;
        let process_contexts = &mut self.process_contexts;
        let fork_baselines = &mut self.fork_baselines;
        let is_anc = |mut pid: usize| -> bool {
            for _ in 0..100_000 {
                let Some(&p) = process_parents.get(&pid) else {
                    return false;
                };
                if p == parent_pid {
                    return true;
                }
                if p == pid {
                    return false;
                }
                pid = p;
            }
            false
        };
        let parent_base_scopes = fork_local_scopes.get(&parent_pid);
        for (i, frame) in local_stack.iter().enumerate() {
            let Some(&g) = local_gen_stack.get(i) else {
                continue;
            };
            let Some(pids) = fork_gen_pids.get(&g) else {
                continue;
            };
            visits += pids.len() as u64;
            for &child_pid in pids {
                if child_pid == parent_pid || !is_anc(child_pid) {
                    continue;
                }
                let Some(other) = process_contexts.get_mut(&child_pid) else {
                    continue;
                };
                if other.local_gen_stack.get(i) != Some(&g) {
                    continue;
                }
                let Some(other_frame) = other.local_stack.get(i) else {
                    continue;
                };
                if let Some(Some(parent_vifs)) = local_iface_aliases.get(i) {
                    let needs_sync = match other
                        .local_iface_aliases
                        .get(i)
                        .and_then(Option::as_deref)
                    {
                        Some(other_vifs) => parent_vifs.bindings != other_vifs.bindings,
                        None => !parent_vifs.bindings.is_empty(),
                    };
                    if needs_sync {
                        if let Some(other_vifs) = other.local_iface_aliases.get_mut(i) {
                            let mut changed_vifs = Vec::new();
                            if let Some(ov) = other_vifs.as_deref() {
                                for (k, v) in &parent_vifs.bindings {
                                    if ov.bindings.get(k) != Some(v) {
                                        changed_vifs.push(k.clone());
                                    }
                                }
                                for k in ov.bindings.keys() {
                                    if !parent_vifs.bindings.contains_key(k) {
                                        changed_vifs.push(k.clone());
                                    }
                                }
                            } else {
                                changed_vifs.extend(parent_vifs.bindings.keys().cloned());
                            }
                            *other_vifs = Some(parent_vifs.clone());
                            if needs_wait_check && !changed_vifs.is_empty() {
                                written.extend(changed_vifs);
                                vif_changed_pids.push(child_pid);
                            }
                        }
                    }
                }
                if LocalFrame::ptr_eq(frame, other_frame) {
                    continue;
                }
                let other_base_scopes = fork_local_scopes.get(&child_pid);
                let mut base_updates: Vec<(&str, &Value)> = Vec::new();
                for (k, parent_val) in frame {
                    let parent_scope = Self::lookup_fork_local_scope(
                        parent_base_scopes,
                        block_scope_saves,
                        g,
                        k,
                    );
                    let other_scope = Self::lookup_fork_local_scope(
                        other_base_scopes,
                        &other.block_scope_saves,
                        g,
                        k,
                    );
                    if parent_scope == other_scope
                        && !Self::block_declares(&other.block_scope_saves, g, k)
                        && let Some(slot) = other_frame.get(k)
                        && slot != parent_val
                    {
                        base_updates.push((k.as_str(), parent_val));
                    }
                }
                if !base_updates.is_empty() {
                    let aligned_with_base = fork_baselines
                        .get(&child_pid)
                        .and_then(|b| b.get(i))
                        .is_some_and(|bf| LocalFrame::ptr_eq(&other.local_stack[i], bf));
                    let cf = other.local_stack[i].make_mut();
                    for &(k, v) in &base_updates {
                        if let Some(slot) = cf.get_mut(k) {
                            *slot = v.clone();
                            if needs_wait_check {
                                written.push(k.to_owned());
                            }
                        }
                    }
                    if let Some(base) = fork_baselines.get_mut(&child_pid) {
                        if aligned_with_base {
                            // Keep child frame and baseline CoW-shared so
                            // `diff_fork_writes`/`merge_fork_writes` stay O(1).
                            Arc::make_mut(base)[i] = other.local_stack[i].clone();
                        } else if let Some(bf) = Arc::make_mut(base).get_mut(i) {
                            let bf_map = bf.make_mut();
                            for (k, v) in base_updates {
                                if let Some(b) = bf_map.get_mut(k) {
                                    *b = v.clone();
                                }
                            }
                        }
                    }
                }
            }
        }
        self.fork_sync_visits += visits;
        if !written.is_empty() {
            self.promote_condition_waiters_for_names(&written);
        }
        for pid in vif_changed_pids {
            if self.condition_waiters.contains_pid(pid) {
                self.unindex_cond_waiter(pid);
                self.cond_waiter_gate.insert(pid, None);
            }
        }
    }

    /// Track lexical declarations separately from flattened frame slots.
    pub(super) fn overlay_fork_local_scopes(
        scopes: &mut HashMap<u64, HashMap<String, u64>>,
        blocks: &[BlockScopeSave],
    ) {
        for block in blocks {
            for name in &block.declared_names {
                scopes.entry(block.frame_gen).or_default()
                    .insert(name.clone(), block.scope_gen);
            }
        }
    }

    /// Zero-allocation lookup matching `overlay_fork_local_scopes` (#1778).
    #[inline]
    pub(in crate::compiler::simulator) fn lookup_fork_local_scope(
        base_scopes: Option<&HashMap<u64, HashMap<String, u64>>>,
        blocks: &[BlockScopeSave],
        f_gen: u64,
        key: &str,
    ) -> Option<u64> {
        for block in blocks.iter().rev() {
            if block.frame_gen == f_gen && block.declared_names.iter().any(|n| n == key) {
                return Some(block.scope_gen);
            }
        }
        base_scopes
            .and_then(|sc| sc.get(&f_gen))
            .and_then(|m| m.get(key))
            .copied()
    }

    /// Single-pass diff of `child_frames` against `baseline` (#1778).
    /// Returns `(parent_writes, sibling_writes)` where each entry is
    /// `(frame_idx, key, new_value)`. Uses lockstep zip iteration when frame
    /// lengths match (the common case) so unchanged keys incur zero hashes and
    /// zero `block_declares` scans.
    pub(super) fn diff_fork_writes(
        child_frames: &[LocalFrame],
        child_gens: &[u64],
        baseline: &[LocalFrame],
        private: &dyn Fn(u64, &str) -> bool,
    ) -> (Vec<(usize, String, Value)>, Vec<(usize, String, Value)>) {
        let mut parent_writes = Vec::new();
        let mut sibling_writes = Vec::new();
        for (i, cf) in child_frames.iter().enumerate() {
            if cf.is_empty() {
                continue;
            }
            let bf = baseline.get(i);
            if let Some(bf) = bf
                && LocalFrame::ptr_eq(cf, bf)
            {
                continue;
            }
            let g = child_gens.get(i).copied().unwrap_or(0);
            if let Some(bf) = bf.filter(|f| f.len() == cf.len()) {
                let mut paired = true;
                for ((k, v), (bk, bv)) in cf.iter().zip(bf.iter()) {
                    if k != bk {
                        paired = false;
                        break;
                    }
                    if v != bv && !private(g, k) {
                        parent_writes.push((i, k.clone(), v.clone()));
                        sibling_writes.push((i, k.clone(), v.clone()));
                    }
                }
                if paired {
                    continue;
                }
                // Key order diverged; truncate partial entries from this frame
                // and fall through to the keyed scan below.
                parent_writes.retain(|(fi, _, _)| *fi != i);
                sibling_writes.retain(|(fi, _, _)| *fi != i);
            }
            for (k, v) in cf {
                match bf.and_then(|f| f.get(k)) {
                    Some(old) => {
                        if old != v && !private(g, k) {
                            parent_writes.push((i, k.clone(), v.clone()));
                            sibling_writes.push((i, k.clone(), v.clone()));
                        }
                    }
                    None => {
                        if !private(g, k) {
                            parent_writes.push((i, k.clone(), v.clone()));
                        }
                    }
                }
            }
        }
        (parent_writes, sibling_writes)
    }

    /// Apply a sparse list of `(frame_idx, key, val)` updates to `parent_frames`
    /// where activations match (#1778).
    pub(super) fn apply_fork_writes_sparse(
        parent_frames: &mut [LocalFrame],
        parent_gens: &[u64],
        child_gens: &[u64],
        writes: &[(usize, String, Value)],
    ) -> Vec<String> {
        let mut propagated = Vec::new();
        for (i, k, v) in writes {
            if parent_gens.get(*i).copied() != child_gens.get(*i).copied() {
                continue;
            }
            if parent_frames
                .get(*i)
                .and_then(|f| f.get(k))
                .is_some_and(|slot| slot != v)
                && let Some(slot) = parent_frames[*i].make_mut().get_mut(k)
            {
                *slot = v.clone();
                note_store_write(name_key(k));
                propagated.push(k.clone());
            }
        }
        propagated
    }

    /// Merge a fork child's local-frame writes into a parent's `local_stack`.
    ///
    /// §9.3.2 baseline: only the keys the child WROTE (its value now differs
    /// from the fork-time snapshot) are propagated — a key it merely
    /// inherited unchanged must NOT clobber a value the parent modified
    /// after the fork (e.g. a mailbox-get delivery into `phase` while this
    /// child ran). If no baseline survived, fall back to the legacy
    /// whole-frame merge so the §9.3.2 write-visibility guarantee still
    /// holds. Only keys that exist in the parent's frame are propagated (a
    /// key the child declared itself, like a loop-local, is child-private).
    /// Write a fork child's changed locals back into the parent's frames.
    /// `parent_gens` / `child_gens` are the `local_gen_stack`s of the parent
    /// (the frame set it owns *right now*) and the child (the frame set it
    /// inherited at fork time). For slot index `i` we only propagate when the
    /// two generations agree: slot `i` in the parent must still be the very
    /// activation the child forked from. A fork child that outlives its
    /// creating method and keeps writing its *stale* automatic locals must not
    /// clobber the unrelated activation that now occupies the same slot
    /// (regression 3627: an alpha reader orphaned by `join_any` kept overwriting
    /// beta's `count` with its own stale value).
    /// Returns the names of keys actually propagated (child value differs
    /// from both baseline and parent, so a real write landed). The caller
    /// uses this to promote parked condition waiters that read those names.
    /// `baseline` is what the child last published or was given (see
    /// `sync_fork_baseline`), so a write back to the fork-time value counts.
    pub(in crate::compiler::simulator) fn merge_fork_writes(
        parent_frames: &mut [LocalFrame],
        parent_gens: &[u64],
        child_frames: &[LocalFrame],
        child_gens: &[u64],
        baseline: Option<&Vec<LocalFrame>>,
        private: &dyn Fn(u64, &str) -> bool,
    ) -> Vec<String> {
        let mut propagated = Vec::new();
        let n = parent_frames.len().min(child_frames.len());
        for i in 0..n {
            let g = child_gens.get(i).copied().unwrap_or(0);
            let same_activation = parent_gens.get(i).copied() == child_gens.get(i).copied();
            if !same_activation
                || child_frames[i].is_empty()
                || parent_frames[i].is_empty()
                || LocalFrame::ptr_eq(&parent_frames[i], &child_frames[i])
            {
                // Either slot `i` belongs to a different activation, one side
                // has no locals, or both share the exact unmodified frame.
                continue;
            }
            // The unchanged test first: nearly every inherited key is
            // unchanged, and it then needs no parent lookup.
            let base_frame = baseline.and_then(|b| b.get(i));
            if let Some(bf) = base_frame
                && LocalFrame::ptr_eq(&child_frames[i], bf)
            {
                continue;
            }
            // A frame whose keys were never inserted or removed since the
            // fork still has its baseline clone's layout, so the two iterate
            // in the same key order and pair up without a lookup. Any key
            // mismatch falls back to the keyed loop, which re-derives the
            // same writes (a repeated write is a no-op).
            if let Some(bf) = base_frame.filter(|f| f.len() == child_frames[i].len()) {
                let mut paired = true;
                for ((k, v), (bk, bv)) in child_frames[i].iter().zip(bf.iter()) {
                    if k != bk {
                        paired = false;
                        break;
                    }
                    if v == bv || private(g, k) {
                        continue;
                    }
                    if parent_frames[i].get(k).is_some_and(|slot| slot != v)
                        && let Some(slot) = parent_frames[i].make_mut().get_mut(k)
                    {
                        *slot = v.clone();
                        // A parked `wait` of the parent may read it.
                        note_store_write(name_key(k));
                        propagated.push(k.clone());
                    }
                }
                if paired {
                    continue;
                }
            }
            for (k, v) in &child_frames[i] {
                let inherited_unchanged = base_frame
                    .and_then(|f| f.get(k))
                    .is_some_and(|old| old == v);
                if inherited_unchanged || private(g, k) {
                    continue;
                }
                if parent_frames[i].get(k).is_some_and(|slot| slot != v)
                    && let Some(slot) = parent_frames[i].make_mut().get_mut(k)
                {
                    *slot = v.clone();
                    // A parked `wait` of the parent may read it.
                    note_store_write(name_key(k));
                    propagated.push(k.clone());
                }
            }
        }
        propagated
    }

    /// Whether one of the open `blocks` declared the variable of frame entry
    /// `key` (its bare name, or a leaf `name.member` / `name[i]` of an
    /// unpacked aggregate) into the frame of generation `g` (§6.21): the
    /// entry is then the block's variable, hiding the enclosing one of the
    /// same name.
    pub(in crate::compiler::simulator) fn block_declares(
        blocks: &[BlockScopeSave],
        g: u64,
        key: &str,
    ) -> bool {
        let names = |n: &String| {
            key.strip_prefix(n.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
        };
        !blocks.is_empty()
            && blocks
                .iter()
                .any(|b| b.frame_gen == g && b.declared_names.iter().any(names))
    }
}
