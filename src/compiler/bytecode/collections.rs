//! Collection methods, method handles and class-member collections.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    /// Lower an unselected module queue receiver whose storage is known at
    /// compile time. Class and subroutine-local queues use their own paths.
    pub(super) fn compile_module_queue_pop(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<RegId> {
        // Edge blocks already have explicit sensitivity and can mutate
        // the collection through the expression fallback. Combinational
        // compilation cannot infer dependencies from this operation.
        if !self.allow_expr_fallback || self.method_mode || !args.is_empty() {
            return None;
        }
        let (receiver, method) = match &func.kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() >= 2 => {
                let (last, rest) = h.path.split_last()?;
                if h.path.iter().any(|part| !part.selects.is_empty()) {
                    return None;
                }
                (rest, last.name.name.as_str())
            }
            ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                let ExprKind::Ident(h) = &expr.kind else {
                    return None;
                };
                if h.root.is_some() || h.path.iter().any(|part| !part.selects.is_empty()) {
                    return None;
                }
                (h.path.as_slice(), member.name.as_str())
            }
            _ => return None,
        };
        let front = match method {
            "pop_front" => true,
            "pop_back" => false,
            _ => return None,
        };
        let head = receiver.first()?.name.name.as_str();
        if self.local_var_regs.contains_key(head)
            || self.process_local_names.contains(head)
            || self.local_coll_names.contains(head)
        {
            return None;
        }
        let recv = receiver
            .iter()
            .map(|part| part.name.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let queue = self
            .scope_hint
            .as_ref()
            .map(|scope| cat_dot(scope, &recv))
            // Inlined queues are registered as dynamic collections even
            // when the elaborator has no separate queue entry for them.
            .filter(|name| self.is_dynamic_collection(name))
            .or_else(|| self.is_dynamic_collection(&recv).then_some(recv))?;
        let dest = self.alloc_reg();
        self.emit(Insn::QueuePop(
            dest,
            Box::new(Name(queue.into_boxed_str())),
            front,
        ));
        Some(dest)
    }

    /// Must an element STORE to this name avoid the dense array fast path?
    ///
    /// A dynamic array / queue element carries a signal TWIN, so
    /// `lookup_array_name` resolved it and the store wrote that id --- but a
    /// reader of the COLLECTION does not depend on it, so nothing was ever
    /// re-evaluated and readers silently served stale (or x) data. Bailing
    /// sends the enclosing block to the interpreter, whose `assign_value` /
    /// queued-lvalue NBA commit notify correctly --- the same route
    /// ASSOCIATIVE arrays already take just above. Static arrays keep the fast
    /// path: their element ids ARE what readers depend on.
    pub(super) fn collection_store_denied(&self, hier: &HierarchicalIdentifier) -> bool {
        let (Some(d), Some(q)) = (self.dynamic_arrays, self.queue_vars) else {
            return false;
        };
        let raw = Self::hier_raw_name(hier);
        if d.contains(&raw) || q.contains(&raw) {
            return true;
        }
        if let Some(scope) = self.scope_of(hier) {
            let qual = cat_dot(scope, &raw);
            if d.contains(&qual) || q.contains(&qual) {
                return true;
            }
        }
        hier.path
            .last()
            .is_some_and(|s| d.contains(&s.name.name) || q.contains(&s.name.name))
    }

    /// Is `name` (an `arrays` key) a dynamic array or queue?
    pub(super) fn is_dynamic_collection(&self, name: &str) -> bool {
        self.dynamic_arrays.is_some_and(|d| d.contains(name))
            || self.queue_vars.is_some_and(|q| q.contains(name))
    }

    /// Does this identifier name an associative array (in any of the spellings
    /// the lvalue paths try)?
    pub(super) fn is_assoc_target(&self, hier: &HierarchicalIdentifier) -> bool {
        let Some(m) = self.assoc_arrays else {
            return false;
        };
        let raw = Self::hier_raw_cow(hier);
        if m.contains_key(raw.as_ref()) {
            return true;
        }
        if let Some(scope) = self.scope_of(hier) {
            if with_dotted(scope, &raw, |k| m.contains_key(k)) {
                return true;
            }
        }
        hier.path
            .last()
            .is_some_and(|s| m.contains_key(&s.name.name))
    }

    pub(super) fn loop_collection_name<'b>(&self, e: &'b Expression) -> Option<&'b str> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let [seg] = h.path.as_slice() else {
            return None;
        };
        let name = seg.name.name.as_str();
        if h.root.is_some()
            || h.module_scoped
            || !seg.selects.is_empty()
            || !self.inlining_stack.is_empty()
            || self.local_var_regs.contains_key(name)
            || self.local_coll_names.contains(name)
            || self.local_var_array.contains_key(name)
            || self.local_array_regs.contains_key(name)
            || self.method_frame_formal_names.contains(name)
        {
            return None;
        }
        Some(name)
    }

    /// §8.9, §12.7.3: a static queue or dynamic array has an integer
    /// iteration index. A bare name lets the VM resolve the store from
    /// the instance or static method's current specialization.
    fn static_sequence<'e>(&self, expr: &'e Expression) -> Option<&'e str> {
        let name = self.loop_collection_name(expr)?;
        if !self.static_coll_member_names.contains(name) {
            return None;
        }
        let cd = self.classes?.get(self.method_class.as_ref()?)?;
        cd.static_collections
            .iter()
            .any(|(n, assoc, _)| n == name && !assoc)
            .then_some(name)
    }

    // Use the declaration that allocated the live local store, so a
    // rolled-back block cannot leave stale type information behind.
    fn local_sequence_class(&self, key: &str) -> Option<String> {
        use crate::ast::{stmt::StatementKind, types::DataType};
        let local = Self::split_local_coll_key(key)?;
        let dt = self.insns.iter().rev().find_map(|op| {
            let Insn::InitLocalColl(init) = op else { return None };
            let StatementKind::VarDecl { data_type, declarators, .. } = &init.0.kind
                else { return None };
            declarators.iter().any(|d| d.name.name == local).then_some(data_type)
        })?;
        let DataType::TypeReference { name, dimensions, type_args, .. } = dt else { return None };
        if !name.scopes.is_empty() || !dimensions.is_empty() || !type_args.is_empty()
            || !self.classes?.contains_key(&name.name.name) {
            return None;
        }
        Some(name.name.name.clone())
    }

    /// §10.10: only copy flat handle queues of the same class. A newly
    /// declared local cannot alias an instance queue, so no snapshot is needed.
    pub(super) fn concat_member_queues(&self, lhs: &Expression, parts: &[Expression]) -> Option<Insn> {
        let key = self.local_coll_lhs_key(lhs)?;
        let elem = self.local_sequence_class(&key)?;
        let owner = self.method_class.as_deref()?;
        let cd = self.classes?.get(owner)?;
        let members = self.handle_member_type_map(owner)?;
        let mut sources = Vec::with_capacity(parts.len());
        for part in parts {
            let src = self.loop_collection_name(part)?;
            if !self.coll_elem_member_names.contains(src)
                || !cd.queue_property_names.contains(src)
                || cd.static_properties.contains(src)
                || cd.prop_coll_shapes.contains_key(src)
                || members.get(src) != Some(&elem) {
                return None;
            }
            sources.push(Name(src.into()));
        }
        let dst = Name(Self::split_local_coll_key(&key)?.into());
        Some(Insn::ConcatMemberQueues(Box::new((dst, sources))))
    }

    fn loop_index(&self, e: &Expression, store: &str) -> Option<RegId> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let [seg] = h.path.as_slice() else {
            return None;
        };
        if h.root.is_some() || !seg.selects.is_empty() {
            return None;
        }
        let reg = self.local_var_regs.get(&seg.name.name)?.0;
        self.loop_indices
            .iter()
            .any(|(key, r)| key == store && *r == reg)
            .then_some(reg)
    }

    pub(super) fn compile_row_load(&mut self, e: &Expression) -> Option<RegId> {
        let ExprKind::Index { expr, index: j } = &e.kind else {
            return None;
        };
        let ExprKind::Index { expr, index: i } = &expr.kind else {
            return None;
        };
        let name = self.loop_collection_name(expr)?;
        if *self.matrix_members.get(name)? {
            return None;
        }
        let row = self.loop_index(i, name)?;
        let idx = self.loop_index(j, name)?;
        if !self
            .loop_indices
            .windows(2)
            .any(|pair| pair[0].1 == row && pair[1].1 == idx)
        {
            return None;
        }
        let dest = self.alloc_reg();
        let mut load = LoadCollElemData::boxed(dest, 0, name.into(), idx);
        load.row = Some(row);
        self.emit(Insn::LoadCollElem(load));
        Some(dest)
    }

    pub(super) fn loop_projection(&self, e: &Expression) -> Option<(String, bool)> {
        let ExprKind::MemberAccess(m) = &e.kind else {
            return None;
        };
        let ExprKind::Index { expr, index } = &m.expr.kind else {
            return None;
        };
        let name = self.loop_collection_name(expr)?;
        let (store, packed, fields) = self.loop_fields.get(name)?;
        if m.scoped || !fields.contains(&m.member.name) || self.loop_index(index, store).is_none() {
            return None;
        }
        Some((store.clone(), *packed))
    }

    /// class-perf Step 9d: compile `foreach (m[k])` / `foreach (this.m[k])`
    /// / `foreach (obj.m[k])` — a class member collection iterable via the
    /// 9b element-access machinery — as a REAL bytecode loop:
    ///
    /// ```text
    ///   ForeachKeys(slot, handle_reg, member)      // key snapshot (Values)
    /// top:
    ///   pos = 0 (hoisted by the caller shape below)
    ///   ForeachNext(ok, slot, var_reg)             // pop next key → var
    ///   BranchIfFalse(ok, end)
    ///   <body>
    ///   Jump(top)
    /// end:
    /// ```
    ///
    /// `continue` patches to the ForeachNext (the var advance IS the loop
    /// head); `break` patches past the exit branch. The loop var is bound
    /// to a VM register inserted into `local_var_regs` for the loop's
    /// duration (outer binding saved/restored, like the For arm's loop
    /// vars) with `reg_var_loop_depth` raised so no body statement can
    /// fall back to AST and mis-read the register as a signal.
    ///
    /// Returns `Some(false)` when the shape is ADMITTED but any part fails
    /// to lower (all-or-nothing: the whole method falls back to the AST
    /// interpreter), `Some(true)` on success, `None` when the shape does
    /// not belong to this arm (callers keep their existing paths).
    ///
    /// Byte-parity notes:
    /// * the key snapshot and each loop-var Value are produced by the
    ///   runtime ForeachKeys/ForeachNext exec arms using the interpreter's
    ///   OWN helpers (`array_iter_keys`, `assoc_index_width_for`, the sync
    ///   foreach's key→Value conversion) — identical iteration set,
    ///   ordering, widths and signedness.
    /// * the body may MUTATE the collection; the interpreter's sync foreach
    ///   also materializes once at entry (the `ForeachTail` walker carries
    ///   the frozen `keys` vector), so a snapshot matches. Only a body
    ///   that SUSPENDS (a wait) can observe the live-size re-check of the
    ///   blocking-unroll path — impossible here (method mode has no waits;
    ///   a task call would defect to AST with the whole method).
    /// * a null dotted receiver resolves no store → NO iterations,
    ///   matching the interpreter's `expr_assoc_name` fall-through.
    /// * the loop var has NO interpreter storage; body statements that
    ///   cannot compile are what force the all-or-nothing fallback, so
    ///   register-only visibility is sound.
    pub(super) fn try_compile_member_foreach(
        &mut self,
        array: &crate::ast::expr::Expression,
        vars: &[Option<crate::ast::Identifier>],
        body: &crate::ast::stmt::Statement,
    ) -> Option<bool> {
        if let [Some(i), Some(j)] = vars
            && self.method_mode
        {
            let name = self.loop_collection_name(array)?;
            let fixed = *self.matrix_members.get(name)?;
            if i.name == j.name {
                return None;
            }
            let store = if fixed {
                format!("\0fixed:{name}")
            } else {
                name.to_string()
            };
            return self.emit_member_loop(
                &store,
                0,
                true,
                i.name.clone(),
                Some(&j.name),
                None,
                body,
            );
        }
        let var = match vars {
            [Some(v)] => v.name.clone(),
            _ => return None,
        };
        // The iterable must be exactly a member-collection element-access
        // receiver (bare member / `this.member` / `obj.member`), with the
        // same collision exclusions as the 9b element reads.
        if let Some(name) = self.static_sequence(array) {
            return self.emit_member_loop(name, 0, true, var, None, None, body);
        }
        let (coll, bare, base_expr) = self.member_coll_elem_target(array).or_else(|| {
            let name=self.loop_collection_name(array)?;
            self.loop_fields.get(name).map(|(store,..)|(store.clone(),true,None))
                .or_else(||self.static_coll_member_names.contains(name).then(||(format!("\0static:{name}"),true,None)))
        }).or_else(|| {
            let (name, shape) = self.bare_struct_collection(array)?;
            matches!(shape.storage, CellStorage::Assoc | CellStorage::Sequence)
                .then_some((name, true, None))
        })?;
        // Method mode only; module-level foreach keeps its interpreter paths.
        if !self.method_mode {
            return None;
        }
        // break/continue inside the body are exactly what the REAL loop
        // machinery below supports — do not decline them (unlike the
        // unrolled local-array arm). Body statements that cannot lower
        // fail the loop compile (all-or-nothing) below.
        let _ = body;

        // Dotted receiver: the handle register must be live before the
        // ForeachKeys insn. Bare receivers use the sentinel handle 0.
        let handle_reg = if bare {
            0
        } else {
            let inner = base_expr.clone().expect("dotted base present");
            match self.method_member_handle_reg(&inner) {
                Some(r) => r,
                None => self.compile_expr(&inner, 0)?,
            }
        };

        // Only one-dimensional queues and dynamic arrays use the local
        // collection marker. Both have an int index, including when a
        // statement inside the loop must carry that index to its frame.
        let dense = Self::split_local_coll_key(&coll).is_some()
            || self
                .coll_owner_class(base_expr.as_ref())
                .and_then(|cls| self.method_admission.as_ref()?.instance_colls.get(&cls))
                .is_some_and(|colls| colls.dense.contains(&coll));
        self.emit_member_loop(&coll, handle_reg, dense, var, None, None, body)
    }

    fn emit_member_loop(
        &mut self,
        coll: &str,
        handle_reg: RegId,
        dense: bool,
        var: String,
        inner: Option<&String>,
        row: Option<RegId>,
        body: &Statement,
    ) -> Option<bool> {
        // Allocate the runtime key slot (an ARENA index, not a register)
        // and the loop var / ok registers. The per-slot position cursor
        // lives IN the arena entry — no register needed.
        let slot = self.next_foreach_slot();
        let var_reg = self.alloc_reg();
        let ok = self.alloc_reg();
        // A queue or dynamic array index is an `int` (`foreach_key_type`);
        // typed, a statement fallback in the body can carry it.
        if dense {
            self.local_kinds.insert(
                var_reg,
                LocalKind::Int {
                    width: 32,
                    signed: true,
                    two_state: true,
                },
            );
        }

        // Bind the loop var BEFORE the key materialization: the snapshot
        // conversion only stores into the var register, but body reads of
        // the var must resolve through local_var_regs for the whole loop.
        let saved_local = self.local_var_regs.insert(var.clone(), (var_reg, 0));
        self.reg_var_loop_depth += 1;

        let mut keys = ForeachKeysData::boxed(slot, handle_reg, coll.into());
        keys.row = row;
        self.emit(Insn::ForeachKeys(keys));
        let top = self.insns.len() as u32;
        self.emit(Insn::ForeachNext(ok, slot, var_reg));
        let br = self.insns.len();
        self.emit(Insn::BranchIfFalse(ok, 0));

        // §12.7.3: break exits the entire foreach. Continue advances the innermost index.
        if row.is_none() {
            self.loop_break_patches.push(Vec::new());
        }
        self.loop_continue_patches.push(Vec::new());
        self.loop_indices.push((coll.to_owned(), var_reg));
        let body_ok = if let Some(j) = inner {
            self.emit_member_loop(
                coll,
                handle_reg,
                dense,
                j.clone(),
                None,
                Some(var_reg),
                body,
            ) == Some(true)
        } else {
            self.compile_stmt(body)
        };
        self.loop_indices.pop();
        let cont_patches = self.loop_continue_patches.pop();
        let brk_patches = if row.is_none() {
            self.loop_break_patches.pop()
        } else {
            None
        };
        if !body_ok {
            // Undo the loop var binding and the depth guard before the
            // all-or-nothing failure propagates.
            match saved_local {
                Some(b) => {
                    self.local_var_regs.insert(var.clone(), b);
                }
                None => {
                    self.local_var_regs.remove(&var);
                }
            }
            self.reg_var_loop_depth -= 1;
            self.bail("Foreach_member_body");
            return Some(false);
        }
        self.emit(Insn::Jump(top));
        let end = self.insns.len() as u32;
        if let Insn::BranchIfFalse(reg, _) = self.insns[br] {
            self.insns[br] = Insn::BranchIfFalse(reg, end);
        }
        // `continue` → the loop head (ForeachNext advances the position).
        if let Some(patches) = cont_patches {
            for idx in patches {
                self.insns[idx] = Insn::Jump(top);
            }
        }
        // `break` → past the exit branch.
        if let Some(patches) = brk_patches {
            for idx in patches {
                self.insns[idx] = Insn::Jump(end);
            }
        }

        // Restore the outer loop var binding and the depth guard.
        match saved_local {
            Some(b) => {
                self.local_var_regs.insert(var, b);
            }
            None => {
                self.local_var_regs.remove(&var);
            }
        }
        self.reg_var_loop_depth -= 1;
        Some(true)
    }

    /// Mint the next runtime key-slot index for a compiled foreach. The
    /// arena lives on the Simulator (swapped per method run so nested
    /// compiled calls never clobber an outer loop's keys); the compiler
    /// only hands out consecutive indices.
    fn next_foreach_slot(&mut self) -> u32 {
        let n = self.foreach_slot_count;
        self.foreach_slot_count += 1;
        n
    }

    pub(super) fn stmt_kind_label(stmt: &Statement) -> &'static str {
        match &stmt.kind {
            StatementKind::Null => "Stmt_Null",
            StatementKind::NonblockingAssign { .. } => "Stmt_Nba",
            StatementKind::BlockingAssign { .. } => "Stmt_Blk",
            StatementKind::If { .. } => "Stmt_If",
            StatementKind::Case { .. } => "Stmt_Case",
            StatementKind::SeqBlock { .. } => "Stmt_SeqBlock",
            StatementKind::ParBlock { .. } => "Stmt_ParBlock",
            StatementKind::Expr(_) => "Stmt_Expr",
            StatementKind::For { .. } => "Stmt_For",
            StatementKind::Foreach { .. } => "Stmt_Foreach",
            StatementKind::While { .. } => "Stmt_While",
            StatementKind::DoWhile { .. } => "Stmt_DoWhile",
            StatementKind::Repeat { .. } => "Stmt_Repeat",
            StatementKind::Forever { .. } => "Stmt_Forever",
            StatementKind::TimingControl { .. } => "Stmt_Timing",
            StatementKind::Wait { .. } => "Stmt_Wait",
            StatementKind::Assertion(_) => "Stmt_Assertion",
            StatementKind::VarDecl { .. } | StatementKind::ParamDecl { .. } => "Stmt_VarDecl",
            _ => "Stmt_other",
        }
    }

    /// Register holding `hier` when it names a block-local variable.
    pub(super) fn local_var_reg_of(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<(RegId, u32)> {
        // §11.13: a free identifier of a design-element `let` body binds in
        // the let's declaring scope; no block local shadows it here.
        if hier.module_scoped || self.local_var_regs.is_empty() || hier.path.len() != 1 {
            return None;
        }
        let seg = &hier.path[0];
        if !seg.selects.is_empty() {
            return None;
        }
        // A dotted name is normally a hierarchical reference and never a block
        // local — except for the instance-qualified spellings an inlined
        // function body uses for its OWN formals and result, which
        // `compile_pure_call` binds explicitly. `local_var_regs` holds only
        // names this compiler bound, so a hit here is by construction one of
        // those, not a design signal that happens to be dotted.
        self.local_var_regs.get(&seg.name.name).copied()
    }

    /// §13.5.1, §7.10, §10.10: does a call pass an actual where the callee
    /// declares an unpacked-array formal? Every compiled call hands each
    /// actual to the interpreter's binder as the packed value of one
    /// register, which no unpacked array is: a collection literal arrived as
    /// its packed bits split into elements (`{"nop"}` as three one-byte
    /// strings) and a returned collection as an empty one. Such a call stays
    /// on the interpreter. The formal positions are those of the class that
    /// declares the method on the receiver's chain when the receiver's class
    /// is known (`this`, `super`, a typed handle, a class scope), else the
    /// union over every class, free function and task of that name.
    pub(super) fn call_has_coll_formal_actual(
        &self,
        func: &Expression,
        args: &[Expression],
    ) -> bool {
        let (class, method): (Option<String>, &str) = match &func.kind {
            ExprKind::MemberAccess(bx_member_access1) => {let (base, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                let class = match &base.kind {
                    ExprKind::This => self.method_class.clone(),
                    ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.len() == 1
                            && h.path[0].selects.is_empty()
                            && h.path[0].name.name == "super" =>
                    {
                        self.method_class_parent.clone()
                    }
                    ExprKind::Ident(h)
                        if h.root.is_none()
                            && h.path.len() == 1
                            && h.path[0].selects.is_empty()
                            && self.is_static_receiver(h.path[0].name.name.as_str()) =>
                    {
                        Some(h.path[0].name.name.clone())
                    }
                    _ => self.method_handle_chain_class(base),
                };
                (class, member.name.as_str())
            }
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let m = h.path[0].name.name.as_str();
                let class = self
                    .class_method_names
                    .contains(m)
                    .then(|| self.method_class.clone())
                    .flatten();
                (class, m)
            }
            ExprKind::Ident(h) if h.path.len() == 2 => (
                Some(h.path[0].name.name.clone()),
                h.path[1].name.name.as_str(),
            ),
            _ => return false,
        };
        self.coll_formal_actual(class.as_deref(), method, args.iter())
    }

    /// See `call_has_coll_formal_actual`: `class` is the receiver's declared
    /// class when known. An empty actual takes the formal's default; a named
    /// actual is checked whatever its position.
    pub(super) fn coll_formal_actual<'e>(
        &self,
        class: Option<&str>,
        method: &str,
        args: impl Iterator<Item = &'e Expression>,
    ) -> bool {
        let Some(admission) = self.method_admission.as_ref() else {
            return false;
        };
        // §7.2, §13.5.1. A different receiver can bind its own T to a
        // struct. Even without its specialization we know the return
        // type of a free function supplied as the actual.
        let struct_result = |arg: &Expression| {
            if self.method_mode
                && let ExprKind::Call(call) = &arg.kind
                && let ExprKind::Ident(h) = &call.func.kind
                && let [head] = h.path.as_slice()
                && let Some(f) = self.vif_functions.and_then(|fs| fs.get(&head.name.name))
            {
                return matches!(self.resolved_decl_type(&f.return_type, None),
                    crate::ast::types::DataType::Struct(su) if !su.packed);
            }
            false
        };
        let table = &admission.coll_formal_positions;
        if table.is_empty() && self.bound_struct_formals.is_empty() {
            return args.into_iter().any(struct_result);
        }
        let mut positions: HashSet<usize> = HashSet::default();
        match class
            .map(|c| c.split('#').next().unwrap_or(c))
            .filter(|c| admission.instance_fields.contains_key(*c))
        {
            Some(base) => {
                let mut cur = Some(base);
                let mut guard = 0;
                while let Some(c) = cur
                    && guard < 128
                {
                    let key = (c.to_string(), method.to_string());
                    if let Some(pos) = self.bound_struct_formals.get(&key) {
                        positions.extend(pos.iter().copied());
                    }
                    if let Some(pos) = table.get(&key) {
                        positions.extend(pos.iter().copied());
                    }
                    cur = admission.class_parents.get(c).map(|s| s.as_str());
                    guard += 1;
                }
            }
            None => {
                for ((_, m), pos) in table.iter().chain(&self.bound_struct_formals) {
                    if m == method {
                        positions.extend(pos.iter().copied());
                    }
                }
            }
        }
        if positions.is_empty() {
            return args.into_iter().any(struct_result);
        }
        args.enumerate().any(|(i, arg)| match &arg.kind {
            ExprKind::Empty => false,
            ExprKind::NamedArg(_bx_named_arg) => { true },
            // A forwarded frame argument retains its member bindings.
            _ => struct_result(arg) || (positions.contains(&i) && self.frame_formal_actual(arg).is_none()),
        })
    }

    /// class-perf row 2 (non-input formals): after a call whose args were
    /// marshalled into contiguous fresh slots, copy each slot that a bare
    /// register-backed LOCAL was marshalled from back into that local.
    /// For an input formal the slot still holds the marshalled value (a
    /// callee cannot touch the caller's register file), so the Move is
    /// value-neutral; for a non-input (output/inout/ref) formal the
    /// runtime's arg-temp drain writes the callee's final value into the
    /// slot and this Move lands it in the local — the same write the AST
    /// path performs on the actual after the epilogue.
    pub(super) fn emit_arg_slot_writeback(
        &mut self,
        args: &[Expression],
        arg_start: RegId,
        class_method: Option<(&str, &str)>,
    ) -> Option<()> {
        // The VM returns argument slots to register locals and fixed cells.
        // Keep other writable actuals on the AST path, which retains their
        // lvalue expression for the interpreter's argument binding.
        if let Some((rc, method)) = class_method {
            let Some(admission) = self.method_admission.as_ref() else {
                self.bail("method_writeback_metadata");
                return None;
            };
            // Non-input formal positions (output/inout/ref) that apply to
            // THIS call. Keyed by declaring class so one class's `get(output`
            // can't spuriously decline an un-related input-only `get`.
            // §6.18, §8.25.1: a class-scope receiver that names no class (a
            // typedef of one, a type parameter) is resolved only at run time,
            // so it takes the name-global rule too.
            let base = rc.split('#').next().unwrap_or(rc);
            let affected: Option<HashSet<usize>> = if rc == UNTYPED
                || !admission.instance_fields.contains_key(base)
            {
                // Unresolvable receiver: fall back to the conservative
                // name-global rule (union over every class that declares a
                // non-input formal for this method name).
                let any: HashSet<usize> = admission
                    .writeback_positions
                    .iter()
                    .filter(|((_, m), _)| m.as_str() == method)
                    .flat_map(|(_, pos)| pos.iter().copied())
                    .collect();
                if any.is_empty() { None } else { Some(any) }
            } else {
                // Resolved receiver: walk its superclass chain and union the
                // non-input positions of every class-or-ancestor that
                // declares `method`. A non-input formal an ancestor declares
                // is inherited, so this is conservative-safe.
                let mut acc: HashSet<usize> = HashSet::default();
                let mut cur = Some(base);
                let mut guard = 0;
                while let Some(c) = cur
                    && guard < 128
                {
                    if let Some(pos) = admission
                        .writeback_positions
                        .get(&(c.to_string(), method.to_string()))
                    {
                        acc.extend(pos.iter().copied());
                    }
                    cur = admission.class_parents.get(c).map(|s| s.as_str());
                    guard += 1;
                }
                if acc.is_empty() { None } else { Some(acc) }
            };
            if let Some(positions) = affected {
                for (i,a) in args.iter().enumerate().filter(|(i,_)|positions.contains(i)) {
                    if matches!(&a.kind, ExprKind::Ident(h) if self.local_var_reg_of(h).is_some()) {continue}
                    // §13.5.3: an output copies back to its destination on
                    // return. A ref port needs a live alias for the whole call.
                    if self.fixed_element(a).is_some()
                        && let Some(m) = self
                            .classes
                            .and_then(|classes| classes.get(base))
                            .and_then(|cd| cd.methods.get(method))
                        && let crate::ast::decl::ClassMethodKind::Task(task) = &m.kind
                        && task.ports.get(i).is_some_and(|p| {
                            p.direction == crate::ast::types::PortDirection::Output
                                && p.dimensions.is_empty()
                        })
                    {
                        self.emit_fixed_element(a, Some(arg_start + i as RegId))?;
                    } else {
                        self.bail("method_writeback_actual");
                        return None;
                    }
                }
            }
        }
        for (i, a) in args.iter().enumerate() {
            let ExprKind::Ident(h) = &a.kind else {
                continue;
            };
            let Some((src, _)) = self.local_var_reg_of(h) else {
                continue;
            };
            let slot = (arg_start as usize + i) as RegId;
            if slot != src {
                self.emit(Insn::Move(src, slot));
            }
        }
        Some(())
    }

    pub(super) fn method_instance_field_ok(&self, base: &Expression, member: &str) -> bool {
        let Some(class) = self.method_handle_chain_class(base) else {
            return false;
        };
        self.method_admission.as_ref().is_some_and(|admission| {
            admission
                .instance_fields
                .get(&class)
                .is_some_and(|fields| fields.contains(member))
        })
    }

    /// class-perf method-mode: a member read rooted at an ELEMENT of a
    /// class-handle member collection — `m[k].data`, `this.aa[k].field`,
    /// `obj.q[i].m`. The base is an Index whose indexed name is a class
    /// member collection storing HANDLE elements. It lowers in two steps that
    /// mirror the interpreter exactly: `compile_member_coll_elem_read` emits a
    /// `LoadCollElem` whose value IS the element's heap handle, then
    /// `LoadClassMember` reads `member` off that handle. Returns None for any
    /// non-method, non-class-element, or un-admitted shape (the enclosing
    /// statement keeps the AST path).
    pub(super) fn compile_member_handle_elem_member(
        &mut self,
        base: &crate::ast::expr::Expression,
        member: &str,
    ) -> Option<RegId> {
        use crate::ast::expr::ExprKind;
        if !self.method_mode {
            return None;
        }
        let ExprKind::Index {
            expr: coll_base,
            index,
        } = &base.kind
        else {
            return None;
        };
        // Resolve the indexed base to a class-member collection and its
        // element class (`handle_member_types[method_class][coll]` is the
        // STORED element type — Some iff the collection holds handles).
        let (coll, _bare, coll_recv) = self.member_coll_elem_target(coll_base)?;
        let elem_class = self.local_sequence_class(&coll).or_else(|| {
            let cls = self.coll_owner_class(coll_recv.as_ref())?;
            self.handle_member_type_map(&cls)?.get(coll.as_str()).cloned()
        })?;
        // The leaf must be an admitted instance field of the ELEMENT class
        // (statics / non-loadable / unadmitted members stay on the AST).
        if !self.method_admission.as_ref().is_some_and(|admission| {
            admission
                .instance_fields
                .get(&elem_class)
                .is_some_and(|fields| fields.contains(member))
        }) {
            return None;
        }
        // Lower `m[k]` to the element's heap-handle register, then read
        // `member` off it. `compile_member_coll_elem_read` takes the indexed
        // BASE (`Ident(m)`, not the whole Index expr) + index and yields the
        // element value (a class handle here).
        let handle_reg = self.compile_member_coll_elem_read(coll_base, index, 0)?;
        let dest = self.alloc_reg();
        let hint = self.member_slot_hint(Some(elem_class.as_str()), member);
        self.emit(Insn::LoadClassMember(ClassMemberData::boxed(
            dest,
            handle_reg,
            ClassMemberRef::new(member, hint),
        )));
        Some(dest)
    }

    /// Look up the static `ClassLayout` slot hint for `field` on `class`
    /// (`u16::MAX` when unknown or shadowed).
    #[inline]
    pub(super) fn member_slot_hint(&self, class: Option<&str>, field: &str) -> u16 {
        let Some(cls) = class else {
            return u16::MAX;
        };
        self.method_admission
            .as_deref()
            .and_then(|a| a.instance_field_slots.get(cls))
            .and_then(|m| m.get(field))
            .copied()
            .unwrap_or(u16::MAX)
    }

    /// class-perf method-mode: when `base` denotes the receiving object
    /// (`this`) or a method-local CLASS HANDLE, return the VM register whose
    /// value is that object's heap handle — the base register for
    /// LoadClassMember/StoreClassMember. `None` means `base` is not a
    /// method-mode handle (a signal, scalar local, struct — keep the
    /// pre-existing compile paths).
    /// The receiver-handle register for a member-access BASE in method mode,
    /// EMITTING the load when the base is a bare member:
    ///
    /// * `this` → the method's `this` register;
    /// * a handle local/arg → its register;
    /// * a BARE class member Ident → allocate a register and load
    ///   `this.<name>` into it — `m.f()` must dispatch on `this.m`, NOT on
    ///   `this` (a regression here silently dispatched the outer method on
    ///   the receiver itself and lost virtual overrides).
    ///
    /// `bare_member_names` is pre-filtered to loadable instance members
    /// (never statics/arrays/strings). Returns None for anything else; the
    /// caller falls back to `compile_expr(base, 0)` for chains (after the
    /// pure `method_handle_chain_ok` gate).
    pub(super) fn method_member_handle_reg(
        &mut self,
        base: &crate::ast::expr::Expression,
    ) -> Option<RegId> {
        if !self.method_mode {
            return None;
        }
        match &base.kind {
            crate::ast::expr::ExprKind::This => self.method_this_reg,
            crate::ast::expr::ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                if name == "this" {
                    return self.method_this_reg;
                }
                if self.method_handle_names.contains(name) {
                    return self.local_var_regs.get(name).map(|(r, _)| *r);
                }
                // The member must ALSO be class-typed: a bare integral
                // member is loadable as a VALUE but is not a dispatch
                // handle (see `member_class_names`).
                if self.bare_member_names.contains(name) && self.member_class_names.contains(name) {
                    let this = self.method_this_reg?;
                    let r = self.alloc_reg();
                    let hint = self.member_slot_hint(self.method_class.as_deref(), name);
                    self.emit(Insn::LoadClassMember(ClassMemberData::boxed(
                        r,
                        this,
                        ClassMemberRef::new(name, hint),
                    )));
                    return Some(r);
                }
                None
            }
            _ => None,
        }
    }

    /// Step 6: is `expr` a chain of class-handle reads rooted at `this` / a
    /// handle local / a bare member — i.e. can `compile_expr` lower it to a
    /// plain LoadClassMember sequence yielding a handle register? A chain
    /// element's member must pass the same shadow/safe test the rvalue arm
    /// applies (statics, enclosing-class members and non-loadable types
    /// refuse). This mirrors `method_member_handle_reg` but is PURE (no insn
    /// emission), so callers can test before committing to lowering.
    pub(super) fn method_handle_chain_ok(&self, expr: &crate::ast::expr::Expression) -> bool {
        if !self.method_mode {
            return false;
        }
        match &expr.kind {
            crate::ast::expr::ExprKind::This => true,
            crate::ast::expr::ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                if name == "this" {
                    return true;
                }
                // Chain roots: (a) a handle local/formal/result cell — always
                // class-typed by construction; (b) a bare member that is
                // BOTH bare-key loadable AND class-typed — an integral
                // member is a value, not a dispatch handle (see
                // `member_class_names`).
                self.method_handle_names.contains(name)
                    || (self.bare_member_names.contains(name)
                        && self.member_class_names.contains(name))
                    || self.static_member_names.contains(name)
            }
            crate::ast::expr::ExprKind::MemberAccess(bx_member_access2) => {let (inner, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                let m = member.name.as_str();
                let loadable =
                    !(self.class_shadow_names.contains(m) && !self.member_safe_names.contains(m));
                loadable && self.method_handle_chain_ok(inner)
            }
            crate::ast::expr::ExprKind::Index { .. } => {
                self.method_handle_chain_class(expr).is_some()
            }
            _ => false,
        }
    }

    /// class-perf Step 9e: the STATIC CLASS a handle chain rooted at
    /// `this` / a handle local / a bare member evaluates to — TYPED
    /// admission for DISPATCH receivers (`obj.meth()`) and collection
    /// receiver bases. Every MemberAccess link must be a class-typed
    /// member of the previous link's static class: the UNTYPED shadow
    /// check could not see other classes' members at all, so
    /// `m_cb.cnt.num()` admitted `cnt` (inner's ASSOC member) and lowered
    /// it to a garbage `LoadClassMember` "handle" (heartbeat regression:
    /// `uvm_heartbeat::remove` never deleted mc1). Handle
    /// formals/locals/result cells have no type here: they admit as
    /// single-hop roots (the UNTYPED marker) and CHAINS through them
    /// refuse — a conservative decline to the AST interpreter, never a
    /// wrong dispatch. The bare-member ROOT additionally keeps the
    /// bare-key-stability requirement (`bare_member_names`).
    /// §8.23: the class whose body a call to `method` binds to when the
    /// receiver's DECLARED class is `rc` and `method` is STATIC. A static
    /// method needs no object, so this is the legal dispatch for a call
    /// through a null handle (which has no dynamic class to dispatch on).
    /// `None` when no class on the declared chain declares `method` static.
    pub(super) fn declared_static_target(&self, rc: &str, method: &str) -> Option<String> {
        let adm = self.method_admission.as_ref()?;
        let mut cur = rc.split('#').next().unwrap_or(rc).to_string();
        for _ in 0..64 {
            if adm
                .static_methods
                .get(&cur)
                .is_some_and(|m| m.contains(method))
            {
                return Some(cur);
            }
            cur = adm.class_parents.get(&cur)?.clone();
        }
        None
    }

    pub(super) fn is_conditional(expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Paren(inner) => Self::is_conditional(inner),
            ExprKind::Conditional { .. } => true,
            _ => false,
        }
    }

    /// §11.4.11: does `expr` give a handle, as far as it shows? `null` and
    /// `this` do whatever the other arm of a conditional is.
    pub(super) fn yields_handle(&self, expr: &Expression) -> bool {
        match &expr.kind {
            ExprKind::Null | ExprKind::This => true,
            ExprKind::Paren(inner) => self.yields_handle(inner),
            ExprKind::Conditional {
                then_expr,
                else_expr,
                ..
            } => self.yields_handle(then_expr) || self.yields_handle(else_expr),
            _ => self.method_handle_chain_class(expr).is_some() || self.is_class_signal(expr),
        }
    }

    pub(super) fn is_class_signal(&self, expr: &Expression) -> bool {
        use crate::ast::types::DataType;

        let (Some(types), Some(classes)) = (self.var_decl_types, self.classes) else {
            return false;
        };
        if classes.is_empty() {
            return false;
        }
        if let ExprKind::Paren(inner) = &expr.kind {
            return self.is_class_signal(inner);
        }
        let ExprKind::Ident(h) = &expr.kind else {
            return false;
        };
        if h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return false;
        }
        let name = Self::hier_raw_name(h);
        let is_class = |key: &str| {
            let dt = types.get(key)?;
            let scope = key.rsplit_once('.').map(|(scope, _)| scope);
            let DataType::TypeReference { name, .. } = self.resolved_decl_type(dt, scope) else {
                return Some(false);
            };
            Some(classes.contains_key(&name.qualified()))
        };
        if h.root.is_none()
            && let Some(scope) = self.scope_hint.as_deref()
            && let Some(found) = super::with_dotted(scope, &name, is_class)
        {
            return found;
        }
        is_class(&name).or_else(|| {
            let top = self.top_module_name.as_deref()?;
            let bare = name.strip_prefix(top)?.strip_prefix('.')?;
            is_class(bare)
        }).unwrap_or(false)
    }

    pub(super) fn method_handle_chain_class(
        &self,
        expr: &crate::ast::expr::Expression,
    ) -> Option<String> {
        if !self.method_mode {
            return None;
        }
        match &expr.kind {
            crate::ast::expr::ExprKind::This => self.method_class.clone(),
            crate::ast::expr::ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                if name == "this" {
                    return self.method_class.clone();
                }
                // Handle locals/formals/result: a legal single-hop root.
                // class-perf P2: when the plan carried a DECLARED class for
                // the root (handle formal or class-typed local), chains
                // through it resolve STATICALLY — `sched.m_parent.get()`
                // walks `sched` -> its class -> `m_parent` -> that class.
                // Without a declared type the root stays UNTYPED and a
                // chain through it declines (conservative, as before).
                if let Some(cls) = self.method_handle_local_types.get(name) {
                    return Some(cls.clone());
                }
                if self.method_handle_names.contains(name) {
                    return Some(UNTYPED.to_string());
                }
                if self.static_member_names.contains(name) {
                    let cls = self.method_class.as_deref()?;
                    return self.handle_member_type_map(cls)?.get(name).cloned();
                }
                if self.bare_member_names.contains(name) {
                    // Step 9e: a COLLECTION member carries its ELEMENT class
                    // in handle_member_types (element-typed reads), but it is
                    // not a scalar handle member — a chain through it must
                    // decline, not dispatch on a collection store.
                    if self.coll_member_names.contains(name)
                        || self.static_coll_member_names.contains(name)
                        || self.coll_elem_member_names.contains(name)
                    {
                        return None;
                    }
                    let cls = self.method_class.as_deref()?;
                    return self.handle_member_type_map(cls)?.get(name).cloned();
                }
                None
            }
            // class-perf P2: a CALL result is typed when its callee
            // resolves to a known class return:
            //   * a method on a typed receiver chain — `g().self().lvl(x)`,
            //     the report macros' `uvm_get_report_object().
            //     uvm_get_report_object()` (the method's declared return
            //     class, from the plan's per-class member map);
            //   * a free function with a plain class return type
            //     (`uvm_get_report_object()`).
            crate::ast::expr::ExprKind::Call(bx_call) => {let func = &bx_call.func;
                if let crate::ast::expr::ExprKind::MemberAccess(bx_member_access3) = &func.kind
                {let (base, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                    let cur = self.method_handle_chain_class(base)?;
                    if cur == UNTYPED {
                        return None;
                    }
                    if self.coll_member_names.contains(member.name.as_str()) {
                        return None;
                    }
                    return self
                        .handle_member_type_map(&cur)?
                        .get(member.name.as_str())
                        .cloned();
                }
                let crate::ast::expr::ExprKind::Ident(h) = &func.kind else {
                    return None;
                };
                if h.root.is_some()
                    || h.path.is_empty()
                    || h.path.last().unwrap().selects.is_empty() == false
                {
                    return None;
                }
                // Package-qualified spellings (`uvm_pkg::uvm_get_report_object()`)
                // resolve by leaf against the plan's function table.
                let fname = h.path.last().unwrap().name.name.as_str();
                let fd = self.functions.as_ref()?.get(fname)?;
                if let crate::ast::types::DataType::TypeReference { name: tn, .. } = &fd.return_type
                    && !tn.name.name.contains('#')
                {
                    return Some(tn.name.name.clone());
                }
                None
            }
            crate::ast::expr::ExprKind::MemberAccess(bx_member_access4) => {let (inner, member) = (&bx_member_access4.expr, &bx_member_access4.member);
                let cur = self.method_handle_chain_class(inner)?;
                if cur == UNTYPED {
                    return None;
                }
                let mname = member.name.as_str();
                // Step 9e: collection members are not scalar handle links
                // (see the bare-member arm).
                if self.coll_member_names.contains(mname)
                    || self.static_coll_member_names.contains(mname)
                    || self.coll_elem_member_names.contains(mname)
                {
                    return None;
                }
                self.handle_member_type_map(&cur)?.get(mname).cloned()
            }
            // An ELEMENT of a member collection of handles (`p.contents[i]`,
            // `q[i]`) is typed by the collection's element class.
            crate::ast::expr::ExprKind::Index {
                expr: coll_base,
                index,
            } => {
                if matches!(index.kind, crate::ast::expr::ExprKind::Dollar) {
                    return None;
                }
                let (coll, _, recv) = self.member_coll_elem_target(coll_base)?;
                let owner = self.coll_owner_class(recv.as_ref())?;
                self.handle_member_type_map(&owner)?
                    .get(coll.as_str())
                    .cloned()
            }
            _ => None,
        }
    }

    /// class-perf Step 9b: lower a builtin-collection call on a class
    /// member collection to a `CallCollMethod`. `recv` is the receiver
    /// expression (a bare member Ident `q`, `this.q`, or a dotted chain
    /// `obj.coll`); `meth` is the builtin name; `args` the call's actuals.
    /// Returns `Some(dest_reg)` when admitted, `None` to keep the
    /// pre-existing paths (the caller falls through unchanged).
    ///
    /// Admission = arity gate + receiver gate. The METHOD list is exactly
    /// the builtins whose args are values (no ref-key write-backs, no with-
    /// clause iterators): `size`/`num`/`pop_front`/`pop_back` (0 args),
    /// `exists`/`delete`/`push_back`/`push_front` (1), `insert` (2).
    ///
    /// Receiver gate, two shapes:
    ///
    /// * BARE (`q.size()` — parse: MemberAccess{Ident(q), size}): the
    ///   runtime receiver IS `this`. The collection name must be an
    ///   instance collection (assoc/queue keys of the extends chain —
    ///   statics excluded here: dotted statics take a broken interpreter
    ///   path, so they stay AST in BOTH shapes) and must not be a block
    ///   local or signal (a local shadows the member; the compiled block
    ///   cannot see the local's storage). Runtime: `eval_builtin_method`
    ///   on the bare name re-runs the interpreter's own §8.10 rewrite
    ///   (`instance_assoc_member`), which also resolves param-bound
    ///   collections and per-spec static stores — parity by delegation.
    ///   The bare insn still carries the collection NAME (the builtin
    ///   dispatcher keys its store resolution on it); `bare == 1` tells
    ///   the exec arm to pass it straight through instead of resolving a
    ///   dotted receiver first.
    /// * DOTTED (`obj.coll.meth()` / `this.coll.meth()` — parse:
    ///   MemberAccess{MemberAccess{..}, meth}): `coll` must be an instance
    ///   collection name of the class chain AND the base must be a provably
    ///   class-typed chain (the rvalue-arm shadow/safe test — a non-class
    ///   base would change the funnel's meaning). Runtime:
    ///   `handle_collection_name(handle, coll)` mirrors the funnel's
    ///   `expr_assoc_name` receiver arm, then `eval_builtin_method` on the
    ///   scoped store. `this.q` / handle locals / members / chains are all
    ///   admitted — including the formerly BAILED `this.q.size()`.
    ///
    /// Note the AST builtin-name-collision paths that run BEFORE the
    /// member-collection dispatch are all class-name- or super-receiver-
    /// keyed (config_db statics, static methods, super calls, rand_mode,
    /// enum receivers) — none of them fires for a class member collection
    /// name, and the funnel's `expr_assoc_name`-gated member dispatch
    /// (`eval_call_inner`) routes the admitted shapes here byte-for-byte.
    pub(super) fn coll_call_receiver(
        func: &Expression,
    ) -> Option<(std::borrow::Cow<'_, Expression>, &str)> {
        use std::borrow::Cow;
        match &func.kind {
            ExprKind::MemberAccess(bx_member_access5) => { let (expr, member) = (&bx_member_access5.expr, &bx_member_access5.member); Some((Cow::Borrowed(expr), &member.name)) },
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() >= 2
                    && h.path.iter().all(|seg| seg.selects.is_empty()) =>
            {
                let mut recv = h.clone();
                recv.path.pop();
                Some((
                    Cow::Owned(Expression::new(ExprKind::Ident(Box::new(*recv)), func.span)),
                    &h.path.last()?.name.name,
                ))
            }
            _ => None,
        }
    }

    /// A collection count returns an int (§7.5.2, §7.9.1, §7.10.2).
    /// The type sets the width of other operands in a comparison (§11.8.1).
    pub(super) fn coll_count_return_type(
        &self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<(u32, bool)> {
        if !self.method_mode {
            return None;
        }
        if args.is_empty() && self.is_frame_array_size_call(func) {
            return Some((32, true));
        }
        let (recv, method) = Self::coll_call_receiver(func)?;
        match (method, args.len()) {
            ("size" | "num", 0) => {
                self.coll_method_target(&recv)?;
                Some((32, true))
            }
            ("exists", 1) => {
                self.coll_method_target(&recv)?;
                Some((1, false))
            }
            ("first" | "last" | "next" | "prev", 1) => {
                self.coll_method_target(&recv)?;
                Some((32, true))
            }
            _ => None,
        }
    }

    /// Try a collection call in either of the parser's dotted name forms.
    /// Discard instructions from arguments if lowering cannot finish.
    pub(super) fn try_compile_coll_call(
        &mut self,
        func: &Expression,
        args: &[Expression],
    ) -> Option<RegId> {
        let (recv, method) = Self::coll_call_receiver(func)?;
        // §13.5.2: a frame formal can only be an actual of a method call
        // (`call_frame_args`); a collection method takes registers, and
        // `first(k)` writes its key into one.
        if args.iter().any(|a| self.targets_frame_formal(a)) {
            self.bail("frame_formal_coll_arg");
            return None;
        }
        let start = self.insns.len();
        let first_reg = self.next_reg;
        let result = if method == "push_back" && args.len() == 1 && !self.row_pushes.is_empty() {
            self.compile_row_push(&recv, &args[0]).or_else(|| {
                self.truncate_insns(start);
                self.next_reg = first_reg;
                self.compile_coll_method_call(&recv, method, args)
            })
        } else {
            self.compile_coll_method_call(&recv, method, args)
        };
        if result.is_none() {
            self.truncate_insns(start);
            self.next_reg = first_reg;
        }
        result
    }

    pub(super) fn coll_method_target<'e>(
        &self,
        recv: &'e Expression,
    ) -> Option<(std::borrow::Cow<'e, str>, Option<std::borrow::Cow<'e, Expression>>)> {
        use std::borrow::Cow;

        if let Some((key, _)) = self.member_sequence(recv) {
            return Some((
                Cow::Owned(key),
                Some(Cow::Owned(Expression::new(ExprKind::This, recv.span))),
            ));
        }
        let (name, base) = match &recv.kind {
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.iter().all(|seg| seg.selects.is_empty()) =>
            {
                match h.path.as_slice() {
                    [seg] => (seg.name.name.as_str(), None),
                    [.., seg] if h.path.len() >= 2 && !seg.scoped => (
                        seg.name.name.as_str(),
                        Some(Cow::Owned(Self::dotted_head_expr(h))),
                    ),
                    _ => return None,
                }
            }
            ExprKind::MemberAccess(bx_member_access6) => {let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member);
                if bx_member_access6.scoped { return None; }
                (member.name.as_str(), Some(Cow::Borrowed(expr.as_ref())))
            }
            _ => return None,
        };
        if let Some(base) = base {
            if Self::plain_loop_ident(&base) == Some("super")
                && let Some(parent) = self.method_class_parent.as_deref()
            {
                // §8.15: the immediate parent can inherit the queue.
                let classes = self.classes?;
                let mut current = parent;
                for _ in 0..classes.len() {
                    let cd = classes.get(current)?;
                    if !cd.param_order.is_empty() {
                        return None;
                    }
                    if !cd.properties.contains_key(name) {
                        current = cd.extends.as_deref()?;
                        continue;
                    }
                    if !cd.queue_property_names.contains(name)
                        || cd.static_properties.contains(name)
                        || cd.prop_coll_shapes.contains_key(name)
                    {
                        return None;
                    }
                    return Some((
                        Cow::Owned(format!("\0super:{parent}.{name}")),
                        Some(Cow::Owned(Expression::new(ExprKind::This, recv.span))),
                    ));
                }
                return None;
            }
            let class = self.method_handle_chain_class(&base)?;
            let admitted = if self.method_class.as_deref() == Some(class.as_str()) {
                self.coll_member_names.contains(name)
            } else {
                self.method_admission.as_ref().is_some_and(|admission| {
                    admission
                        .instance_colls
                        .get(&class)
                        .is_some_and(|colls| colls.members.contains(name))
                        || admission
                            .instance_string_colls
                            .get(&class)
                            .is_some_and(|colls| colls.contains(name))
                })
            };
            return admitted.then_some((Cow::Borrowed(name), Some(base)));
        }
        // A scalar local shadows member storage. A local collection keeps
        // the runtime's per-call key and takes precedence over members.
        if self.local_var_regs.contains_key(name) {
            return None;
        }
        if self.local_coll_names.contains(name) {
            return Some((Cow::Owned(Self::local_coll_key(name)), None));
        }
        (self.coll_member_names.contains(name)
            || self.static_coll_member_names.contains(name)
            || (self.inlining_stack.is_empty() && self.lexical_collections.contains(name)))
            .then_some((Cow::Borrowed(name), None))
    }

    pub(super) fn compile_coll_method_call(
        &mut self,
        recv: &Expression,
        meth: &str,
        args: &[Expression],
    ) -> Option<RegId> {
        let arity_ok = match (meth, args.len()) {
            ("size" | "num" | "pop_front" | "pop_back", 0) => true,
            ("delete", 0 | 1) => true,
            ("exists" | "push_back" | "push_front", 1) => true,
            ("first" | "last" | "next" | "prev", 1) => matches!(
                &args[0].kind,
                ExprKind::Ident(h) if self.local_var_reg_of(h).is_some()
            ),
            ("insert", 2) => true,
            _ => false,
        };
        if !arity_ok {
            return None;
        }
        let (coll, base) = self.coll_method_target(recv)?;
        let bare = base.is_none();
        // Receiver handle register: bare => `this`; dotted => the base's
        // handle (a bare member base emits its LoadClassMember here).
        let handle_reg = if let Some(base) = base.as_deref() {
            match self.method_member_handle_reg(base) {
                Some(r) => r,
                None => self.compile_expr(base, 0)?,
            }
        } else {
            self.method_this_reg?
        };
        // Args as pre-evaluated values in contiguous slots (same protocol
        // as CallMethod).
        let mut arg_values: Vec<RegId> = Vec::with_capacity(args.len());
        for a in args {
            arg_values.push(self.compile_expr(a, 0)?);
        }
        let dest = self.alloc_reg();
        let n = arg_values.len() as u32;
        let arg_start = self.alloc_reg();
        for _ in 1..arg_values.len() {
            self.alloc_reg();
        }
        for (i, &v) in arg_values.iter().enumerate() {
            let slot = (arg_start as usize + i) as RegId;
            if slot != v {
                self.emit(Insn::Move(slot, v));
            }
        }
        self.emit(Insn::CallCollMethod(CallCollMethodData::boxed(
            dest,
            handle_reg,
            Box::new(NamePair(coll.as_ref().into(), meth.into())),
            arg_start,
            n,
            bare as u8,
        )));
        self.emit_arg_slot_writeback(args, arg_start, None)?;
        Some(dest)
    }

    /// class-perf row 3: mark a bare name as a LOCAL collection receiver
    /// (a queue / dynamic-array declaration compiled in this method). The
    /// `\x01` prefix is an internal marker — it never appears in user
    /// names — that the runtime elem/call arms strip before resolving the
    /// interpreter's per-call `@name#id` storage key (`dyn_name_lookup`).
    fn local_coll_key(name: &str) -> String {
        format!("\u{1}{}", name)
    }

    /// class-perf collection-return store: the `local_coll_key` of a BARE
    /// local collection (`q`, a queue / unsized dynamic array declared in
    /// this method body): a one-segment Ident with no selects and no scope
    /// root, whose runtime store is the per-call `@name#id` key. Any other
    /// target yields None and keeps the AST fallback path.
    pub(super) fn local_coll_lhs_key(&self, lvalue: &Expression) -> Option<String> {
        match &lvalue.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && self.local_coll_names.contains(h.path[0].name.name.as_str()) =>
            {
                Some(Self::local_coll_key(h.path[0].name.name.as_str()))
            }
            _ => None,
        }
    }

    /// The result register of a call instruction (the insns whose exec arms
    /// record a returned collection in `vm_ret_coll`).
    pub(super) fn call_insn_dest(insn: &Insn) -> Option<RegId> {
        match insn {
            Insn::CallMethod(d) => Some(d.dest),
            Insn::CallScopedMethod(d) => Some(d.dest),
            Insn::CallFreeFunction(d) => Some(d.dest),
            Insn::CallStaticScoped(d) => Some(d.dest),
            Insn::CallCollMethod(d) => Some(d.dest),
            _ => None,
        }
    }

    /// Split a marked local-collection key back to the bare name.
    fn split_local_coll_key(key: &str) -> Option<&str> {
        key.strip_prefix('\u{1}')
    }

    /// Is `base` (select-free) a LOCAL queue / dynamic array of `string`
    /// elements that no block local or formal shadows?
    pub(super) fn local_string_coll(&self, base: &Expression) -> bool {
        match &base.kind {
            ExprKind::Ident(h) if h.root.is_none() && h.path.len() == 1 => {
                let n = h.path[0].name.name.as_str();
                h.path[0].selects.is_empty()
                    && !self.local_var_regs.contains_key(n)
                    && self.local_coll_strings.contains(n)
            }
            _ => false,
        }
    }

    /// Is `base` (select-free) a bare instance-member queue / dynamic /
    /// associative array of `string` elements (`string m_q[$];` read as
    /// `m_q[i]` in a method body) that no local or formal shadows?
    fn static_string_sequence<'e>(&self, expr: &'e Expression) -> Option<&'e str> {
        let name = self.static_sequence(expr)?;
        let cd = self.classes?.get(self.method_class.as_ref()?)?;
        Self::dt_is_string(cd.property_types.get(name)?).then_some(name)
    }

    pub(super) fn member_string_coll(&self, base: &Expression) -> bool {
        if self.static_string_sequence(base).is_some() {
            return true;
        }
        match &base.kind {
            ExprKind::Ident(h) if self.method_mode && h.root.is_none() && h.path.len() == 1 => {
                let n = h.path[0].name.name.as_str();
                h.path[0].selects.is_empty()
                    && !self.local_var_regs.contains_key(n)
                    && self.member_coll_strings.contains(n)
                    && self.coll_elem_member_names.contains(n)
            }
            _ => false,
        }
    }

    #[allow(dead_code)]
    pub(super) fn dt_is_string(dt: &crate::ast::types::DataType) -> bool {
        matches!(
            dt,
            crate::ast::types::DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        )
    }

    /// issue-301: the select width of `arr[i][k]` — the first packed dim's
    /// ELEMENT width, when `root` admits to the member element read and the
    /// plan carries multi-dim packed dims for the member. Feeds
    /// `expr_max_width` (self-determined compare/shift contexts).
    pub(super) fn member_coll_elem_index_width(
        &self,
        root: &crate::ast::expr::Expression,
    ) -> Option<u32> {
        let (coll, _, recv) = self.member_coll_elem_target(root)?;
        if recv
            .as_ref()
            .is_some_and(|b| self.foreign_colls(b).is_some())
        {
            return None;
        }
        let dims = self.coll_elem_packed_dims.get(&coll)?;
        if dims.len() != 2 {
            return None;
        }
        Some((dims[1].0 - dims[1].1).abs() as u32 + 1)
    }

    /// issue-301: the FULL element width of a member-collection element
    /// read (`arr[i]`) when the element is a multi-dim packed array — the
    /// product of the plan's packed dims.
    pub(super) fn member_coll_elem_decl_width(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<u32> {
        if hier.root.is_some() || hier.path.len() != 1 || !hier.path[0].selects.is_empty() {
            return None;
        }
        let name = hier.path[0].name.name.as_str();
        if !self.coll_elem_member_names.contains(name) {
            return None;
        }
        let dims = self.coll_elem_packed_dims.get(name)?;
        Some(dims.iter().map(|(l, r)| (l - r).abs() as u32 + 1).product())
    }

    /// The declared ELEMENT width of a member of the element-access plan
    /// set, from the mirrored plan fact (`coll_elem_widths`): fixed-array
    /// members record it in `array_properties`, queues in
    /// `queue_properties`, associative members in their property width.
    /// `explicit_this` (a `this.m[i]` / `this.m` spelling) skips the
    /// local-shadow guard — the spelling names the member unambiguously.
    pub(super) fn member_elem_plan_width(&self, name: &str, explicit_this: bool) -> Option<u32> {
        if !self.coll_elem_member_names.contains(name) {
            return None;
        }
        // A body-local declaration shadows the member (the same
        // precedence `member_coll_elem_target` applies before lowering
        // an element read): plain locals, local collections and local
        // arrays all keep the member's width off their selects.
        if !explicit_this
            && (self.local_var_regs.contains_key(name)
                || self.local_coll_names.contains(name)
                || self.local_var_array.contains_key(name))
        {
            return None;
        }
        self.coll_elem_widths.get(name).copied().filter(|&w| w > 0)
    }

    /// §7.5, §7.10: the declared element width and signedness of a LOCAL
    /// queue / dynamic array (`int a[]` in this body) named by a bare,
    /// unshadowed Ident base of an element select.
    pub(super) fn local_coll_elem_of(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<(u32, Option<bool>)> {
        if hier.root.is_some() || hier.path.len() != 1 || !hier.path[0].selects.is_empty() {
            return None;
        }
        let name = hier.path[0].name.name.as_str();
        if self.local_var_regs.contains_key(name) || !self.local_coll_names.contains(name) {
            return None;
        }
        self.local_coll_elems
            .get(name)
            .copied()
            .filter(|&(w, _)| w > 0)
    }

    /// `member_elem_plan_width` for a bare or `this.`-prefixed Ident base
    /// of an element select.
    pub(super) fn member_elem_plan_width_of(
        &self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
    ) -> Option<u32> {
        if hier.root.is_some() {
            return None;
        }
        match hier.path.as_slice() {
            [seg] if seg.selects.is_empty() => self.member_elem_plan_width(&seg.name.name, false),
            [this_seg, seg]
                if this_seg.selects.is_empty()
                    && seg.selects.is_empty()
                    && this_seg.name.name == "this" =>
            {
                self.member_elem_plan_width(&seg.name.name, true)
            }
            _ => None,
        }
    }

    /// Pure admission probe for member-collection ELEMENT access (Step
    /// 9b-ii): `expr` is the indexed base expression (`q`, `this.aa`,
    /// `obj.aa` — no trailing index). Returns `(collection_name, bare,
    /// dotted_base)` when the receiver shape matches the CallCollMethod
    /// receiver gate: bare = single-segment Ident, non-shadowed, in the
    /// plan's collection set (statics admitted bare-only); dotted =
    /// MemberAccess whose base passes `method_handle_chain_ok` and whose
    /// member is in the INSTANCE collection set (dotted statics stay AST —
    /// their store resolution routes through the broken zero path). No
    /// emission — safe to call speculatively.
    pub(super) fn member_coll_elem_target(
        &self,
        expr: &crate::ast::expr::Expression,
    ) -> Option<(String, bool, Option<crate::ast::expr::Expression>)> {
        if let Some((key, _)) = self.member_sequence(expr) {
            return Some((key, false, Some(Expression::new(ExprKind::This, expr.span))));
        }
        match &expr.kind {
            crate::ast::expr::ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let name = h.path[0].name.name.as_str();
                // A block local or formal shadows the member collection.
                if self.local_var_regs.contains_key(name) {
                    return None;
                }
                // Row 3: a LOCAL queue / dynamic array declared in this
                // body — its storage is the interpreter's per-call
                // `@name#id` key, so the marked name routes the elem
                // read/write/foreach insns through `dyn_name_lookup` —
                // the exact store and precedence the AST path uses.
                if self.local_coll_names.contains(name) {
                    return Some((Self::local_coll_key(name), true, None));
                }
                // BARE element access: the collision-excluded plan set (see
                // `PreboundCompiledMethod::coll_elem_members`).
                if !self.coll_elem_member_names.contains(name)
                    && !(self.inlining_stack.is_empty() && self.lexical_elements.contains(name))
                {
                    return None;
                }
                Some((name.to_string(), true, None))
            }
            crate::ast::expr::ExprKind::MemberAccess(bx_member_access7) => {let (base, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                if bx_member_access7.scoped { return None; }
                let m = member.name.as_str();
                // A receiver of another declared class (`p.contents` with
                // `pattern p`) is admitted by THAT class's collections. A
                // STRING collection (`obj.m_q[i]`) is admitted by the
                // class's string-collection set (kept separate — see
                // `instance_string_colls`); its element loads as a real
                // string Value, so `StrOp` typing works.
                self.foreign_coll_admitted(base, m)
                    .then(|| (member.name.clone(), false, Some((**base).clone())))
            }
            // The parser's spelling of a dotted foreach array: `p.contents`.
            crate::ast::expr::ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() >= 2
                    && h.path.iter().all(|seg| seg.selects.is_empty())
                    && !h.path.last().is_some_and(|seg| seg.scoped) =>
            {
                let base = Self::dotted_head_expr(h);
                let m = h.path.last()?.name.name.as_str();
                self.foreign_coll_admitted(&base, m)
                    .then(|| (m.to_string(), false, Some(base)))
            }
            _ => None,
        }
    }

    /// `obj.m_q` — is `m_q` a collection member (integral OR string) of
    /// `obj`'s DECLARED class, resolvable through a handle chain?
    /// Returns true for the plan's integral `instance_colls` members and
    /// for string collections (`instance_string_colls`).
    fn foreign_coll_admitted(&self, base: &Expression, m: &str) -> bool {
        if matches!(base.kind, ExprKind::This) && self.coll_elem_member_names.contains(m) {
            return true;
        }
        match self.foreign_colls(base) {
            Some(colls) => {
                colls.members.contains(m)
                    || colls.fixed_elements.contains(m)
                    || self
                        .method_admission
                        .as_ref()
                        .and_then(|a| {
                            self.method_handle_chain_class(base)
                                .and_then(|c| a.instance_string_colls.get(&c))
                        })
                        .is_some_and(|sc| sc.contains(m))
            }
            None => {
                self.method_handle_chain_class(base).is_some() && self.coll_member_names.contains(m)
            }
        }
    }

    /// `h` without its last segment, as the expression a member access
    /// on it would have for its base.
    pub(super) fn dotted_head_expr(h: &crate::ast::expr::HierarchicalIdentifier) -> Expression {
        let prefix = &h.path[..h.path.len().saturating_sub(1)];
        let mut expr = if prefix.first().is_some_and(|s| s.name.name == "this") {
            Expression::new(ExprKind::This, h.span)
        } else {
            let mut root = h.clone();
            root.path.truncate(1);
            Expression::new(ExprKind::Ident(Box::new(root)), h.span)
        };
        for seg in prefix.iter().skip(1) {
            expr = Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(expr),
                    member: seg.name.clone(),
                    scoped: false,
                })),
                h.span,
            );
        }
        expr
    }

    /// The collection facts of a dotted receiver's declared class, when
    /// that class is known and is not the method's own class (whose facts
    /// the plan sets already carry).
    fn foreign_colls(&self, base: &Expression) -> Option<&ClassColls> {
        let class = self.method_handle_chain_class(base)?;
        if class == UNTYPED || self.method_class.as_deref() == Some(class.as_str()) {
            return None;
        }
        self.method_admission.as_ref()?.instance_colls.get(&class)
    }

    /// The class whose declaration describes a member collection target
    /// from `member_coll_elem_target`: the receiver's declared class for a
    /// foreign receiver, else the method's class.
    pub(super) fn coll_owner_class(&self, base: Option<&Expression>) -> Option<String> {
        if let Some(b) = base
            && self.foreign_colls(b).is_some()
        {
            return self.method_handle_chain_class(b);
        }
        self.method_class.clone()
    }

    /// class-perf Step 9b-ii: lower an ELEMENT READ of a class member
    /// collection (`q[i]`, `aa[k]`, `this.aa[k]`, `obj.aa[k]`) to
    /// `LoadCollElem`. The exec arm mirrors the interpreter's member-element
    /// read body on the resolved store (bare: `instance_assoc_member`;
    /// dotted: `handle_collection_name`), with the index VALUE in a VM
    /// register — the same Value the AST eval of the index expression
    /// produces, so key narrowing is byte-identical.
    ///
    /// REJECTED (stay AST, byte-parity hazards):
    /// * `$` as the index — `q[$]` means LAST-ELEMENT (the live queue
    ///   size via `dollar_bound`, interpreter-only); `compile_expr` cannot
    ///   lower `$` in method mode anyway, so this is a belt-and-braces
    ///   all-or-nothing guard.
    /// * an INDEX EXPRESSION mentioning a string formal, EXCEPT a whole
    ///   string-formal Ident (`aa[nm]`): the register read of the seeded
    ///   formal is byte-exact, while compound string-formal index
    ///   expressions keep the Step 8 bail (char-select / coercion
    ///   differences).
    /// * multi-dim shapes (`q[i][j]`, arrays of collections, fixed
    ///   arrays): different storage machinery (arrays_nd /
    ///   array_of_coll / `base[i]` rows), different read arms.
    /// Whether `expr` contains a `$` queue bound token anywhere in its tree
    /// without crossing into a nested `Index` or `RangeSelect` (whose `$`
    /// belongs to the inner select).
    fn index_mentions_dollar(expr: &crate::ast::expr::Expression) -> bool {
        use crate::ast::expr::ExprKind;
        match &expr.kind {
            ExprKind::Dollar => true,
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                Self::index_mentions_dollar(inner)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::index_mentions_dollar(left) || Self::index_mentions_dollar(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::index_mentions_dollar(condition)
                    || Self::index_mentions_dollar(then_expr)
                    || Self::index_mentions_dollar(else_expr)
            }
            _ => false,
        }
    }

    /// Emit `size() - 1` (signed 32-bit `int`) for the collection `(coll, bare, handle_reg)`
    /// to bind `$` inside an element select (`q[$]`, `q[$ - 1]`).
    fn emit_coll_dollar_bound(
        &mut self,
        coll: &str,
        bare: bool,
        handle_reg: RegId,
    ) -> Option<RegId> {
        let call_h = if bare {
            self.method_this_reg?
        } else {
            handle_reg
        };
        let sz_reg = self.alloc_reg();
        let arg_start = self.next_reg as RegId;
        self.emit(Insn::CallCollMethod(CallCollMethodData::boxed(
            sz_reg,
            call_h,
            Box::new(NamePair(coll.into(), "size".into())),
            arg_start,
            0,
            bare as u8,
        )));
        let one = self.alloc_reg();
        let mut one_v = Value::from_u64(1, 32);
        one_v.is_signed = true;
        self.emit(Insn::LoadConst(one, Box::new(one_v)));
        let bound = self.alloc_reg();
        self.emit(Insn::Sub(bound, sz_reg, one));
        self.emit(Insn::Resize(bound, 32));
        self.emit(Insn::SetSigned(bound));
        Some(bound)
    }

    pub(super) fn compile_member_coll_elem_read(
        &mut self,
        expr: &crate::ast::expr::Expression,
        index: &crate::ast::expr::Expression,
        ctx_width: u32,
    ) -> Option<RegId> {
        // String cells keep their full byte width. The foreach register
        // already contains the current index, evaluated exactly once.
        if let Some(name) = self.static_string_sequence(expr)
            && let Some(idx) = self.loop_index(index, name)
        {
            let dest = self.alloc_reg();
            self.emit(Insn::LoadCollElem(LoadCollElemData::boxed(dest, 0, name.into(), idx)));
            return Some(dest);
        }
        let Some((coll, bare, base_expr)) = self.member_coll_elem_target(expr) else {
            return None;
        };
        // A string formal anywhere in the index expression: the literal
        // baking cannot reproduce the char-select / coercion semantics —
        // EXCEPT a whole string-formal Ident (a plain register read; the
        // seeded byte-vector Value is exact, and `assoc_key_str`'s narrowing
        // is identical at runtime — the get_child unlock).
        if self.touches_string_formal(index) && !self.index_is_whole_string_formal(index) {
            return None;
        }
        // Dotted receiver: the handle register must be live BEFORE the
        // consumer insn is emitted. A base-compile failure fails the whole
        // read (the statement-level rollback cleans up).
        let elem_is_class = self
            .coll_owner_class(base_expr.as_ref())
            .and_then(|cls| {
                self.handle_member_type_map(&cls)?
                    .get(coll.as_str())
                    .map(|_| true)
            })
            .unwrap_or(false);
        let handle_reg = if bare {
            0
        } else {
            let inner = base_expr.expect("dotted base present");
            match self.method_member_handle_reg(&inner) {
                Some(r) => r,
                None => self.compile_expr(&inner, 0)?,
            }
        };
        let saved_dollar = self.dollar_reg;
        if Self::index_mentions_dollar(index) {
            self.dollar_reg = Some(self.emit_coll_dollar_bound(&coll, bare, handle_reg)?);
        }
        let idx_opt = self.compile_expr(index, 0);
        self.dollar_reg = saved_dollar;
        let idx_reg = idx_opt?;
        let elem_is_string = self.member_string_coll(expr)
            || Self::split_local_coll_key(&coll).is_some_and(|n| self.local_coll_strings.contains(n));
        let dest = self.alloc_reg();
        self.emit(Insn::LoadCollElem(LoadCollElemData::boxed(
            dest,
            handle_reg,
            coll.into_boxed_str(),
            idx_reg,
        )));
        // §11.8.1: honor the enclosing context width like every other read
        // (the exec arm stores the raw store width; the caller resizes).
        // EXCEPTION (Step 9e): a HANDLE-typed element must pass through
        // untouched — the interpreter never resizes a class-handle read,
        // and a ctx width of 1 (the `if (refs[i] == v)` condition context)
        // zeroed the handle, killing uvm_packer's cycle detection and
        // recursing forever on cyclic object graphs (6693).
        // §6.16: neither does a STRING element — a string has no fixed width,
        // and a self-determined compare context (`q[0] == b`, sized from
        // the operands' nominal widths) truncated it to a few bits.
        if ctx_width > 0 && !elem_is_class && !elem_is_string {
            self.emit(Insn::Resize(dest, ctx_width));
        }
        Some(dest)
    }

    /// issue-301: `arr[j][k]` / `obj.aa[i][k]` — a further select on a member
    /// collection ELEMENT read whose element type is a multi-dimensional
    /// packed array (`bit [8:0][7:0] arr[3]`). Per §7.4.1, `k` selects an
    /// element of the first packed dim — an ew-bit slice of the loaded
    /// element — while the generic Index tail lowers it to a 1-bit
    /// bit-select of the loaded element (LoadCollElem + BitSelectConst),
    /// silently misreading the value. Lowers LoadCollElem (whole element,
    /// no ctx resize) then RangeSelectConst for constant `k` and
    /// Mul-offset + RangeSelectW for dynamic `k`. Deeper packed chains
    /// (dims.len() != 2), part-select `k` and OOB constants bail to the
    /// AST path (all-or-nothing), matching the interpreter's x semantics.
    pub(super) fn compile_member_coll_elem_packed_select(
        &mut self,
        expr: &crate::ast::expr::Expression,
        index: &crate::ast::expr::Expression,
        ctx_width: u32,
    ) -> Option<RegId> {
        let ExprKind::Index {
            expr: root,
            index: base_idx,
        } = &expr.kind
        else {
            return None;
        };
        // Same admission as the element read itself (bare member in the
        // plan's collision-excluded set, or a dotted `this.aa`/`obj.aa`).
        let (coll, _, recv) = self.member_coll_elem_target(root)?;
        if recv
            .as_ref()
            .is_some_and(|b| self.foreign_colls(b).is_some())
        {
            return None;
        }
        let dims = self.coll_elem_packed_dims.get(&coll)?.clone();
        if dims.len() != 2 {
            // Deeper packed chains: the remaining selects compound — bail
            // to the AST path rather than approximate.
            return None;
        }
        let (l, r) = dims[0];
        let (lo_b, hi_b) = (l.min(r), l.max(r));
        let ew: i64 = (dims[1].0 - dims[1].1).abs() + 1; // element width of dim 0
        // Load the whole element (ctx 0: the slice below carries the width).
        let elem_reg = match self.compile_member_coll_elem_read(root, base_idx, 0) {
            Some(reg) => reg,
            None => {
                // The shape matched but the element read declined ($ index,
                // string formal): keep the whole select on the AST path.
                self.bail("member_coll_elem_packed_select");
                return None;
            }
        };
        // Constant index: a fixed slice [slot*ew +: ew].
        if let Some(d) = self.fold_select_i64(index) {
            if d < lo_b || d > hi_b {
                self.bail("member_coll_elem_packed_select");
                return None;
            }
            // §7.4.1: a descending range labels the LEFT bound as the most
            // significant element; an ascending one reverses the slot order.
            let slot = if l >= r { d - lo_b } else { hi_b - d };
            let off = u32::try_from(slot.checked_mul(ew)?).ok()?;
            let dest = self.alloc_reg();
            self.emit(Insn::RangeSelectConst(RangeSelectConstData::boxed(
                dest,
                elem_reg,
                off + ew as u32 - 1,
                off,
            )));
            if ctx_width > 0 {
                self.emit(Insn::Resize(dest, ctx_width));
            }
            return Some(dest);
        }
        // Dynamic index: slot = k-lo_b (descending) / hi_b-k (ascending),
        // offset = slot*ew, then `offset +: ew` (RangeSelectW keeps ew on
        // an x/z index, matching the interpreter).
        let k_reg = self.compile_expr(index, 0)?;
        let bound = self.alloc_reg();
        self.emit(Insn::LoadConst(
            bound,
            Box::new(Value::from_u64(
                (if l >= r { lo_b } else { hi_b }) as u64,
                32,
            )),
        ));
        let slot_reg = self.alloc_reg();
        if l >= r {
            self.emit(Insn::Sub(slot_reg, k_reg, bound));
        } else {
            self.emit(Insn::Sub(slot_reg, bound, k_reg));
        }
        self.emit(Insn::Resize(slot_reg, 32));
        let ew_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(
            ew_reg,
            Box::new(Value::from_u64(ew as u64, 32)),
        ));
        let off_reg = self.alloc_reg();
        self.emit(Insn::Mul(off_reg, slot_reg, ew_reg));
        self.emit(Insn::Resize(off_reg, 32));
        let dest = self.alloc_reg();
        self.emit(Insn::RangeSelectW(RangeSelectWData::boxed(dest, elem_reg, off_reg, ew as u32, true)));
        if ctx_width > 0 {
            self.emit(Insn::Resize(dest, ctx_width));
        }
        Some(dest)
    }

    /// Declared width of an integral member collection element,
    /// for a target `member_coll_elem_target` admits.
    pub(super) fn member_coll_elem_width(
        &self,
        expr: &crate::ast::expr::Expression,
    ) -> Option<u32> {
        let (coll, _, recv) = self.member_coll_elem_target(expr)?;
        let class = self.coll_owner_class(recv.as_ref())?;
        self.method_admission
            .as_ref()?
            .instance_colls
            .get(&class)?
            .elem_widths
            .get(&coll)
            .copied()
    }

    // §7.4.1: the outer select on arr[i][k] addresses an entire packed
    // subelement. Capture both indices once, then use the ordinary storage
    // path so the declared element type and notifications are preserved.
    pub(super) fn compile_packed_element_update(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<()> {
        let (elem, select, count, down) = match &lhs.kind {
            ExprKind::Index { expr, index } => (expr, index, 1, false),
            ExprKind::RangeSelect(r) => match r.kind {
                RangeKind::Constant => {
                    let l = self.fold_select_i64(&r.left)?;
                    let rgt = self.fold_select_i64(&r.right)?;
                    (
                        &r.expr,
                        &r.right,
                        u32::try_from(l.abs_diff(rgt)).ok()?.checked_add(1)?,
                        l < rgt,
                    )
                }
                _ => (
                    &r.expr,
                    &r.left,
                    u32::try_from(self.fold_select_i64(&r.right)?).ok()?,
                    r.kind == RangeKind::IndexedDown,
                ),
            },
            _ => return None,
        };
        let ExprKind::Index { expr, index } = &elem.kind else {
            return None;
        };
        let (coll, _, recv) = self.member_coll_elem_target(expr)?;
        if recv.is_some_and(|r| !matches!(r.kind, ExprKind::This))
            || self.coll_member_names.contains(&coll)
            || self.static_coll_member_names.contains(&coll)
        {
            return None;
        }
        let dims = self.coll_elem_packed_dims.get(&coll)?;
        if dims.len() != 2
            || count == 0
            || u64::from(count) > dims[0].0.abs_diff(dims[0].1).checked_add(1)?
        {
            return None;
        }
        let (left, right) = dims[0];
        let stride = u32::try_from(dims[1].0.abs_diff(dims[1].1))
            .ok()?
            .checked_add(1)?;
        let val = self.compile_expr(rhs, stride.checked_mul(count)?)?;
        let idx = self.compile_expr(index, 0)?;
        let select = self.compile_expr(select, 0)?;
        let original = self.alloc_reg();
        let receiver = self.method_this_reg?;
        self.emit(Insn::LoadCollElem(LoadCollElemData::boxed(
            original,
            receiver,
            coll.clone().into_boxed_str(),
            idx,
        )));
        let mut store = StoreCollElemData::boxed(receiver, coll.into_boxed_str(), idx, val);
        store.packed = Some(PackedElemUpdate {
            original,
            select,
            left,
            right,
            stride,
            count,
            down,
        });
        self.emit(Insn::StoreCollElem(store));
        Some(())
    }

    // §10.9.1: positional literal items have no dependencies on earlier
    // stores. Walk the written labels, including a descending fixed slice.
    pub(super) fn compile_literal_slice(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<()> {
        let ExprKind::RangeSelect(r) = &lhs.kind else {
            return None;
        };
        let ExprKind::AssignmentPattern(items) = &rhs.kind else {
            return None;
        };
        if r.kind != RangeKind::Constant {
            return None;
        }
        // A module array may have the same name as an instance member.
        // Resolve the store through this, after excluding local shadows.
        let coll = match &r.expr.kind {
            ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && !h.module_scoped =>
            {
                let name = h.path[0].name.name.as_str();
                if self.local_var_regs.contains_key(name)
                    || self.local_coll_names.contains(name)
                    || self.local_var_array.contains_key(name)
                    || self.method_frame_formal_names.contains(name)
                {
                    return None;
                }
                name
            }
            ExprKind::MemberAccess(m) if !m.scoped && matches!(m.expr.kind, ExprKind::This) => {
                m.member.name.as_str()
            }
            _ => return None,
        };
        if self.coll_elem_packed_dims.contains_key(coll)
            || self.static_coll_member_names.contains(coll)
            || self.member_coll_strings.contains(coll)
        {
            return None;
        }
        let facts = self
            .method_admission
            .as_ref()?
            .instance_colls
            .get(self.method_class.as_ref()?)?;
        if !(self.coll_member_names.contains(coll) && facts.dense.contains(coll)
            || self.coll_elem_member_names.contains(coll) && facts.fixed_elements.contains(coll))
        {
            return None;
        }
        let width = self
            .coll_elem_widths
            .get(coll)
            .copied()
            .filter(|w| *w > 0)?;
        let receiver = self.method_this_reg?;
        let left = self.fold_select_i64(&r.left)?;
        let right = self.fold_select_i64(&r.right)?;
        if left.abs_diff(right).checked_add(1)? != items.len() as u64
            || left.min(right) < 0
            || left.max(right) > i32::MAX as i64
        {
            return None;
        }
        for (i, item) in items.iter().enumerate() {
            let crate::ast::expr::AssignmentPatternItem::Ordered(e) = item else {
                return None;
            };
            if !matches!(e.kind, ExprKind::Number(_)) {
                return None;
            }
            let label = if left <= right {
                left + i as i64
            } else {
                left - i as i64
            };
            let val = self.compile_expr(e, width)?;
            let idx = self.alloc_reg();
            self.emit(Insn::LoadConst(
                idx,
                Box::new(Value::from_u64(label as u64, 32)),
            ));
            self.emit(Insn::StoreCollElem(StoreCollElemData::boxed(
                receiver,
                coll.into(),
                idx,
                val,
            )));
        }
        Some(())
    }

    /// Element WRITE counterpart (`q[i] = v`, `aa[k] = v`, dotted forms).
    /// Lowers to `StoreCollElem`; the exec arm re-runs the interpreter's
    /// `assign_value_index` member arm (key narrowing, width fit, queue
    /// append, waiter notify) on the resolved store. The value register
    /// arrives at its RAW width — the BlockingAssign hook runs BEFORE the
    /// `infer_lhs_width` Resize, whose Index arm would guess 1 bit and
    /// destroy the value (the interpreter fits the element width at
    /// runtime, off the live store).
    pub(super) fn compile_member_coll_elem_store(
        &mut self,
        expr: &crate::ast::expr::Expression,
        index: &crate::ast::expr::Expression,
        val_reg: RegId,
    ) -> bool {
        let Some((coll, bare, base_expr)) = self.member_coll_elem_target(expr) else {
            return false;
        };
        if self.touches_string_formal(index) && !self.index_is_whole_string_formal(index) {
            return false;
        }
        let handle_reg = if bare {
            0
        } else {
            let inner = base_expr.expect("dotted base present");
            match self.method_member_handle_reg(&inner) {
                Some(r) => r,
                None => match self.compile_expr(&inner, 0) {
                    Some(r) => r,
                    None => return false,
                },
            }
        };
        let saved_dollar = self.dollar_reg;
        if Self::index_mentions_dollar(index) {
            let Some(dr) = self.emit_coll_dollar_bound(&coll, bare, handle_reg) else {
                return false;
            };
            self.dollar_reg = Some(dr);
        }
        let idx_opt = self.compile_expr(index, 0);
        self.dollar_reg = saved_dollar;
        let Some(idx_reg) = idx_opt else {
            return false;
        };
        self.emit(Insn::StoreCollElem(StoreCollElemData::boxed(
            handle_reg,
            coll.into_boxed_str(),
            idx_reg,
            val_reg,
        )));
        true
    }
}

impl BytecodeCompiler<'_> {
    fn fixed_base_name<'b>(&self, base: &'b Expression) -> Option<&'b str> {
        if let ExprKind::MemberAccess(m) = &base.kind
            && !m.scoped
            && matches!(m.expr.kind, ExprKind::This)
        {
            return Some(&m.member.name);
        }
        self.loop_collection_name(base)
    }

    // §8.9, §7.4.5: fixed arrays retain the declaring class and label order.
    pub(super) fn fixed_element(&self, e: &Expression) -> Option<(u32, bool)> {
        if self.fixed_cells.is_empty() || !self.inlining_stack.is_empty() {
            return None;
        }
        let mut base = e;
        let mut depth = 0;
        while let ExprKind::Index { expr, index } = &base.kind {
            if Self::expr_has_effect(index) {
                return None;
            }
            depth += 1;
            base = expr;
        }
        let name = self.fixed_base_name(base)?;
        let (_, dims, w, signed) = self.fixed_cells.get(name)?;
        (depth == *dims).then_some((*w, *signed))
    }

    pub(super) fn emit_fixed_element(
        &mut self,
        e: &Expression,
        value: Option<RegId>,
    ) -> Option<RegId> {
        self.fixed_element(e)?;
        let mut base = e;
        let mut indices = Vec::new();
        while let ExprKind::Index { expr, index } = &base.kind {
            indices.push(index);
            base = expr;
        }
        let name = self.fixed_base_name(base)?;
        let key = self.fixed_cells.get(name)?.0.clone().into_boxed_str();
        let mut regs = Vec::new();
        for index in indices.into_iter().rev() {
            regs.push(self.compile_expr(index, 0)?)
        }
        let idx = regs.pop()?;
        let reg = value.unwrap_or_else(|| self.alloc_reg());
        if value.is_some() {
            let mut d = StoreCollElemData::boxed(0, key, idx, reg);
            d.fixed_prefix = Some(regs.into_boxed_slice());
            self.emit(Insn::StoreCollElem(d));
        } else {
            let mut d = LoadCollElemData::boxed(reg, 0, key, idx);
            d.fixed_prefix = Some(regs.into_boxed_slice());
            self.emit(Insn::LoadCollElem(d));
        }
        Some(reg)
    }
}

