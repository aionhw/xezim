//! Typed locals, carried static locals and local scans for fallbacks.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    /// The interpreter-visible type of a register-backed local declared with
    /// `dt` (see `LocalKind`), or None when the interpreter would need
    /// metadata the compiled local never registered.
    pub(super) fn local_kind_of(
        &mut self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
    ) -> Option<LocalKind> {
        self.int_kind_of(dt, scope, false)
    }

    /// §6.8, §13.4: the kind of an inlined subroutine's scalar formal, local
    /// or result: `local_kind_of`, and also for one packed range other than
    /// `[N-1:0]` (`logic signed [-2:5] z`), which gives the width and sign.
    /// The inliner admits no select of such a variable
    /// (`selects_offset_range_var`); without its kind a signed one was read
    /// unsigned, so `return z` into `logic [15:0]` gave `16'h00fe` for
    /// `8'hfe`.
    pub(super) fn inlined_local_kind_of(
        &mut self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
    ) -> Option<LocalKind> {
        self.int_kind_of(dt, scope, true)
    }

    /// `local_kind_of`; `any_range` takes one packed range with any bounds.
    fn int_kind_of(
        &mut self,
        dt: &crate::ast::types::DataType,
        scope: Option<&str>,
        any_range: bool,
    ) -> Option<LocalKind> {
        use crate::ast::types::{
            DataType as D, IntegerAtomType as A, PackedDimension as P, Signing as Sg,
            SimpleType as St,
        };
        // An additional packed range on an alias needs element/range
        // metadata, just like a direct multi-dimensional packed declaration.
        let mut cur = dt;
        let mut owner = scope;
        for _ in 0..64 {
            let D::TypeReference {
                name, dimensions, ..
            } = cur
            else {
                break;
            };
            if !dimensions.is_empty() {
                return None;
            }
            let Some((key, next)) = self.typedef_type_entry(name, owner) else {
                break;
            };
            cur = next;
            owner = Some(key);
        }
        let resolved = self.resolved_decl_type(dt, scope);
        match resolved {
            D::Real { .. } => Some(LocalKind::Real),
            D::Simple {
                kind: St::String, ..
            } => Some(LocalKind::Str),
            D::IntegerAtom { kind, signing, .. } => {
                let width = self.decl_width_in(dt, scope);
                // §6.11: the atoms are signed by default, `time` is not.
                let signed = match signing {
                    Some(Sg::Signed) => true,
                    Some(Sg::Unsigned) => false,
                    None => !matches!(kind, A::Time),
                };
                // §6.11: `integer` and `time` are the 4-state atoms.
                let two_state = !matches!(kind, A::Integer | A::Time);
                Some(LocalKind::Int {
                    width,
                    signed,
                    two_state,
                })
            }
            D::IntegerVector {
                signing,
                dimensions,
                ..
            }
            | D::Implicit {
                signing,
                dimensions,
                ..
            } => {
                let two_state = matches!(
                    resolved,
                    D::IntegerVector {
                        kind: crate::ast::types::IntegerVectorType::Bit,
                        ..
                    }
                );
                let signed = matches!(signing, Some(Sg::Signed));
                // One `[N-1:0]` range at most: the interpreter selects bits
                // of a frame value from bit 0, with no declared range.
                match dimensions.as_slice() {
                    [] => {}
                    [P::Range { .. }] if any_range => {}
                    [P::Range { right, .. }] => {
                        let right = right.clone();
                        if self.fold_const(&right)?.to_u64()? != 0 {
                            return None;
                        }
                    }
                    _ => return None,
                }
                let width = self.decl_width_in(dt, scope);
                if width == 0 {
                    return None;
                }
                Some(LocalKind::Int {
                    width,
                    signed,
                    two_state,
                })
            }
            _ => None,
        }
    }

    /// §6.8/§10.7: a write to an integral local takes the local's declared
    /// signedness, whatever the right-hand side's was. Width is the caller's
    /// `Resize`; this stamps the flag the register-backed value would
    /// otherwise inherit from its source (`int s; s = u;` with an unsigned
    /// `u` left `s < 0` false).
    pub(super) fn emit_local_fit(&mut self, reg: RegId) {
        let kind = self.local_kinds.get(&reg).copied();
        // §6.11.1, §7.2.1: a 2-state packed array or struct, which
        // `local_kinds` leaves untyped, drops x and z on every store, as a
        // typed 2-state local does: `bt_t b; b = t;` with an x in `t`.
        if kind.is_none() && self.two_state_packed_locals.contains(&reg) {
            self.emit(Insn::DropXz(reg));
            return;
        }
        if let Some(LocalKind::Int {
            signed, two_state, ..
        }) = kind
        {
            // §6.11.1: a 2-state local drops X/Z — unless the value just
            // stored provably has none (see `stored_value_two_state`).
            let known = two_state && self.stored_value_two_state(reg);
            self.emit(if signed {
                Insn::SetSigned(reg)
            } else {
                Insn::ClearSigned(reg)
            });
            if two_state && !known {
                self.emit(Insn::DropXz(reg));
            }
        }
    }

    /// §6.11.1: `slot` was just bound as a register-backed local and typed
    /// in `local_kinds`; a 2-state one drops any X/Z its initial value
    /// carries, so every 2-state local register holds a 2-state value (the
    /// invariant `stored_value_two_state` relies on).
    pub(super) fn drop_xz_new_two_state_local(&mut self, slot: RegId) {
        if matches!(
            self.local_kinds.get(&slot),
            Some(LocalKind::Int {
                two_state: true,
                ..
            })
        ) && !self.stored_value_two_state(slot)
        {
            self.emit(Insn::DropXz(slot));
        }
    }

    /// Is the value just stored into the 2-state local `reg` (the trailing
    /// `Move`/`LoadConst` into it, before its `Resize`) free of X/Z by
    /// construction? Every store into a 2-state local passes through
    /// `emit_local_fit`, so a register typed as one (`local_kinds`) always
    /// holds a 2-state value; a known constant has none, and an arithmetic,
    /// bitwise or compare op over such operands yields none. Only the
    /// straight-line instructions of the store's own expression are
    /// inspected (no branch can land between them: conditionals compile to
    /// `Select`), and anything not recognised keeps the `DropXz`. A loop
    /// counter's `i = i + 1` / `i++` therefore costs nothing extra.
    pub(super) fn stored_value_two_state(&self, reg: RegId) -> bool {
        let insns = &self.insns;
        let mut end = insns.len();
        while end > 0
            && matches!(
                insns[end - 1],
                Insn::Resize(r, _) | Insn::SetSigned(r) | Insn::ClearSigned(r) if r == reg
            )
        {
            end -= 1;
        }
        let home = |r: RegId| {
            matches!(
                self.local_kinds.get(&r),
                Some(LocalKind::Int {
                    two_state: true,
                    ..
                })
            )
        };
        // `r` as defined by the instructions before index `upto` (a short
        // window of the same expression).
        let operand = |r: RegId, upto: usize| -> bool {
            if home(r) {
                return true;
            }
            insns[upto.saturating_sub(4)..upto]
                .iter()
                .rev()
                .find_map(|i| match i {
                    Insn::LoadConst(d, v) if *d == r => Some(!v.has_xz() && !v.is_real),
                    i if Self::dest_reg(i) == Some(r)
                        || Self::in_place_reg(i) == Some(r)
                        || matches!(i, Insn::EvalExprFallback(fb) if fb.dest == r)
                        || matches!(i, Insn::QueuePop(d, ..) if *d == r)
                        || matches!(i, Insn::StmtFallback(..))
                        || matches!(i, Insn::InitLocalColl(..)) =>
                    {
                        Some(false)
                    }
                    _ => None,
                })
                .unwrap_or(false)
        };
        let def_known = |at: usize, d: RegId| -> bool {
            match &insns[at] {
                Insn::LoadConst(x, v) if *x == d => !v.has_xz() && !v.is_real,
                Insn::Add(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Sub(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Mul(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::BitAnd(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::BitOr(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::BitXor(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Shl(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Shr(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Eq(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Neq(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Lt(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Leq(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Gt(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }, Insn::Geq(x, a, b) if *x == d => {
                    operand(*a, at) && operand(*b, at)
                }
                Insn::BitNot(x, a) if *x == d => operand(*a, at),
                _ => false,
            }
        };
        let Some(last) = end.checked_sub(1) else {
            return false;
        };
        match &insns[last] {
            Insn::Move(d, src) if *d == reg => {
                home(*src) || (last > 0 && def_known(last - 1, *src))
            }
            _ => def_known(last, reg),
        }
    }

    /// Is any register-backed name in scope, or are we inside an inlined
    /// body? Only then can a fallback need to carry locals (or be unable
    /// to): everywhere else fallbacks are emitted exactly as they always were.
    pub(super) fn fb_live(&self) -> bool {
        // A method body always has register-backed state (`this`, formals,
        // the result cell), and a fallback that could `return` must be
        // refused even where it names none of it.
        self.method_mode
            || !self.local_var_regs.is_empty()
            || !self.local_const_vars.is_empty()
            || !self.local_array_regs.is_empty()
            || !self.local_var_array.is_empty()
            || !self.inlining_stack.is_empty()
    }

    /// The register-backed locals a fallback over the scanned fragment must
    /// carry, or why it cannot be emitted at all. Unrolled loop constants
    /// are loaded into fresh registers here, so call this only once the
    /// fallback is certain to be emitted next.
    pub(super) fn fb_carry(
        &mut self,
        scan: &super::fb_scan::FbScan,
    ) -> Result<FbLocals, &'static str> {
        use super::fb_scan::{DEFER, HIER, NBA, SEL, WRITE};
        if let Some(why) = scan.bad {
            return Err(why);
        }
        // §7.4, §7.5: a frame array has no by-name storage the interpreter
        // could read or write.
        if !self.frame_array_vars.is_empty()
            && (scan.names.iter().any(|(n, _)| self.frame_array_vars.contains_key(n.as_str()))
                || scan.decls.iter().any(|d| self.frame_array_vars.contains_key(d.as_str())))
        {
            return Err("fb_frame_array");
        }
        // A process-frame import already lives in the interpreter's frame; a
        // carried frame on top would hide it.
        if !self.process_local_names.is_empty() {
            return Err("fb_process_locals");
        }
        if self.inline_foreign > 0 {
            return Err("fb_foreign_inline");
        }
        let is_local = |c: &Self, n: &str| {
            c.local_var_regs.contains_key(n)
                || c.local_const_vars.contains_key(n)
                || c.local_array_regs.contains_key(n)
                || c.local_var_array.contains_key(n)
        };
        // A declaration inside the fragment would land in the carried frame
        // and be copied back over the outer local of the same name.
        if scan.decls.iter().any(|d| is_local(self, d)) {
            return Err("fb_decl_shadows_local");
        }
        let mut consts: Vec<(Arc<str>, Value, LocalKind)> = Vec::new();
        let mut out: Vec<FbLocal> = Vec::new();
        for (name, flags) in &scan.names {
            let flags = *flags;
            if !is_local(self, name) {
                continue;
            }
            let unkinded = self
                .local_var_regs
                .get(name)
                .is_some_and(|(r, _)| !self.local_kinds.contains_key(r));
            let bound = self.method_bound_names.contains(name);
            // The activation records the outer declaration's class, not a
            // nested block's redeclaration of the name.
            if bound
                && self
                    .local_var_regs
                    .get(name)
                    .is_some_and(|(r, _)| self.method_shadowing_regs.contains(r))
            {
                return Err("fb_shadowed_handle");
            }
            // A nested-block handle carries its declared class instead.
            let nested_class = (!bound)
                .then(|| self.method_handle_local_types.get(name))
                .flatten()
                .filter(|c| !c.contains('#'))
                .map(|c| Arc::<str>::from(c.as_str()));
            let handle_local = self.method_mode
                && self.method_handle_names.contains(name)
                && (bound || nested_class.is_some())
                && unkinded;
            // A carried handle is the base of its member accesses: the
            // interpreter reads it from the carried frame.
            if flags & NBA != 0
                || (flags & HIER != 0 && !handle_local && !self.vif_registers.contains_key(name))
            {
                return Err("fb_local_by_path");
            }
            if flags & DEFER != 0 {
                return Err("fb_local_deferred");
            }
            // Same precedence as `compile_expr`: an unrolled constant first.
            if let Some(v) = self.local_const_vars.get(name) {
                if flags & WRITE != 0 {
                    return Err("fb_const_local_write");
                }
                let Some(&kind) = self.local_const_kinds.get(name) else {
                    return Err("fb_local_untyped");
                };
                if flags & SEL != 0 && !matches!(kind, LocalKind::Int { .. }) {
                    return Err("fb_local_select");
                }
                consts.push((Arc::from(name.as_str()), v.clone(), kind));
                continue;
            }
            let Some(&(reg, _)) = self.local_var_regs.get(name) else {
                return Err("fb_local_array");
            };
            let kind = match self.local_kinds.get(&reg) {
                Some(&kind) => kind,
                None if handle_local => LocalKind::Handle,
                None => return Err("fb_local_untyped"),
            };
            if flags & SEL != 0
                && (!matches!(kind, LocalKind::Int { .. })
                    || self.local_var_elem.contains_key(name))
            {
                return Err("fb_local_select");
            }
            // An unrolled `foreach` index is folded as a constant elsewhere
            // in the iteration.
            if flags & WRITE != 0 && self.const_var_binds.contains_key(name) {
                return Err("fb_const_local_write");
            }
            out.push(FbLocal {
                name: Arc::from(name.as_str()),
                reg,
                kind,
                via_binding: self.method_mode && self.method_writeback_names.contains(name),
                class: if handle_local { nested_class } else { None },
            });
        }
        for (name, v, kind) in consts {
            let r = self.alloc_reg();
            self.emit(Insn::LoadConst(r, Box::new(v)));
            out.push(FbLocal {
                name,
                reg: r,
                kind,
                via_binding: false,
                class: None,
            });
        }
        Ok(out.into_boxed_slice())
    }

    /// Per-argument "binds an input formal" for a call to the user
    /// subroutine `name` (`FbScan::callee_inputs`): None unless every
    /// declaration the interpreter could resolve the name to — the one in
    /// the block's own scope and the bare one — agrees.
    fn callee_input_dirs(
        tasks: Option<&HashMap<String, TaskDeclaration>>,
        functions: Option<&HashMap<String, FunctionDeclaration>>,
        scope: Option<&str>,
        name: &str,
    ) -> Option<Vec<bool>> {
        let dirs = |key: &str| -> Option<Vec<bool>> {
            let ports = tasks
                .and_then(|t| t.get(key))
                .map(|td| &td.ports)
                .or_else(|| functions.and_then(|f| f.get(key)).map(|fd| &fd.ports))?;
            Some(
                ports
                    .iter()
                    .map(|p| matches!(p.direction, PortDirection::Input))
                    .collect(),
            )
        };
        let scoped = scope.and_then(|sc| dirs(&format!("{sc}.{name}")));
        let bare = dirs(name);
        match (scoped, bare) {
            (Some(a), Some(b)) => (a == b).then_some(a),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    /// Scan a fallback fragment (see `FbScan`), resolving the formal
    /// directions of the subroutines it calls.
    pub(super) fn fb_scan_with<F: FnOnce(&mut super::fb_scan::FbScan<'_>)>(
        &self,
        f: F,
    ) -> super::fb_scan::FbScan<'static> {
        let (tasks, functions) = (self.tasks, self.functions);
        let scope = self.scope_hint.clone();
        let look = move |n: &str| Self::callee_input_dirs(tasks, functions, scope.as_deref(), n);
        let mut scan = super::fb_scan::FbScan::new(Some(&look));
        f(&mut scan);
        scan.detach()
    }

    /// `fb_carry` for a statement fallback.
    pub(super) fn fb_stmt_locals(&mut self, stmt: &Statement) -> Result<FbLocals, &'static str> {
        // A declaration run by the interpreter would live in the carried
        // frame and vanish with it, while the statements after it still
        // need the variable.
        if matches!(
            stmt.kind,
            StatementKind::VarDecl { .. } | StatementKind::ParamDecl { .. }
        ) {
            return Err("fb_decl_escapes");
        }
        let scan = self.fb_scan_with(|s| s.stmt(stmt));
        // Inside an inlined body `%m` must name the task: a scope-printing
        // fallback is wrapped in the task's name (see `m_labels`), which a
        // `disable` in the same statement rules out.
        if !self.inlining_stack.is_empty()
            && Self::stmt_names_scope(stmt).is_none()
            && Self::stmt_prints_scope(stmt)
        {
            return Err("fb_inline_scope_name");
        }
        let locals = self.fb_carry(&scan)?;
        // §6.21: a static local of a process block declared in the fragment
        // would be created in the carried frame, afresh at every entry; the
        // enclosing block then stays with the interpreter whole.
        if !locals.is_empty()
            && !self.method_mode
            && self.inlining_stack.is_empty()
            && declares_static(stmt)
        {
            return Err("fb_static_block_local");
        }
        Ok(locals)
    }

    /// §6.21, §13.3.1: does a static subroutine body, or any block nested in
    /// it, declare a variable whose value can carry from one call to the next?
    pub(super) fn stmts_carry_static(stmts: &[Statement]) -> bool {
        fn nested(s: &Statement) -> bool {
            match &s.kind {
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    BytecodeCompiler::stmts_carry_static(stmts)
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => nested(then_stmt) || else_stmt.as_ref().is_some_and(|e| nested(e)),
                StatementKind::Case { items, .. } => items.iter().any(|it| nested(&it.stmt)),
                StatementKind::For { body, .. }
                | StatementKind::Foreach { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body }
                | StatementKind::TimingControl { stmt: body, .. }
                | StatementKind::Wait { stmt: body, .. } => nested(body),
                _ => false,
            }
        }
        Self::block_has_carried_static(stmts, None) || stmts.iter().any(nested)
    }

    /// §6.21: does a process block declare a static local whose value can
    /// carry from one activation to the next (see `static_local_carries`)?
    pub(super) fn block_has_carried_static(stmts: &[Statement], caller: Option<&Self>) -> bool {
        !Self::carried_static_decls(stmts, caller).is_empty()
    }

    /// §6.21: the static locals a process block declares whose value can
    /// carry from one activation to the next, in declaration order.
    pub(super) fn carried_static_decls<'s>(
        stmts: &'s [Statement],
        caller: Option<&Self>,
    ) -> Vec<&'s crate::ast::stmt::VarDeclarator> {
        let mut out = Vec::new();
        // §13.5: judged on a copy in which each call statement's plain output
        // actuals are written whole after the call (`outputs_as_writes`).
        let judged: Option<Vec<Statement>> = caller.map(|c| c.outputs_as_writes(stmts));
        for (i, s) in stmts.iter().enumerate() {
            let StatementKind::VarDecl {
                lifetime,
                declarators,
                data_type,
            } = &s.kind
            else {
                continue;
            };
            if matches!(lifetime, Some(crate::ast::types::Lifetime::Automatic)) {
                continue;
            }
            // An initializer without an explicit `static` runs at every
            // entry (see the interpreter's VarDecl).
            let explicit = matches!(lifetime, Some(crate::ast::types::Lifetime::Static));
            out.extend(declarators.iter().filter(|d| match &d.init {
                Some(_) => explicit,
                None => {
                    let rest = &stmts[i + 1..];
                    let judged_rest = judged.as_deref().map_or(rest, |j| &j[i + 1..]);
                    !caller.is_some_and(|c| c.first_call_copies_output(&d.name.name, rest))
                        && Self::static_local_carries(&d.name.name, Some(data_type), judged_rest)
                }
            }));
        }
        out
    }

    /// §13.5, §13.5.2: `stmts` as the carry analysis reads it. A call
    /// statement of a task or void function whose formals are all inputs
    /// or outputs copies each output back to its actual when it returns,
    /// after reading the inputs, so `f(a, x)` with `x` an output is read as
    /// `f(a, 0); x = 0;`: the inputs keep their reads, and a plain variable
    /// actual of an output is written whole. Any other call is left as
    /// written. The copy is for the analysis only and keeps the shape of
    /// `stmts` (one statement for one statement).
    pub(super) fn outputs_as_writes(&self, stmts: &[Statement]) -> Vec<Statement> {
        let mut out = stmts.to_vec();
        for s in &mut out {
            self.outputs_as_writes_in(s);
        }
        out
    }

    fn outputs_as_writes_in(&self, s: &mut Statement) {
        let span = s.span;
        if let StatementKind::Expr(e) = &s.kind
            && let ExprKind::Call(call) = &e.kind
            && let Some(rewritten) = self.call_outputs_as_writes(call, span)
        {
            *s = rewritten;
            return;
        }
        match &mut s.kind {
            StatementKind::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                self.outputs_as_writes_in(then_stmt);
                if let Some(e) = else_stmt {
                    self.outputs_as_writes_in(e);
                }
            }
            StatementKind::Case { items, .. } => {
                for it in items {
                    self.outputs_as_writes_in(&mut it.stmt);
                }
            }
            StatementKind::For { body, .. }
            | StatementKind::Foreach { body, .. }
            | StatementKind::While { body, .. }
            | StatementKind::DoWhile { body, .. }
            | StatementKind::Repeat { body, .. }
            | StatementKind::Forever { body } => self.outputs_as_writes_in(body),
            StatementKind::SeqBlock { stmts, .. } => {
                for c in stmts.iter_mut() {
                    self.outputs_as_writes_in(c);
                }
            }
            _ => {}
        }
    }

    /// `f(a, x)` as `begin f(a, 0); x = 0; end` (see `outputs_as_writes`);
    /// None when the call is not of that kind.
    fn call_outputs_as_writes(
        &self,
        call: &crate::ast::expr::CallData,
        span: crate::ast::Span,
    ) -> Option<Statement> {
        let ExprKind::Ident(h) = &call.func.kind else {
            return None;
        };
        if h.root.is_some() || h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return None;
        }
        let name = Self::hier_raw_name(h);
        let ports = match (
            self.tasks.and_then(|t| t.get(&name)),
            self.functions.and_then(|f| f.get(&name)),
        ) {
            (Some(td), _) => &td.ports,
            (None, Some(fd)) if matches!(fd.return_type, crate::ast::types::DataType::Void(_)) => {
                &fd.ports
            }
            _ => return None,
        };
        if ports.len() != call.args.len()
            || ports
                .iter()
                .any(|p| !matches!(p.direction, PortDirection::Input | PortDirection::Output))
        {
            return None;
        }
        let zero = || {
            Expression::new(
                ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Real(0.0))),
                span,
            )
        };
        let mut args = call.args.clone();
        let mut writes: Vec<Statement> = Vec::new();
        for (p, a) in ports.iter().zip(args.iter_mut()) {
            if !matches!(p.direction, PortDirection::Output) {
                continue;
            }
            let plain = matches!(&a.kind, ExprKind::Ident(ah)
                if ah.root.is_none() && ah.path.len() == 1 && ah.path[0].selects.is_empty());
            if !plain {
                return None;
            }
            writes.push(Statement::new(
                StatementKind::BlockingAssign {
                    lvalue: a.clone(),
                    rvalue: zero(),
                },
                span,
            ));
            *a = zero();
        }
        if writes.is_empty() {
            return None;
        }
        let mut stmts = vec![Statement::new(
            StatementKind::Expr(Expression::new(
                ExprKind::Call(Box::new(crate::ast::expr::CallData {
                    func: call.func.clone(),
                    args,
                })),
                span,
            )),
            span,
        )];
        stmts.extend(writes);
        Some(Statement::new(
            StatementKind::SeqBlock {
                name: None,
                stmts: stmts.into(),
            },
            span,
        ))
    }

    /// §6.21: whether a block whose static locals `carried` carry from one
    /// activation to the next can keep them in registers, seeded from each
    /// variable's cell after its declaration and written back at the block's
    /// end: plain values with at most a literal initializer, outside a process that
    /// waits, never the target of a nonblocking assignment, in a block every
    /// path of which ends at its end (no `return`, no `break` or `continue`
    /// of an enclosing loop, no `disable` of an enclosing block).
    pub(super) fn static_cells_fit(
        &self,
        stmts: &[Statement],
        label: Option<&crate::ast::Identifier>,
        carried: &[&crate::ast::stmt::VarDeclarator],
    ) -> bool {
        if self.allow_waits
            || carried
                .iter()
                .any(|d| d.init.as_ref().is_some_and(|e| !matches!(e.kind, ExprKind::Number(_))) || !d.dimensions.is_empty())
        {
            return false;
        }
        /// The variable an assignment target writes.
        fn root(e: &Expression, out: &mut Vec<String>) {
            match &e.kind {
                ExprKind::Ident(h) => {
                    if let Some(seg) = h.path.first() {
                        out.push(seg.name.name.clone());
                    }
                }
                ExprKind::Index { expr, .. } => { root(expr, out) },
            ExprKind::RangeSelect(bx_range_select) => { let expr = &bx_range_select.expr; root(expr, out) },
            ExprKind::MemberAccess(bx_member_access) => { let expr = &bx_member_access.expr; root(expr, out) },
                ExprKind::Concatenation(parts) => parts.iter().for_each(|p| root(p, out)),
                _ => {}
            }
        }
        /// Whether some path of `s` leaves the block other than at its end,
        /// or a nonblocking assignment writes one of `carried`.
        fn escapes(
            s: &Statement,
            in_loop: bool,
            inside: &[String],
            carried: &[&crate::ast::stmt::VarDeclarator],
        ) -> bool {
            match &s.kind {
                StatementKind::Return(_) => return true,
                StatementKind::Break | StatementKind::Continue => return !in_loop,
                StatementKind::Disable(h) => {
                    return h
                        .path
                        .last()
                        .is_none_or(|seg| !inside.contains(&seg.name.name));
                }
                StatementKind::NonblockingAssign { lvalue, .. } => {
                    let mut roots = Vec::new();
                    root(lvalue, &mut roots);
                    return roots
                        .iter()
                        .any(|r| carried.iter().any(|d| &d.name.name == r));
                }
                _ => {}
            }
            let in_loop = in_loop
                || matches!(
                    s.kind,
                    StatementKind::For { .. }
                        | StatementKind::Foreach { .. }
                        | StatementKind::While { .. }
                        | StatementKind::DoWhile { .. }
                        | StatementKind::Repeat { .. }
                        | StatementKind::Forever { .. }
                );
            let mut out = false;
            let known = stmt_children(s, &mut |c| out |= escapes(c, in_loop, inside, carried));
            out || !known
        }
        fn labels(s: &Statement, out: &mut Vec<String>) {
            if let StatementKind::SeqBlock { name: Some(n), .. }
            | StatementKind::ParBlock { name: Some(n), .. } = &s.kind
            {
                out.push(n.name.clone());
            }
            stmt_children(s, &mut |c| labels(c, out));
        }
        let mut inside: Vec<String> = label.map(|l| l.name.clone()).into_iter().collect();
        for s in stmts {
            labels(s, &mut inside);
        }
        if stmts.iter().any(|s| escapes(s, false, &inside, carried)) {
            return false;
        }
        // A path through a block label (`blk.v`) reads the variable itself,
        // which holds the value of the activation before until the block
        // ends.
        let scan = self.fb_scan_with(|sc| stmts.iter().for_each(|s| sc.stmt(s)));
        !scan.names.iter().any(|(head, flags)| {
            flags & super::fb_scan::HIER != 0
                && (inside.iter().any(|l| {
                    head == l
                        || head
                            .strip_suffix(l.as_str())
                            .is_some_and(|p| p.ends_with('.'))
                }) || carried.iter().any(|d| {
                    d.name
                        .name
                        .strip_prefix(head.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
                }))
        })
    }

    /// §6.21: a loop of a process block runs compiled on its own, apart
    /// from the block around it, so the static locals the block declares
    /// before it (`logic [31:0] rnd;` in an unnamed `initial`) are not in
    /// scope there. Bind those the loop uses, for which `live` holds (the
    /// interpreter keeps the variable in its cell of that name), as the
    /// carried statics of a compiled block are: the declaration compiled
    /// without its initializer, the register seeded from the cell, and
    /// written back by `store_block_statics` after the loop. None when one
    /// cannot be held in a register; Some(empty) when there is nothing to
    /// bind or the loop could leave or observe the variable other than
    /// through the register (`static_cells_fit`).
    pub fn bind_block_statics(
        &mut self,
        preceding: &[Statement],
        body: &Statement,
        live: &dyn Fn(&str) -> bool,
    ) -> Option<Vec<(String, RegId)>> {
        let scan = self.fb_scan_with(|sc| sc.stmt(body));
        let used = |n: &str| scan.names.iter().any(|(head, _)| head == n);
        let mut decls: Vec<Statement> = Vec::new();
        for s in preceding {
            let StatementKind::VarDecl {
                lifetime,
                declarators,
                data_type,
            } = &s.kind
            else {
                continue;
            };
            if matches!(lifetime, Some(crate::ast::types::Lifetime::Automatic)) {
                continue;
            }
            let picked: Vec<crate::ast::stmt::VarDeclarator> = declarators
                .iter()
                .filter(|d| {
                    let n = d.name.name.as_str();
                    d.dimensions.is_empty()
                        && !n.contains('.')
                        && used(n)
                        && !self.local_var_regs.contains_key(n)
                        && live(n)
                })
                .map(|d| crate::ast::stmt::VarDeclarator {
                    init: None,
                    ..d.clone()
                })
                .collect();
            if !picked.is_empty() {
                decls.push(Statement::new(
                    StatementKind::VarDecl {
                        lifetime: *lifetime,
                        declarators: picked,
                        data_type: data_type.clone(),
                    },
                    s.span,
                ));
            }
        }
        let carried: Vec<&crate::ast::stmt::VarDeclarator> = decls
            .iter()
            .flat_map(|s| match &s.kind {
                StatementKind::VarDecl { declarators, .. } => declarators.iter(),
                _ => [].iter(),
            })
            .collect();
        if carried.is_empty() || !self.static_cells_fit(std::slice::from_ref(body), None, &carried)
        {
            return Some(Vec::new());
        }
        let mut cells = Vec::new();
        for s in &decls {
            let StatementKind::VarDecl {
                declarators,
                data_type,
                ..
            } = &s.kind
            else {
                continue;
            };
            if !self.compile_stmt(s) {
                return None;
            }
            for d in declarators {
                let (reg, default) = self.static_cell_reg(&d.name.name, data_type)?;
                self.emit(Insn::LoadStaticLocal(
                    reg,
                    Box::new((d.name.name.as_str().into(), default)),
                ));
                cells.push((d.name.name.clone(), reg));
            }
        }
        Some(cells)
    }

    /// Write back the statics `bind_block_statics` bound, after the loop.
    pub fn store_block_statics(&mut self, cells: &[(String, RegId)]) {
        for (name, reg) in cells {
            self.emit(Insn::StoreStaticLocal(StoreStaticLocalData::boxed(
                name.as_str().into(),
                *reg,
            )));
        }
    }

    /// The register a carried static local's compiled declaration bound,
    /// with the declared default; None for a local not held in one plain
    /// register (a string, class handle, array or collection). A real is
    /// one: its register holds the real value the cell keeps (§6.12).
    pub(super) fn static_cell_reg(
        &self,
        name: &str,
        dt: &crate::ast::types::DataType,
    ) -> Option<(RegId, Value)> {
        if self.local_var_is_string.contains(name)
            || self.local_array_regs.contains_key(name)
            || self.local_coll_names.contains(name)
            || self.method_handle_names.contains(name)
        {
            return None;
        }
        let &(reg, w) = self.local_var_regs.get(name)?;
        Some((reg, self.type_default_value(dt, w)))
    }

    /// §6.21: bind as registers the static variables of the process's
    /// blocks that the process loop `stmt` names. `cell_type` gives the
    /// declared type of the variable whose cell a name is (the name the loop
    /// spells it with), or None for a name that is not one; it is asked only
    /// for the names the loop uses, so the work follows the loop, not the
    /// number of block variables in the design. Each is loaded from its cell
    /// here and written back by
    /// `store_static_cells`: the loop runs to its end without suspending,
    /// so nothing else writes the cell meanwhile. Only integral variables
    /// are taken, and only where nothing else could be meant by the name:
    /// not a signal, a parameter, a register local, a hierarchical path, or
    /// a declaration inside `stmt` (a `for` variable or a nested block's
    /// own variable). A name left out fails to resolve, so the loop stays
    /// interpreted.
    pub fn load_static_cells(
        &mut self,
        stmt: &Statement,
        cell_type: &dyn Fn(&str) -> Option<crate::ast::types::DataType>,
    ) {
        use super::fb_scan::HIER;
        if self.method_mode || !self.inlining_stack.is_empty() {
            return;
        }
        let scan = self.fb_scan_with(|s| s.stmt(stmt));
        let mut names: Vec<&str> = scan
            .names
            .iter()
            .filter(|(n, flags)| flags & HIER == 0 && !scan.decls.contains(n))
            .map(|(n, _)| n.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            let Some(dt) = cell_type(name) else {
                continue;
            };
            let integral = match &dt {
                crate::ast::types::DataType::IntegerAtom { .. } => true,
                crate::ast::types::DataType::IntegerVector { dimensions, .. } => {
                    dimensions.len() <= 1
                }
                _ => false,
            };
            let ident = crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: name.to_string(),
                        span: stmt.span,
                    },
                    selects: Vec::new(),
                    scoped: false,
                }],
                span: stmt.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            };
            if !integral
                || self.local_var_regs.contains_key(name)
                || self.lookup_signal_id(&ident).is_some()
                || self.lookup_param_value(&ident).is_some()
            {
                continue;
            }
            let decl = Statement::new(
                StatementKind::VarDecl {
                    data_type: dt.clone(),
                    lifetime: None,
                    declarators: vec![crate::ast::stmt::VarDeclarator {
                        name: crate::ast::Identifier {
                            name: name.to_string(),
                            span: stmt.span,
                        },
                        dimensions: Vec::new(),
                        init: None,
                        decl: crate::ast::binding::Bound::UNSET,
                        span: stmt.span,
                    }],
                },
                stmt.span,
            );
            let start = self.insns.len();
            if !self.compile_stmt(&decl) {
                self.truncate_insns(start);
                continue;
            }
            match self.static_cell_reg(name, &dt) {
                Some((reg, default)) => {
                    self.emit(Insn::LoadStaticLocal(reg, Box::new((name.into(), default))));
                    self.loop_static_cells.push((name.to_string(), reg));
                }
                // Not held in one plain register: leave the binding unused
                // and the name unresolved (no other kind is admitted above).
                None => {
                    self.local_var_regs.remove(name);
                }
            }
        }
    }

    /// Write the registers `load_static_cells` bound back to their cells,
    /// where the loop ends.
    pub fn store_static_cells(&mut self) {
        for (name, reg) in std::mem::take(&mut self.loop_static_cells) {
            self.emit(Insn::StoreStaticLocal(StoreStaticLocalData::boxed(
                name.as_str().into(),
                reg,
            )));
        }
    }

    /// §13.5.1: a function copies its output back before the next statement.
    /// A whole local used solely as that output cannot carry an old value
    /// into the rest of the block. Only simple positional actuals prove it.
    /// The block's other declarations, and calls of the same shape that do
    /// not name the local, may come first.
    fn first_call_copies_output(&self, local: &str, rest: &[Statement]) -> bool {
        for s in rest {
            match &s.kind {
                StatementKind::VarDecl { declarators, .. }
                    if declarators.iter().all(|d| d.init.is_none()) => {}
                _ => match self.call_writes_output(local, s) {
                    Some(written) => return written,
                    None => continue,
                },
            }
        }
        false
    }

    /// For a void function call statement with simple positional actuals:
    /// `Some(true)` when it copies an output back to `local`, `Some(false)`
    /// when it otherwise names `local`, and `None` when it does not name it.
    /// `Some(false)` for any other statement.
    fn call_writes_output(&self, local: &str, s: &Statement) -> Option<bool> {
        let Statement {
            kind: StatementKind::Expr(call),
            ..
        } = s
        else {
            return Some(false);
        };
        let ExprKind::Call(bx_call) = &call.kind else {
            return Some(false);
        };let (func, args) = (&bx_call.func, &bx_call.args);
        let ExprKind::Ident(h) = &func.kind else {
            return Some(false);
        };
        if h.root.is_some() || h.path.iter().any(|seg| !seg.selects.is_empty()) {
            return Some(false);
        }
        let name = Self::hier_raw_name(h);
        let Some(fd) = self.functions.and_then(|f| f.get(&name)) else {
            return Some(false);
        };
        if fd.ports.len() != args.len()
            || !matches!(fd.return_type, crate::ast::types::DataType::Void(_))
        {
            return Some(false);
        }
        let mut written = None;
        for (port, actual) in fd.ports.iter().zip(args) {
            match &actual.kind {
                ExprKind::Ident(h)
                    if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
                {
                    if h.path[0].name.name == local {
                        if port.direction != PortDirection::Output {
                            return Some(false);
                        }
                        written = Some(true);
                    }
                }
                ExprKind::Number(_) => {}
                _ => return Some(false),
            }
        }
        written
    }

    /// §6.21: does a subroutine body declare, at any depth, a static
    /// variable whose value can carry from one call to the next? `auto` is
    /// the subroutine's lifetime: in an automatic one only a variable
    /// declared `static` is static.
    pub(super) fn body_has_carried_static(stmts: &[Statement], auto: bool) -> bool {
        use crate::ast::types::Lifetime;
        fn nested(s: &Statement, auto: bool) -> bool {
            match &s.kind {
                StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                    BytecodeCompiler::body_has_carried_static(stmts, auto)
                }
                StatementKind::If {
                    then_stmt,
                    else_stmt,
                    ..
                } => nested(then_stmt, auto) || else_stmt.as_ref().is_some_and(|e| nested(e, auto)),
                StatementKind::Case { items, .. } => items.iter().any(|it| nested(&it.stmt, auto)),
                StatementKind::For { body, .. }
                | StatementKind::Foreach { body, .. }
                | StatementKind::While { body, .. }
                | StatementKind::DoWhile { body, .. }
                | StatementKind::Repeat { body, .. }
                | StatementKind::Forever { body }
                | StatementKind::TimingControl { stmt: body, .. }
                | StatementKind::Wait { stmt: body, .. } => nested(body, auto),
                _ => false,
            }
        }
        stmts.iter().enumerate().any(|(i, s)| match &s.kind {
            StatementKind::VarDecl {
                lifetime,
                declarators,
                data_type,
            } => {
                let explicit = matches!(lifetime, Some(Lifetime::Static));
                let is_static = explicit || (!auto && lifetime.is_none());
                is_static
                    && declarators.iter().any(|d| {
                        // Hoisted static cells are hierarchically observable
                        // even when this call writes them before reading.
                        (explicit && d.name.name.contains('.'))
                            || match &d.init {
                                Some(_) => explicit,
                                None => Self::static_local_carries(
                                    &d.name.name,
                                    Some(data_type),
                                    &stmts[i + 1..],
                                ),
                            }
                    })
            }
            _ => nested(s, auto),
        })
    }

    /// §6.21: can a STATIC variable `name`, declared just before `rest`,
    /// carry a value from one execution of its declaration to the next?
    /// Not when every path writes it whole (`t = e`, `for (t = e; ...)`,
    /// both arms of an `if`, every arm of a `case` with a default) before
    /// anything reads it — a loop body or a branch that writes it first
    /// only may write it — giving it a fresh value on every entry is then
    /// unobservable. So are constant selects that, one after another and
    /// none of them reading it, together write every bit of a vector `dt`
    /// declares with constant bounds (`n[0] = a[7]; ... n[7] = a[0];`).
    /// Conservative: any other first use carries.
    pub(crate) fn static_local_carries(
        name: &str,
        dt: Option<&crate::ast::types::DataType>,
        rest: &[Statement],
    ) -> bool {
        /// The labels of a vector not yet written by the constant selects
        /// met so far, on the straight-line path from the declaration.
        struct Cover {
            /// Lowest and highest label.
            lo: i64,
            hi: i64,
            /// One flag per label from `lo`: written yet.
            done: Vec<bool>,
            /// Labels still to write.
            left: usize,
        }
        impl Cover {
            /// §7.4.1: the labels of a vector declared with one packed
            /// dimension of constant bounds, or of an integer atom.
            fn of(dt: &crate::ast::types::DataType) -> Option<Cover> {
                use crate::ast::types::{DataType, PackedDimension};
                let (lo, hi) = match dt {
                    DataType::IntegerVector { dimensions, .. }
                    | DataType::Implicit { dimensions, .. } => {
                        let [PackedDimension::Range { left, right, .. }] = dimensions.as_slice()
                        else {
                            return None;
                        };
                        let l = crate::compiler::elaborate::const_eval_i64_with_params(left, None)?;
                        let r =
                            crate::compiler::elaborate::const_eval_i64_with_params(right, None)?;
                        (l.min(r), l.max(r))
                    }
                    DataType::IntegerAtom { .. } => {
                        let w = crate::compiler::elaborate::resolve_type_width(dt, None, None);
                        (0, i64::from(w) - 1)
                    }
                    _ => return None,
                };
                // A bound in the millions is no hand-written selects' work.
                let n = usize::try_from(hi.checked_sub(lo)?.checked_add(1)?)
                    .ok()
                    .filter(|&n| (1..=1 << 16).contains(&n))?;
                Some(Cover {
                    lo,
                    hi,
                    done: vec![false; n],
                    left: n,
                })
            }
            /// Note labels `a..=b` written (clipped to the vector); true
            /// once every label is.
            fn write(&mut self, a: i64, b: i64) -> bool {
                for l in a.min(b).max(self.lo)..=a.max(b).min(self.hi) {
                    let slot = &mut self.done[(l - self.lo) as usize];
                    if !*slot {
                        *slot = true;
                        self.left -= 1;
                    }
                }
                self.left == 0
            }
        }
        /// §11.5.1: the labels a select of `name` with constant bounds
        /// writes (`n[3]`, `n[7:4]`, `n[4 +: 4]`, `n[7 -: 4]`).
        fn const_select(name: &str, lv: &Expression) -> Option<(i64, i64)> {
            let k =
                |e: &Expression| crate::compiler::elaborate::const_eval_i64_with_params(e, None);
            let (base, a, b) = match &lv.kind {
                ExprKind::Index { expr, index } => {
                    let i = k(index)?;
                    (expr, i, i)
                }
                ExprKind::RangeSelect(bx_range_select1) => {let (expr, kind, left, right) = (&bx_range_select1.expr, &bx_range_select1.kind, &bx_range_select1.left, &bx_range_select1.right);
                    let (a, n) = (k(left)?, k(right)?);
                    match kind {
                        RangeKind::Constant => (expr, a, n),
                        RangeKind::IndexedUp if n > 0 => (expr, a, a.checked_add(n - 1)?),
                        RangeKind::IndexedDown if n > 0 => (expr, a.checked_sub(n - 1)?, a),
                        _ => return None,
                    }
                }
                _ => return None,
            };
            whole(name, base).then_some((a, b))
        }
        fn names(name: &str, f: &dyn Fn(&mut super::fb_scan::FbScan)) -> bool {
            let mut sc = super::fb_scan::FbScan::new(None);
            f(&mut sc);
            sc.bad.is_some() || sc.names.iter().any(|(n, _)| n == name)
        }
        fn whole(name: &str, lv: &Expression) -> bool {
            matches!(&lv.kind, ExprKind::Ident(h)
                if h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && h.path[0].name.name == name)
        }
        /// How a statement first uses the variable.
        #[derive(Clone, Copy, PartialEq)]
        enum Use {
            /// Not at all.
            None,
            /// Writes it whole before anything reads it.
            Write,
            /// May write it (a loop body, one branch), never reads it first.
            Maybe,
            /// May read it (or write part of it) first.
            Read,
        }
        fn branches(us: &[Use], all_paths: bool) -> Use {
            if us.contains(&Use::Read) {
                Use::Read
            } else if all_paths && us.iter().all(|u| *u == Use::Write) {
                Use::Write
            } else if us.iter().all(|u| *u == Use::None) {
                Use::None
            } else {
                Use::Maybe
            }
        }
        /// A loop body, run zero or more times after `control` is read.
        fn looped(name: &str, control_reads: bool, body: &Statement) -> Use {
            if control_reads {
                return Use::Read;
            }
            match first_use(name, body, None) {
                Use::Read => Use::Read,
                _ => Use::Maybe,
            }
        }
        /// `cover`: the labels left to write, for a statement on the
        /// straight-line path (None inside a branch or a loop, whose writes
        /// may not run).
        fn first_use(name: &str, s: &Statement, cover: Option<&mut Cover>) -> Use {
            let reads = |e: &Expression| names(name, &|sc| sc.expr(e));
            // Control transfers the scan refuses on their own.
            match &s.kind {
                StatementKind::Break | StatementKind::Continue | StatementKind::Return(None) => {
                    return Use::None;
                }
                StatementKind::Return(Some(e)) => {
                    return if reads(e) { Use::Read } else { Use::None };
                }
                _ => {}
            }
            // A wait (refused by the scan, as it suspends): its control,
            // then its statement.
            let control_reads = |c: &crate::ast::stmt::TimingControl| -> bool {
                use crate::ast::stmt::{EventControl as EC, TimingControl as TC};
                match c {
                    TC::Delay(e) => reads(e),
                    TC::Event(EC::Star | EC::ParenStar) => true,
                    TC::Event(EC::Identifier(id)) => id.name == name,
                    TC::Event(EC::HierIdentifier(e)) => reads(e),
                    TC::Event(EC::EventExpr(es)) => es
                        .iter()
                        .any(|ee| reads(&ee.expr) || ee.iff.as_ref().is_some_and(|i| reads(i))),
                }
            };
            match &s.kind {
                StatementKind::TimingControl { control, stmt } => {
                    return if control_reads(control) {
                        Use::Read
                    } else {
                        first_use(name, stmt, cover)
                    };
                }
                StatementKind::Wait { condition, stmt } => {
                    return if reads(condition) {
                        Use::Read
                    } else {
                        first_use(name, stmt, cover)
                    };
                }
                StatementKind::Null => return Use::None,
                _ => {}
            }
            if !names(name, &|sc| sc.stmt(s)) {
                return Use::None;
            }
            match &s.kind {
                StatementKind::BlockingAssign { lvalue, rvalue } => {
                    if whole(name, lvalue) && !reads(rvalue) {
                        Use::Write
                    } else if let Some(cover) = cover
                        && !reads(rvalue)
                        && let Some((a, b)) = const_select(name, lvalue)
                    {
                        // Part of it, read by nothing yet: the whole of it
                        // once every label is written.
                        if cover.write(a, b) {
                            Use::Write
                        } else {
                            Use::None
                        }
                    } else {
                        Use::Read
                    }
                }
                StatementKind::SeqBlock { stmts, .. } => {
                    // A block redeclaring the name is another variable:
                    // judge conservatively.
                    let redeclares = stmts.iter().any(|c| {
                        matches!(&c.kind, StatementKind::VarDecl { declarators, .. } | StatementKind::ParamDecl { declarators, .. }
                            if declarators.iter().any(|d| d.name.name == name))
                    });
                    if redeclares {
                        Use::Read
                    } else {
                        seq(name, stmts, cover)
                    }
                }
                StatementKind::If {
                    condition,
                    then_stmt,
                    else_stmt,
                    ..
                } => {
                    if reads(condition) {
                        return Use::Read;
                    }
                    let t = first_use(name, then_stmt, None);
                    match else_stmt {
                        Some(el) => branches(&[t, first_use(name, el, None)], true),
                        None => branches(&[t, Use::None], false),
                    }
                }
                StatementKind::Case { expr, items, .. } => {
                    if reads(expr)
                        || items
                            .iter()
                            .any(|it| it.pattern.is_some() || it.patterns.iter().any(|p| reads(p)))
                    {
                        return Use::Read;
                    }
                    let us: Vec<Use> = items
                        .iter()
                        .map(|it| first_use(name, &it.stmt, None))
                        .collect();
                    branches(&us, items.iter().any(|it| it.is_default))
                }
                StatementKind::For {
                    init,
                    condition,
                    step,
                    body,
                } => {
                    if let Some(crate::ast::stmt::ForInit::Assign { lvalue, rvalue }) = init.first()
                        && whole(name, lvalue)
                    {
                        return if reads(rvalue) { Use::Read } else { Use::Write };
                    }
                    let control = init.iter().any(|fi| match fi {
                        crate::ast::stmt::ForInit::Assign { lvalue, rvalue } => {
                            reads(lvalue) || reads(rvalue)
                        }
                        crate::ast::stmt::ForInit::VarDecl { name: n, init, .. } => {
                            n.name == name || reads(init)
                        }
                    }) || condition.as_ref().is_some_and(|c| reads(c))
                        || step.iter().any(|e| reads(e));
                    looped(name, control, body)
                }
                StatementKind::While { condition, body } => looped(name, reads(condition), body),
                StatementKind::Repeat { count, body } => looped(name, reads(count), body),
                StatementKind::Foreach { array, vars, body } => looped(
                    name,
                    reads(array) || vars.iter().flatten().any(|v| v.name == name),
                    body,
                ),
                StatementKind::DoWhile { body, condition } => match first_use(name, body, None) {
                    Use::Write => Use::Write,
                    Use::Read => Use::Read,
                    _ if reads(condition) => Use::Read,
                    _ => Use::Maybe,
                },
                _ => Use::Read,
            }
        }
        fn seq(name: &str, stmts: &[Statement], mut cover: Option<&mut Cover>) -> Use {
            let mut acc = Use::None;
            for s in stmts {
                match first_use(name, s, cover.as_deref_mut()) {
                    Use::None => {}
                    Use::Maybe => acc = Use::Maybe,
                    u => return u,
                }
            }
            acc
        }
        let mut cover = dt.and_then(Cover::of);
        seq(name, rest, cover.as_mut()) == Use::Read
    }
}