impl BytecodeCompiler<'_> {
    // §7.10.2.7: a row append consumes an ordered list of element values.
    fn compile_row_push(&mut self, recv: &Expression, arg: &Expression) -> Option<RegId> {
        let (base, key) = match &recv.kind {
            ExprKind::Index { expr, index } => (&**expr, Some(&**index)),
            _ => (recv, None),
        };
        let name = self.loop_collection_name(base)?;
        let indexed = *self.row_pushes.get(name)?;
        if indexed != key.is_some() {
            return None;
        }
        let handle = self.method_this_reg?;
        let mut regs = Vec::new();
        if let Some(index) = key {
            regs.push(self.compile_expr(index, 0)?);
            regs.push(self.compile_expr(arg, 0)?);
        } else if let ExprKind::AssignmentPattern(items) = &arg.kind {
            for item in items {
                let crate::ast::expr::AssignmentPatternItem::Ordered(e) = item else {
                    return None;
                };
                regs.push(self.compile_expr(e, 0)?);
            }
        } else {
            return None;
        }
        let dest = self.alloc_reg();
        let start = RegId::try_from(self.next_reg).ok()?;
        for r in &regs {
            let d = self.alloc_reg();
            self.emit(Insn::Move(d, *r));
        }
        let mut data = CallCollMethodData::boxed(
            dest,
            handle,
            Box::new(NamePair(name.into(), "push_back".into())),
            start,
            regs.len() as u32,
            1,
        );
        data.row_push = Some(indexed);
        self.emit(Insn::CallCollMethod(data));
        Some(dest)
    }
}