/// The statements directly inside `s`; false for a statement with a
/// body this walk does not follow.
pub(in crate::compiler) fn stmt_children(s: &Statement, f: &mut dyn FnMut(&Statement)) -> bool {
    match &s.kind {
        StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
            stmts.iter().for_each(f)
        }
        StatementKind::If {
            then_stmt,
            else_stmt,
            ..
        } => {
            f(then_stmt);
            if let Some(e) = else_stmt {
                f(e);
            }
        }
        StatementKind::Case { items, .. } => items.iter().for_each(|it| f(&it.stmt)),
        StatementKind::For { body, .. }
        | StatementKind::Foreach { body, .. }
        | StatementKind::While { body, .. }
        | StatementKind::DoWhile { body, .. }
        | StatementKind::Repeat { body, .. }
        | StatementKind::Forever { body }
        | StatementKind::TimingControl { stmt: body, .. }
        | StatementKind::Wait { stmt: body, .. } => f(body),
        // An immediate assertion runs its action in place.
        StatementKind::Assertion(a) if !a.is_property && a.deferred.is_none() => {
            a.action.iter().chain(&a.else_action).for_each(|x| f(x))
        }
        StatementKind::ForeachTail(_)
        | StatementKind::ForeverTail { .. }
        | StatementKind::RandCase { .. }
        | StatementKind::Assertion(_)
        | StatementKind::RsAction { .. }
        | StatementKind::WaitOrder { .. } => return false,
        _ => {}
    }
    true
}

/// §6.21: whether `s` declares, in a block at any depth, a variable that is
/// not `automatic` (a static local of a process block); true for a body
/// `stmt_children` does not follow.
fn declares_static(s: &Statement) -> bool {
    match &s.kind {
        StatementKind::VarDecl { lifetime, .. } => {
            return !matches!(lifetime, Some(crate::ast::types::Lifetime::Automatic));
        }
        StatementKind::Assertion(a) => {
            return a
                .action
                .iter()
                .chain(&a.else_action)
                .any(|x| declares_static(x));
        }
        _ => {}
    }
    let mut out = false;
    let known = stmt_children(s, &mut |c| out |= declares_static(c));
    out || !known
}

/// §6.21: does a method body leave its static local `name` (declared at
/// name offset `decl_at`) unchanged after the declaration's initializer?
/// Every use must read it; for a class handle (`handle`), `name.member` and
/// `name.method(...)` reach the object, not the handle, and count as reads
/// too. Conservative: passing it as a subroutine argument (an `output` or
/// `ref` formal could write it), a method call on a non-handle (`s.putc`,
/// `q.push_back`), declaring the name again, and any construct not modelled
/// here count as writes.
pub(super) fn static_local_never_written(
    body: &[&Statement],
    decl_at: usize,
    name: &str,
    handle: bool,
) -> bool {
    let w = NeverWritten {
        name,
        decl_at,
        handle,
        pure_body: false,
    };
    body.iter().all(|s| w.stmt(s))
}