impl BytecodeCompiler<'_> {
    // §7.10, §10.9: a positional literal of integral queue elements.
    // Literal operands cannot observe the queue between delete and append.
    pub(super) fn replace_literal_queue(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
    ) -> Option<()> {
        let ExprKind::AssignmentPattern(items) = &rhs.kind else {
            return None;
        };
        let n = self.loop_collection_name(lhs)?;
        let cd = self.classes?.get(self.method_class.as_ref()?)?;
        if !cd.queue_property_names.contains(n)
            || cd.static_properties.contains(n)
            || cd.prop_coll_shapes.contains_key(n)
            || !matches!(
                cd.property_types.get(n),
                Some(crate::ast::types::DataType::IntegerAtom { .. })
            )
            || items.len() > 64
        {
            return None;
        }
        let mut elems = Vec::new();
        for item in items {
            let crate::ast::expr::AssignmentPatternItem::Ordered(e) = item else {
                return None;
            };
            let ExprKind::Number(num) = &e.kind else {
                return None;
            };
            let v = self.eval_number_static(num)?;
            if v.is_fill || v.is_real {
                return None;
            }
            elems.push(e);
        }
        self.compile_coll_method_call(lhs, "delete", &[])?;
        for e in elems {
            self.compile_coll_method_call(lhs, "push_back", std::slice::from_ref(e))?;
        }
        Some(())
    }
}