/// Does the body of a function that is known to be pure leave its formal
/// `name` unchanged? As `static_local_never_written`, except that a member or
/// an element of the formal can be an argument of a call: every callee of a
/// pure function is pure, and writes at most a whole name passed to a `ref`
/// formal (§13.5.2).
pub(super) fn pure_body_never_writes(body: &[Statement], name: &str) -> bool {
    let w = NeverWritten {
        name,
        decl_at: 0,
        handle: false,
        pure_body: true,
    };
    body.iter().all(|s| w.stmt(s))
}

struct NeverWritten<'n> {
    name: &'n str,
    decl_at: usize,
    handle: bool,
    /// The body is that of a pure function (`pure_body_never_writes`).
    pure_body: bool,
}

/// System functions that only read their arguments.
const READ_ONLY_SYSCALLS: &[&str] = &[
    "$display",
    "$displayb",
    "$displayh",
    "$displayo",
    "$write",
    "$writeb",
    "$writeh",
    "$writeo",
    "$sformatf",
    "$psprintf",
    "$info",
    "$warning",
    "$error",
    "$fatal",
    "$bits",
    "$size",
    "$signed",
    "$unsigned",
    "$clog2",
    "$isunknown",
    "$countones",
    "$onehot",
    "$onehot0",
    "$typename",
    "$itor",
    "$rtoi",
    "$realtobits",
    "$bitstoreal",
    "$time",
    "$realtime",
    "$stime",
    "$high",
    "$low",
    "$left",
    "$right",
    "$increment",
    "$dimensions",
];

impl NeverWritten<'_> {
    /// `h` names the static itself (a bare head segment, no scope root).
    fn heads(&self, h: &HierarchicalIdentifier) -> bool {
        h.root.is_none() && h.path.first().is_some_and(|s| s.name.name == self.name)
    }

    fn selects_ok(&self, h: &HierarchicalIdentifier) -> bool {
        h.path
            .iter()
            .all(|s| s.selects.iter().all(|e| self.expr(e)))
    }

    /// `e` as an assignment target, output argument or `++` operand.
    fn lvalue(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) if self.heads(h) => {
                // `h.m = v` writes the object a handle points at; any other
                // target rooted at the static writes the static.
                self.handle
                    && h.path.len() > 1
                    && h.path[0].selects.is_empty()
                    && self.selects_ok(h)
            }
            ExprKind::Index { expr, index } => self.expr(index) && self.lvalue(expr),
            ExprKind::RangeSelect(sel) => {
                self.expr(&sel.left) && self.expr(&sel.right) && self.lvalue(&sel.expr)
            }
            ExprKind::MemberAccess(access) => match &access.expr.kind {
                ExprKind::Ident(h) if self.heads(h) && h.path.len() == 1 => {
                    self.handle && self.selects_ok(h)
                }
                _ => self.lvalue(&access.expr),
            },
            ExprKind::Concatenation(xs) => xs.iter().all(|x| self.lvalue(x)),
            ExprKind::Paren(x) => self.lvalue(x),
            ExprKind::NamedArg(arg) => arg.expr.as_deref().is_none_or(|x| self.lvalue(x)),
            ExprKind::StreamOp(stream) => {
                stream.slice_size.as_deref().is_none_or(|x| self.expr(x))
                    && stream.exprs.iter().all(|x| self.lvalue(x))
            }
            ExprKind::AssignmentPattern(items) => items.iter().all(|i| self.lvalue(i.expr())),
            _ => self.expr(e),
        }
    }

    /// `e` evaluated for its value.
    fn expr(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Number(_)
            | ExprKind::StringLiteral(_)
            | ExprKind::TypeLiteral(_)
            | ExprKind::Dollar
            | ExprKind::Null
            | ExprKind::This
            | ExprKind::Empty => true,
            ExprKind::Ident(h) => self.selects_ok(h),
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::PreIncr | UnaryOp::PreDecr | UnaryOp::PostIncr | UnaryOp::PostDecr => {
                    self.lvalue(operand)
                }
                _ => self.expr(operand),
            },
            ExprKind::Binary {
                op: BinaryOp::CondAnd,
                ..
            } => false,
            ExprKind::Binary { left, right, .. } => self.expr(left) && self.expr(right),
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => self.expr(condition) && self.expr(then_expr) && self.expr(else_expr),
            ExprKind::Concatenation(xs) => xs.iter().all(|x| self.expr(x)),
            ExprKind::Replication(rep) => {
                self.expr(&rep.count) && rep.exprs.iter().all(|x| self.expr(x))
            }
            ExprKind::AssignmentPattern(items) => items.iter().all(|i| match i {
                AssignmentPatternItem::Keyed(k, v) => self.expr(k) && self.expr(v),
                _ => self.expr(i.expr()),
            }),
            ExprKind::Call(call) => {
                let callee_ok = match &call.func.kind {
                    // `name(...)` / `name.m(...)`: a method of a handle acts
                    // on the object; on anything else it may write the static.
                    ExprKind::Ident(h) if self.heads(h) => {
                        self.handle && h.path.len() > 1 && self.selects_ok(h)
                    }
                    ExprKind::MemberAccess(access) => match &access.expr.kind {
                        ExprKind::Ident(h) if self.heads(h) && h.path.len() == 1 => {
                            self.handle && self.selects_ok(h)
                        }
                        _ => self.expr(&access.expr),
                    },
                    _ => self.expr(&call.func),
                };
                let arg_ok = |a: &Expression| match &a.kind {
                    ExprKind::MemberAccess(_)
                    | ExprKind::Index { .. }
                    | ExprKind::RangeSelect(_)
                        if self.pure_body =>
                    {
                        self.expr(a)
                    }
                    ExprKind::Ident(h)
                        if self.pure_body
                            && (h.path.len() > 1 || !h.path[0].selects.is_empty()) =>
                    {
                        self.expr(a)
                    }
                    _ => self.lvalue(a),
                };
                callee_ok && call.args.iter().all(arg_ok)
            }
            ExprKind::SystemCall(call) => {
                if READ_ONLY_SYSCALLS.contains(&call.name.as_str()) {
                    call.args.iter().all(|a| self.expr(a))
                } else {
                    call.args.iter().all(|a| self.lvalue(a))
                }
            }
            ExprKind::NamedArg(arg) => arg.expr.as_deref().is_none_or(|x| self.expr(x)),
            ExprKind::Inside(inside) => {
                self.expr(&inside.expr) && inside.ranges.iter().all(|x| self.expr(x))
            }
            ExprKind::MemberAccess(access) => self.expr(&access.expr),
            ExprKind::Specialization(spec) => self.expr(&spec.base),
            ExprKind::Index { expr, index } => self.expr(expr) && self.expr(index),
            ExprKind::RangeSelect(sel) => {
                self.expr(&sel.expr) && self.expr(&sel.left) && self.expr(&sel.right)
            }
            ExprKind::Range(a, b) => self.expr(a) && self.expr(b),
            ExprKind::Paren(x) | ExprKind::ShallowCopy { source: x } => self.expr(x),
            ExprKind::TypedPattern { pattern, .. } => self.expr(pattern),
            ExprKind::WithClause { expr, filter } => self.expr(expr) && self.expr(filter),
            ExprKind::AssignExpr { lvalue, rvalue } => self.lvalue(lvalue) && self.expr(rvalue),
            ExprKind::StreamOp(stream) => {
                stream.slice_size.as_deref().is_none_or(|x| self.expr(x))
                    && stream.exprs.iter().all(|x| self.expr(x))
            }
            ExprKind::Tagged(tagged) => tagged.inner.as_deref().is_none_or(|x| self.expr(x)),
            ExprKind::Matches { .. }
            | ExprKind::RandomizeWith { .. }
            | ExprKind::SvaClocked { .. } => false,
        }
    }

    fn decl_ok(&self, declarators: &[VarDeclarator]) -> bool {
        declarators.iter().all(|d| {
            (d.name.name != self.name || d.name.span.start as usize == self.decl_at)
                && d.init.as_deref().is_none_or(|x| self.expr(x))
        })
    }

    fn stmt(&self, s: &Statement) -> bool {
        match &s.kind {
            StatementKind::Import(_) | StatementKind::Null
            | StatementKind::ScopePop
            | StatementKind::LoopStep
            | StatementKind::DisableFork
            | StatementKind::WaitFork
            | StatementKind::Disable(_)
            | StatementKind::Break
            | StatementKind::Continue
            | StatementKind::RsReturn
            | StatementKind::Typedef(_) => true,
            StatementKind::Expr(e) => self.expr(e),
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                self.lvalue(lvalue) && self.expr(rvalue)
            }
            StatementKind::NonblockingAssign {
                lvalue,
                delay,
                rvalue,
            } => {
                self.lvalue(lvalue)
                    && delay.as_deref().is_none_or(|d| self.expr(d))
                    && self.expr(rvalue)
            }
            StatementKind::If {
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                self.expr(condition)
                    && self.stmt(then_stmt)
                    && else_stmt.as_deref().is_none_or(|e| self.stmt(e))
            }
            StatementKind::Case { expr, items, .. } => {
                self.expr(expr)
                    && items.iter().all(|it| {
                        it.pattern.is_none()
                            && it.patterns.iter().all(|p| self.expr(p))
                            && it.guard.as_deref().is_none_or(|g| self.expr(g))
                            && self.stmt(&it.stmt)
                    })
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                init.iter().all(|i| match i {
                    ForInit::VarDecl { name, init, .. } => {
                        name.name != self.name && self.expr(init)
                    }
                    ForInit::Assign { lvalue, rvalue } => self.lvalue(lvalue) && self.expr(rvalue),
                }) && condition.as_ref().is_none_or(|c| self.expr(c))
                    && step.iter().all(|x| self.expr(x))
                    && self.stmt(body)
            }
            StatementKind::Foreach { array, vars, body } => {
                vars.iter().flatten().all(|v| v.name != self.name)
                    && self.expr(array)
                    && self.stmt(body)
            }
            StatementKind::While { condition, body }
            | StatementKind::DoWhile { body, condition }
            | StatementKind::Repeat {
                count: condition,
                body,
            } => self.expr(condition) && self.stmt(body),
            StatementKind::Forever { body } | StatementKind::ForeverTail { body } => {
                self.stmt(body)
            }
            StatementKind::SeqBlock { stmts, .. } | StatementKind::ParBlock { stmts, .. } => {
                stmts.iter().all(|x| self.stmt(x))
            }
            StatementKind::Wait { condition, stmt } => self.expr(condition) && self.stmt(stmt),
            StatementKind::Return(e) => e.as_ref().is_none_or(|x| self.expr(x)),
            StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } => self.decl_ok(declarators),
            StatementKind::RandCase { items } => {
                items.iter().all(|(e, s)| self.expr(e) && self.stmt(s))
            }
            StatementKind::EventTrigger { name, target, .. } => {
                name.name != self.name && target.as_deref().is_none_or(|t| self.expr(t))
            }
            StatementKind::ForeachTail(_)
            | StatementKind::TimingControl { .. }
            | StatementKind::Assertion(_)
            | StatementKind::ProceduralContinuous(_)
            | StatementKind::Coverpoint { .. }
            | StatementKind::Cross { .. }
            | StatementKind::RsAction { .. }
            | StatementKind::WaitOrder { .. } => false,
        }
    }
}
