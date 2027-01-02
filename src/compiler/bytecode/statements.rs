//! Statement compilation.

use super::*;

impl<'a> BytecodeCompiler<'a> {
    /// Compile a statement. Returns true on success.
    /// When `allow_ast_fallback` is set, any nested failure rolls back and
    /// emits a single `StmtFallback` for the whole statement.
    /// Count code coverage counter `c` first (an instrumented continuous
    /// assignment's entry).
    pub fn emit_cov_hit(&mut self, c: u32) {
        self.emit(Insn::CovHit(c));
    }

    /// `$__xz_covc(<n>, cond)`: the condition's register, with counter `n`
    /// counted when it is true and `n + 1` when it is false (neither for
    /// x/z).
    pub(super) fn compile_cov_cond(&mut self, args: &[Expression]) -> Option<RegId> {
        let c = args
            .first()
            .and_then(crate::compiler::simulator::cov_marker_id)?;
        let r = self.compile_expr(args.get(1)?, 0)?;
        let br = self.insns.len();
        self.emit(Insn::BranchIfFalse(r, 0));
        self.emit(Insn::CovHit(c));
        let jump = self.insns.len();
        self.emit(Insn::Jump(0));
        let not_true = self.insns.len() as u32;
        self.insns[br] = Insn::BranchIfFalse(r, not_true);
        let bz = self.insns.len();
        self.emit(Insn::BranchUnlessZero(r, 0));
        self.emit(Insn::CovHit(c + 1));
        let end = self.insns.len() as u32;
        self.insns[jump] = Insn::Jump(end);
        self.insns[bz] = Insn::BranchUnlessZero(r, end);
        Some(r)
    }

    // §6.21, §8.8: a constructed method-local handle is register-backed
    // for the complete block, provided no statement depends on an AST frame.
    fn register_constructor(&self, stmt: &Statement) -> bool {
        if !self.method_mode || !self.inlining_stack.is_empty() {
            return false;
        }
        let StatementKind::VarDecl {
            data_type: crate::ast::types::DataType::TypeReference { name, .. },
            declarators,
            lifetime,
        } = &stmt.kind
        else {
            return false;
        };
        let [d] = declarators.as_slice() else {
            return false;
        };
        let n = d.name.name.as_str();
        !matches!(lifetime, Some(crate::ast::types::Lifetime::Static))
            && self.class_local_names.contains(n)
            && self.new_type_map.get(n) == Some(&name.name.name)
            && d.dimensions.is_empty()
            && d.init.as_ref().is_some_and(|e| Self::is_new_shape(e))
            && !self.method_bound_names.contains(n)
            && self.signal_name_to_id.contains_key(n)
    }

    pub fn compile_stmt(&mut self, stmt: &Statement) -> bool {
        // §6.21: a block-local declaration that SHADOWS a module signal needs
        // the whole enclosing block interpreted as one unit — the AST path
        // pushes a shadow frame for the block's duration, which per-statement
        // StmtFallback insns cannot reproduce (the local would clobber the
        // module variable). Failing WITHOUT fallback here makes the enclosing
        // SeqBlock's own wrapper roll back and emit a single whole-block
        // StmtFallback instead.
        // §13.4, §6.21: an inlined subroutine body is its own scope. Its
        // locals live in registers, which every reference in the body
        // resolves first, and a fallback in the body carries the ones it
        // names; a local that fails to bind fails the inline. The caller's
        // process locals are not visible in it either.
        // §26.3: a package subroutine's body cannot name a design signal, so
        // its local hides none and needs no shadow frame.
        let pkg_free_fn = self.free_function_mode
            && self
                .method_class
                .as_deref()
                .and_then(|c| c.strip_prefix("__free_fn__"))
                .is_some_and(|p| !p.is_empty());
        if self.inlining_stack.is_empty()
            && !pkg_free_fn
            && !self.register_constructor(stmt)
            && !(self.method_mode
                && matches!(
                    &stmt.kind,
                    StatementKind::VarDecl {
                        data_type: crate::ast::types::DataType::Interface { .. },
                        ..
                    }
                ))
            && let StatementKind::VarDecl { declarators, .. }
            | StatementKind::ParamDecl { declarators, .. } = &stmt.kind
        {
            if declarators.iter().any(|d| {
                self.signal_name_to_id.contains_key(d.name.name.as_str())
                    || self.process_local_names.contains(d.name.name.as_str())
            }) {
                self.bail("VarDecl_shadows_signal");
                return false;
            }
        }
        // §7.4.1, §11.5.1: a block local declared with a packed range other
        // than `[N-1:0]` is selected by its labels, which a compiled select
        // does not place (`t[0:3]` of `reg [0:7] t` read the low nibble).
        // Failing without a fallback keeps the whole block on the
        // interpreter, which runs the declaration. An inlined subroutine's
        // locals were checked when it was admitted (`selects_offset_range_var`).
        if self.inlining_stack.is_empty()
            && let StatementKind::VarDecl {
                data_type,
                declarators,
                ..
            } = &stmt.kind
            && declarators.iter().any(|d| d.dimensions.is_empty())
            && self.decl_has_offset_range(data_type)
        {
            self.bail("VarDecl_offset_range");
            return false;
        }
        if let StatementKind::VarDecl { data_type, .. } = &stmt.kind
            && self.is_event_dt(data_type)
        {
            self.bail("VarDecl_event");
            return false;
        }
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let saved_reason = self.bail_reason;
        let saved_overflow = self.register_overflow;
        let saved_unresolved = self.lhs_width_unresolved.replace(false);
        let saved_as_int = self.members_as_int.replace(false);
        let loop_depth = (
            self.loop_break_patches.len(),
            self.loop_continue_patches.len(),
        );
        self.bail_reason = None;
        self.register_overflow = false;
        let strict_ok = self.compile_stmt_strict(stmt);
        // §11.5.1, §11.6.1: a target whose part-select bounds did not fold
        // has no known context width; the statement compiled against a guess.
        let unresolved = self.lhs_width_unresolved.replace(saved_unresolved);
        self.members_as_int.set(saved_as_int);
        if strict_ok && !self.register_overflow && !unresolved {
            self.bail_reason = saved_reason;
            self.register_overflow = saved_overflow;
            return true;
        }
        // A loop that bailed part-way may leave its own patch frames pushed.
        self.loop_break_patches.truncate(loop_depth.0);
        self.loop_continue_patches.truncate(loop_depth.1);
        if self.register_overflow {
            self.bail("bytecode_register_limit");
        }
        if unresolved && strict_ok && !self.register_overflow {
            self.bail_reason = Some("lhs_range_unresolved");
        }
        // Same guard as emit_fallback: inside a loop whose counter lives in
        // a VM register, a per-statement fallback reads the loop var as a
        // (non-existent) SIGNAL — `wr[i] = req.vld` inside `for (int i;…)`
        // silently indexed with x and wrote NOTHING, 16 times per fire,
        // while the entry reported success. Fail the statement instead so
        // the whole loop (or block) rolls back to one AST-interpreted unit
        // where the loop var is a real interpreter local.
        if self.allow_ast_fallback {
            let reason = self
                .bail_reason
                .unwrap_or_else(|| Self::stmt_kind_label(stmt));
            self.truncate_insns(start);
            self.next_reg = start_reg;
            let locals = if self.fb_live() {
                self.fb_stmt_locals(stmt)
            } else {
                Ok(FbLocals::default())
            };
            match locals {
                Ok(locals) => {
                    self.trace_fallback_site_carrying(reason, stmt.span, "stmt-whole", &locals);
                    self.push_stmt_fallback(stmt, reason, locals);
                    self.bail_reason = saved_reason;
                    self.register_overflow = saved_overflow;
                    return true;
                }
                Err(why) => {
                    self.trace_fallback_site(why, stmt.span, "block-bail(local-regs)");
                }
            }
        }
        self.register_overflow = saved_overflow;
        false
    }

    /// Is `lvalue` a module variable of virtual interface type, or an element
    /// of an array of them (§25.9, §25.10)?
    fn names_virtual_interface(&self, lvalue: &Expression) -> bool {
        use crate::ast::types::DataType;
        use crate::compiler::elaborate::resolve_typedef_chain;
        let (Some(decls), Some(types)) = (self.var_decl_types, self.typedef_types) else {
            return false;
        };
        let mut target = lvalue;
        while let ExprKind::Index { expr, .. } | ExprKind::Paren(expr) = &target.kind {
            target = expr;
        }
        let ExprKind::Ident(h) = &target.kind else {
            return false;
        };
        let is_vif = |name: &str| {
            decls.get(name).is_some_and(|dt| {
                matches!(resolve_typedef_chain(dt, types), DataType::Interface { .. })
            })
        };
        if let [only] = h.path.as_slice() {
            let name = only.name.name.as_str();
            return !self.names_local(name)
                && (is_vif(name)
                    || self
                        .scope_hint
                        .as_ref()
                        .is_some_and(|sc| is_vif(&cat_dot(sc, name))));
        }
        let path: Vec<&str> = h.path.iter().map(|s| s.name.name.as_str()).collect();
        is_vif(&path.join("."))
    }

    /// §7.2: `a = b` / `a <= b` between WHOLE unpacked structs. Each member
    /// is its own signal and the container only carries the width, so a
    /// plain signal copy moved a container nobody reads and left every
    /// member of `a` unchanged (`always_comb l = t;` kept `l` at its
    /// default while the identical `initial` statement worked). Copies
    /// member by member when both sides are struct variables with the same
    /// members. Some(false) for any other source, or when a name may be a
    /// same-named struct of an inner scope, so the statement takes the
    /// interpreter, which already copies member-wise; None when `a` is not a
    /// struct variable.
    /// True when `name` is a register-bound local, a formal or a local
    /// collection of the code being compiled, or a member of one (`name.m`).
    pub(super) fn names_local(&self, name: &str) -> bool {
        let member = format!("{name}.");
        self.local_var_regs
            .keys()
            .any(|k| k == name || k.starts_with(&member))
            || self.local_array_regs.contains_key(name)
            || self.local_coll_names.contains(name)
            || self.decl_local_regs.contains(name)
            || self.process_local_names.contains(name)
    }

    /// Recursively match an assignment pattern `items` onto flattened unpacked-struct
    /// `(member_path, leaf_index)` entries in declaration order, yielding the RHS
    /// expression for each leaf. Returns `None` on unsupported keys (`Typed`,
    /// `Keyed`, sub-struct non-pattern expressions, missing/duplicate keys).
    fn match_unpacked_pattern_leaves<'e>(
        &self,
        leaves: &[(&str, usize)],
        items: &'e [crate::ast::expr::AssignmentPatternItem],
    ) -> Option<Vec<(usize, &'e Expression)>> {
        use crate::ast::expr::AssignmentPatternItem as API;
        enum PatGroup<'s> {
            Leaf(&'s str, usize),
            Sub(&'s str, Vec<(&'s str, usize)>),
        }
        if leaves.is_empty() {
            return None;
        }
        let mut groups: Vec<PatGroup<'_>> = Vec::new();
        for &(path, idx) in leaves {
            if let Some((head, tail)) = path.split_once('.') {
                if let Some(PatGroup::Sub(prev, list)) = groups.last_mut()
                    && *prev == head
                {
                    list.push((tail, idx));
                } else {
                    groups.push(PatGroup::Sub(head, vec![(tail, idx)]));
                }
            } else {
                groups.push(PatGroup::Leaf(path, idx));
            }
        }
        let mut group_exprs: Vec<&'e Expression> = Vec::with_capacity(groups.len());
        if let Some(parts) =
            crate::compiler::elaborate::struct_pattern_replication_with(items, groups.len(), &mut |count|self.eval_const_bound(count))
        {
            group_exprs.extend(parts);
        } else if items.iter().all(|it| matches!(it, API::Ordered(_))) {
            if items.len() != groups.len() {
                return None;
            }
            group_exprs.extend(items.iter().map(|it| it.expr()));
        } else {
            let group_names: Vec<&str> = groups
                .iter()
                .map(|g| match g {
                    PatGroup::Leaf(n, _) | PatGroup::Sub(n, _) => *n,
                })
                .collect();
            let mut default_expr: Option<&'e Expression> = None;
            let mut named_hits: Vec<Option<&'e Expression>> = vec![None; groups.len()];
            for it in items {
                match it {
                    API::Default(v) => default_expr = Some(v),
                    API::Named(id, v) => {
                        let pos = group_names.iter().position(|n| *n == id.ident.name)?;
                        if named_hits[pos].replace(v).is_some() {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
            for hit in named_hits {
                group_exprs.push(hit.or(default_expr)?);
            }
        }
        let mut out = Vec::with_capacity(leaves.len());
        for (g, expr) in groups.into_iter().zip(group_exprs) {
            match g {
                PatGroup::Leaf(_, idx) => out.push((idx, expr)),
                PatGroup::Sub(_, sub_leaves) => {
                    let mut inner = expr;
                    loop {
                        match &inner.kind {
                            ExprKind::Paren(x) => inner = x,
                            ExprKind::TypedPattern { pattern, .. } => inner = pattern,
                            _ => break,
                        }
                    }
                    let ExprKind::AssignmentPattern(sub_items) = &inner.kind else {
                        return None;
                    };
                    out.extend(self.match_unpacked_pattern_leaves(&sub_leaves, sub_items)?);
                }
            }
        }
        Some(out)
    }

    /// §7.2, §13.5: a pure struct-returning call assigned whole to an
    /// unpacked-struct variable of a module instance, which has member leaf
    /// signals (`u0.s.a`) but no container signal. Each of the call's
    /// outputs is written to the leaf of the same member, as
    /// `compile_unpacked_struct_copy` does where the container exists. None
    /// when `lvalue` names no such leaves, so the statement compiles as
    /// before.
    fn compile_containerless_struct_call_copy(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        nonblocking: bool,
        simple_nba: bool,
    ) -> Option<bool> {
        if nonblocking && !simple_nba {
            return None;
        }
        let ExprKind::Call(call) = &rvalue.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &lvalue.kind else {
            return None;
        };
        if h.root.is_some()
            || h.path.iter().any(|s| !s.selects.is_empty())
            || self.names_local(&h.path[0].name.name)
        {
            return None;
        }
        let raw = Self::hier_raw_name(h);
        let mut bases = vec![raw.clone()];
        if let Some(scope) = self.scope_hint.as_deref() {
            bases.push(format!("{scope}.{raw}"));
        }
        // The variable is an unpacked struct when `<base>` is no signal and
        // every member the call returns has its `<base>.<m>` leaf (below).
        bases.retain(|b| self.signal_name_to_id.get(b).is_none());
        if bases.is_empty() {
            return None;
        }
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let saved_reason = self.bail_reason;
        let Some(outputs) = self.compile_struct_call_multi(&call.func, &call.args) else {
            self.truncate_insns(start);
            self.next_reg = start_reg;
            self.bail_reason = saved_reason;
            return None;
        };
        let leaves_of = |b: &str| -> Option<Vec<(usize, RegId, u32)>> {
            outputs
                .iter()
                .map(|(m, reg, _, _)| {
                    let id = *self.signal_name_to_id.get(format!("{b}.{m}").as_str())?;
                    Some((id, *reg, *self.signal_widths.get(id)?))
                })
                .collect()
        };
        let Some(leaves) = bases.iter().find_map(|b| leaves_of(b)) else {
            self.truncate_insns(start);
            self.next_reg = start_reg;
            self.bail_reason = saved_reason;
            return None;
        };
        for (id, reg, width) in leaves {
            self.emit(if nonblocking {
                Insn::NbaAssign(as_sig_id(id), reg, width)
            } else {
                Insn::BlockingAssign(as_sig_id(id), reg, width)
            });
        }
        Some(true)
    }

    /// §7.2, §6.21: the block `stmts` with its unpacked-struct locals split
    /// into member locals (`struct_block_locals::rewrite`), or None.
    fn split_struct_block_locals(
        &self,
        stmts: &[Statement],
    ) -> Option<(
        Vec<Statement>,
        Vec<crate::compiler::struct_block_locals::Leaves>,
    )> {
        if !stmts
            .iter()
            .any(|s| matches!(s.kind, StatementKind::VarDecl { .. }))
        {
            return None;
        }
        let members_of = |dt: &crate::ast::types::DataType| self.sra_struct_members_of(dt, None);
        let arg_is_input = |func: &Expression, i: usize| -> Option<bool> {
            let name = self.resolve_sra_callee(func)?;
            let fd = self.functions?.get(&name)?;
            fd.ports
                .get(i)
                .map(|p| matches!(p.direction, crate::ast::types::PortDirection::Input))
        };
        let env = crate::compiler::struct_block_locals::Env {
            members_of: &members_of,
            arg_is_input: &arg_is_input,
        };
        crate::compiler::struct_block_locals::rewrite(stmts, &env)
    }

    /// §7.2, §13.4.1: `r = f(args)` for a split struct local `r`: the call
    /// inlined once (`compile_struct_call_multi`), each member's output
    /// moved to the member's local. None for any other statement.
    fn compile_struct_local_call(&mut self, stmt: &Statement) -> Option<bool> {
        if self.struct_local_leaves.is_empty() {
            return None;
        }
        let StatementKind::BlockingAssign { lvalue, rvalue } = &stmt.kind else {
            return None;
        };
        let ExprKind::Ident(h) = &lvalue.kind else {
            return None;
        };
        if h.root.is_some() || h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let leaves = self.struct_local_leaves.get(&h.path[0].name.name)?.clone();
        let ExprKind::Call(call) = &rvalue.kind else {
            self.bail("struct_local_whole");
            return Some(false);
        };
        let Some(outputs) = self.compile_struct_call_multi(&call.func, &call.args) else {
            self.bail("struct_local_call");
            return Some(false);
        };
        if outputs.len() != leaves.len() {
            self.bail("struct_local_call");
            return Some(false);
        }
        for (member, leaf) in &leaves {
            let Some((_, reg, is_real, _)) = outputs.iter().find(|o| &o.0 == member) else {
                self.bail("struct_local_call");
                return Some(false);
            };
            let Some(&(leaf_reg, leaf_w)) = self.local_var_regs.get(leaf) else {
                self.bail("struct_local_call");
                return Some(false);
            };
            let leaf_real = self.local_var_is_real.contains(leaf);
            if leaf_real != *is_real {
                self.bail("struct_local_call");
                return Some(false);
            }
            self.emit(Insn::Move(leaf_reg, *reg));
            if !leaf_real && leaf_w > 0 {
                self.emit(Insn::Resize(leaf_reg, leaf_w));
                self.emit_local_fit(leaf_reg);
            }
        }
        Some(true)
    }

    fn compile_unpacked_struct_copy(&mut self, stmt: &Statement) -> Option<bool> {
        let map = self.unpacked_structs?;
        let (lvalue, rvalue, nb_delay) = match &stmt.kind {
            StatementKind::BlockingAssign { lvalue, rvalue } => (lvalue, rvalue, None),
            StatementKind::NonblockingAssign {
                lvalue,
                delay,
                rvalue,
            } => (lvalue, rvalue, Some(delay)),
            _ => return None,
        };
        // §10.4.2: parentheses preserve the struct value and its leaves.
        let mut rvalue = rvalue;
        while let ExprKind::Paren(inner) = &rvalue.kind {
            rvalue = inner;
        }
        // §7.2, §10.4.1, §10.4.2 (#1810): a whole-element copy of an unpacked
        // array of unpacked structs (`stage[i] <= stage[i-1]`, `dst[i] = src[i]`)
        // must copy member-by-member in the interpreter rather than reading or
        // writing the dense element cells (which stay 0).
        let names_struct_array_element = |e: &Expression| -> bool {
            let mut cur = e;
            let mut had_index = false;
            loop {
                match &cur.kind {
                    ExprKind::Paren(inner) => cur = inner,
                    ExprKind::Index { expr, .. } => {
                        had_index = true;
                        cur = expr;
                    }
                    ExprKind::Ident(h) => {
                        let last_has_sel = h.path.last().is_some_and(|s| !s.selects.is_empty());
                        if !had_index && !last_has_sel {
                            return false;
                        }
                        if h.path[..h.path.len().saturating_sub(1)]
                            .iter()
                            .any(|s| !s.selects.is_empty())
                        {
                            return false;
                        }
                        let raw = Self::hier_raw_cow(h);
                        let check_key = |k: &str| -> bool {
                            if let Some(&(first, ..)) = self.array_first_id.and_then(|m| m.get(k)) {
                                if map.contains_key(&first) {
                                    return true;
                                }
                            }
                            if let Some((first, ..)) = self.array_nd_first_id.and_then(|m| m.get(k))
                            {
                                if map.contains_key(first) {
                                    return true;
                                }
                            }
                            if let Some(&first) = self.signal_name_to_id.get(&format!("{k}[0]")) {
                                if map.contains_key(&first) {
                                    return true;
                                }
                            }
                            false
                        };
                        if check_key(raw.as_ref()) {
                            return true;
                        }
                        if let Some(scope) = self.scope_hint.as_deref() {
                            let scoped = format!("{scope}.{raw}");
                            if check_key(&scoped) {
                                return true;
                            }
                        }
                        return false;
                    }
                    _ => return false,
                }
            }
        };
        if names_struct_array_element(lvalue) || names_struct_array_element(rvalue) {
            return Some(false);
        }
        // `lookup_signal_id` falls back from `<scope>.<n>` to outer names. A
        // struct declared in an inner scope may have member leaves but no
        // container signal, so an outer hit can be an unrelated struct of
        // the same name: give up on it when an inner scope has the member
        // leaf (`Some(None)`).
        let id_of = |e: &Expression| match &e.kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                let id = self.lookup_signal_id(h)?;
                // §13.4.2, §23.9: a local or formal of an inlined subroutine
                // (its members bound as `r.a` registers) hides a module
                // struct of the same name, which the lookup found.
                if map.contains_key(&id) && self.names_local(&h.path[0].name.name) {
                    return Some(None);
                }
                if let (Some(scope), Some((path, leaf))) = (
                    self.scope_hint.as_deref(),
                    map.get(&id).and_then(|v| v.first()),
                ) {
                    let raw = Self::hier_raw_cow(h);
                    let shadowed = scope
                        .match_indices('.')
                        .map(|(i, _)| i)
                        .chain([scope.len()])
                        .any(|end| {
                            let key = format!("{}.{raw}.{path}", &scope[..end]);
                            key != *leaf && self.signal_name_to_id.get(key.as_str()).is_some()
                        });
                    if shadowed {
                        return Some(None);
                    }
                }
                Some(Some(id))
            }
            _ => None,
        };
        let simple_nba = nb_delay.is_some_and(|d| d.is_none());
        let Some(dst) = id_of(lvalue) else {
            return self.compile_containerless_struct_call_copy(
                lvalue,
                rvalue,
                nb_delay.is_some(),
                simple_nba,
            );
        };
        let Some(dst) = dst else {
            return Some(false);
        };
        let dst = map.get(&dst)?;
        if dst.is_empty() {
            return Some(false);
        }
        // §7.2 / §13.5: compile a pure struct-returning call ONCE (via
        // multi-output `struct_sra`) and scatter its output registers across
        // the destination leaf signals.
        if (nb_delay.is_none() || simple_nba)
            && let ExprKind::Call(bx_call) = &rvalue.kind
        {let (func, args) = (&bx_call.func, &bx_call.args);
            let leaves: Option<Vec<_>> = dst
                .iter()
                .map(|(member, leaf)| {
                    let id = self.signal_name_to_id.get(leaf.as_str()).copied()?;
                    Some((member.clone(), id, *self.signal_widths.get(id)?))
                })
                .collect();
            let Some(leaves) = leaves else {
                return Some(false);
            };
            let start = self.insns.len();
            let start_reg = self.next_reg;
            let saved_reason = self.bail_reason;
            let Some(outputs) = self.compile_struct_call_multi(func, args) else {
                self.truncate_insns(start);
                self.next_reg = start_reg;
                self.bail_reason = saved_reason;
                return Some(false);
            };
            let mut writes = Vec::with_capacity(leaves.len());
            for (member, id, width) in leaves {
                let Some((_, out_reg, _, _)) = outputs.iter().find(|(m, _, _, _)| *m == member)
                else {
                    self.truncate_insns(start);
                    self.next_reg = start_reg;
                    self.bail_reason = saved_reason;
                    return Some(false);
                };
                writes.push(if nb_delay.is_none() {
                    Insn::BlockingAssign(as_sig_id(id), *out_reg, width)
                } else {
                    Insn::NbaAssign(as_sig_id(id), *out_reg, width)
                });
            }
            for insn in writes {
                self.emit(insn);
            }
            return Some(true);
        }
        // §10.9.2 / §7.2: compile unpacked-struct `'{...}` assignment
        // patterns (ordered, named, nested, default, swap) directly into
        // leaf register evaluations followed by leaf stores.
        let pat_inner = rvalue.peel_typed_pattern();
        if (nb_delay.is_none() || simple_nba)
            && let ExprKind::AssignmentPattern(items) = &pat_inner.kind
        {
            let leaf_meta: Option<Vec<_>> = dst
                .iter()
                .map(|(member, leaf)| {
                    if self.string_signals.is_some_and(|s| s.contains(leaf.as_str())) {
                        return None;
                    }
                    let id = self.signal_name_to_id.get(leaf.as_str()).copied()?;
                    let w = *self.signal_widths.get(id)?;
                    if w == 0 {
                        return None;
                    }
                    let is_real = self.signal_real.and_then(|r| r.get(id).copied()).unwrap_or(false);
                    let is_ts = self
                        .signal_two_state
                        .and_then(|t| t.get(id).copied())
                        .unwrap_or(false);
                    Some((member.as_str(), id, w, is_real, is_ts))
                })
                .collect();
            let Some(leaf_meta) = leaf_meta else {
                return Some(false);
            };
            let indexed_paths: Vec<(&str, usize)> = leaf_meta
                .iter()
                .enumerate()
                .map(|(i, (m, ..))| (*m, i))
                .collect();
            let Some(matched) = self.match_unpacked_pattern_leaves(&indexed_paths, items) else {
                return Some(false);
            };
            if matched.len() != leaf_meta.len() {
                return Some(false);
            }
            let start = self.insns.len();
            let start_reg = self.next_reg;
            let saved_reason = self.bail_reason;
            let mut writes: Vec<(usize, RegId, u32)> = Vec::with_capacity(matched.len());
            for (idx, rhs_expr) in matched {
                let &(_, id, w, is_real, is_ts) = &leaf_meta[idx];
                let Some(src_reg) = self.compile_expr(rhs_expr, if is_real { 0 } else { w }) else {
                    self.truncate_insns(start);
                    self.next_reg = start_reg;
                    self.bail_reason = saved_reason;
                    return Some(false);
                };
                let tmp = self.alloc_reg();
                self.emit(Insn::Move(tmp, src_reg));
                if is_real {
                    self.emit_to_real(tmp);
                } else {
                    self.emit_real_to_int_fit(tmp, rhs_expr, w);
                    self.emit(Insn::Resize(tmp, w));
                    if is_ts {
                        self.emit(Insn::DropXz(tmp));
                    }
                }
                writes.push((id, tmp, w));
            }
            for (id, reg, width) in writes {
                self.emit(if nb_delay.is_none() {
                    Insn::BlockingAssign(as_sig_id(id), reg, width)
                } else {
                    Insn::NbaAssign(as_sig_id(id), reg, width)
                });
            }
            return Some(true);
        }
        let Some(src) = id_of(rvalue).flatten().and_then(|id| map.get(&id)) else {
            return Some(false);
        };
        if dst.is_empty() || dst.len() != src.len() || dst.iter().zip(src).any(|(d, s)| d.0 != s.0)
        {
            return Some(false);
        }
        let leaf = |name: &str, span| {
            Expression::new(
                ExprKind::Ident(Box::new(HierarchicalIdentifier {
                    root: None,
                    module_scoped: false,
                    path: vec![HierPathSegment {
                        name: crate::ast::Identifier {
                            name: name.to_string(),
                            span,
                        },
                        selects: Vec::new(),
                        scoped: false,
                    }],
                    span,
                    cached_signal_id: crate::ast::cache::SignalCache::new(None),
                    cached_resolved_name: crate::ast::cache::NameCache::new(),
                    bound: crate::ast::binding::Bound::UNSET,
                })),
                span,
            )
        };
        let pairs: Vec<(String, String)> = dst
            .iter()
            .zip(src)
            .map(|(d, s)| (d.1.clone(), s.1.clone()))
            .collect();
        for (d, s) in pairs {
            let (l, r) = (leaf(&d, lvalue.span), leaf(&s, rvalue.span));
            let kind = match nb_delay {
                None => StatementKind::BlockingAssign {
                    lvalue: l,
                    rvalue: r,
                },
                Some(delay) => StatementKind::NonblockingAssign {
                    lvalue: l,
                    delay: delay.clone(),
                    rvalue: r,
                },
            };
            if !self.compile_stmt_strict(&Statement::new(kind, stmt.span)) {
                return Some(false);
            }
        }
        Some(true)
    }

    /// An assignment or increment whose target select holds `$`.
    fn writes_through_dollar(stmt: &Statement) -> bool {
        use crate::compiler::simulator::Simulator;
        let target = match &stmt.kind {
            StatementKind::BlockingAssign { lvalue, .. }
            | StatementKind::NonblockingAssign { lvalue, .. } => lvalue,
            StatementKind::Expr(e) => match &e.kind {
                ExprKind::AssignExpr { lvalue, .. } => lvalue,
                ExprKind::Unary {
                    op: UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr,
                    operand,
                } => operand,
                _ => return false,
            },
            _ => return false,
        };
        Simulator::select_mentions_dollar(target)
    }

    /// The operand of an increment names a local of the body being inlined.
    fn operand_is_inlined_local(&self, operand: &Expression) -> bool {
        matches!(&operand.kind, ExprKind::Ident(h) if self.names_inlined_local(h))
    }

    /// §11.4.2: an increment or decrement statement in a module process
    /// (`q[0].cnt--;`, `lane_bits[k]++;`) behaves as the blocking assignment
    /// `x = x + 1` (`x - 1`), so it compiles through exactly that assignment
    /// whenever its target does. Only an operand without side effects
    /// qualifies, since the lowering evaluates it twice. Returns false with
    /// nothing emitted when the assignment does not compile.
    pub(super) fn compile_incdec_as_assign(
        &mut self,
        operand: &Expression,
        op: BinaryOp,
        span: crate::ast::Span,
    ) -> bool {
        if self.method_mode || !Self::incdec_operand_pure(operand) {
            return false;
        }
        let one = Expression::new(
            ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                size: None,
                signed: true,
                base: crate::ast::expr::NumberBase::Decimal,
                value: "1".to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            })),
            span,
        );
        let rvalue = Expression::new(
            ExprKind::Binary {
                op,
                left: Box::new(operand.clone()),
                right: Box::new(one),
            },
            span,
        );
        let assign = Statement::new(
            StatementKind::BlockingAssign {
                lvalue: operand.clone(),
                rvalue,
            },
            span,
        );
        let start = self.insns.len();
        let start_reg = self.next_reg;
        let saved_reason = self.bail_reason;
        let saved_mute = std::mem::replace(&mut self.fallback_trace_muted, true);
        // An assignment that only compiled as its own interpreter fallback is
        // no gain: the caller falls the original statement back instead.
        let compiled = self.compile_stmt_strict(&assign)
            && !self.register_overflow
            && !self.insns[start..]
                .iter()
                .any(|i| matches!(i, Insn::StmtFallback(..)));
        self.fallback_trace_muted = saved_mute;
        if compiled {
            return true;
        }
        self.truncate_insns(start);
        self.next_reg = start_reg;
        self.bail_reason = saved_reason;
        false
    }

    /// An increment/decrement operand that can be read and written as two
    /// separate evaluations: names, constant or name-valued selects and
    /// member selects, with no call, assignment or nested increment.
    pub(super) fn incdec_operand_pure(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => h
                .path
                .iter()
                .all(|seg| seg.selects.iter().all(Self::incdec_operand_pure)),
            ExprKind::Number(_) => true,
            ExprKind::Paren(inner) => Self::incdec_operand_pure(inner),
            ExprKind::MemberAccess(bx_member_access) => { let expr = &bx_member_access.expr; Self::incdec_operand_pure(expr) },
            ExprKind::Index { expr, index } => {
                Self::incdec_operand_pure(expr) && Self::incdec_operand_pure(index)
            }
            ExprKind::RangeSelect(bx_range_select) => {let (expr, left, right) = (&bx_range_select.expr, &bx_range_select.left, &bx_range_select.right);
                Self::incdec_operand_pure(expr)
                    && Self::incdec_operand_pure(left)
                    && Self::incdec_operand_pure(right)
            }
            ExprKind::Unary { op, operand } => {
                !matches!(
                    op,
                    UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr
                ) && Self::incdec_operand_pure(operand)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::incdec_operand_pure(left) && Self::incdec_operand_pure(right)
            }
            _ => false,
        }
    }

    fn instance_event_declared(&self, name: &str) -> bool {
        let (Some(classes), Some(mut cls)) = (self.classes, self.method_class.as_deref()) else {
            return false;
        };
        for _ in 0..classes.len() {
            let Some(cd) = classes.get(cls) else { break };
            if let Some(dt) = cd.property_types.get(name) {
                return !cd.static_properties.contains(name)
                    && !cd.prop_coll_shapes.contains_key(name)
                    && self.is_event_dt(dt);
            }
            let Some(parent) = cd.extends.as_deref() else { break };
            cls = parent;
        }
        false
    }

    fn compile_stmt_strict(&mut self, stmt: &Statement) -> bool {
        // §7.10: a target whose select holds `$` goes to the interpreter
        // whole; `assign_value` binds each `$` to its own base before it
        // stores.
        if Self::writes_through_dollar(stmt) {
            self.bail("dollar_lvalue");
            return false;
        }
        if let Some(done) = self.compile_struct_local_call(stmt) {
            return done;
        }
        if let Some(done) = self.compile_unpacked_struct_copy(stmt) {
            if !done {
                self.bail("Stmt_unpacked_struct_whole");
            }
            return done;
        }
        match &stmt.kind {
            StatementKind::EventTrigger { name, nonblocking, target, .. }
                if self.method_mode
                    && self.inlining_stack.is_empty()
                    && target.as_deref().is_none_or(|e| self.loop_collection_name(e) == Some(&name.name))
                    && !self.local_var_regs.contains_key(&name.name)
                    && !self.method_bound_names.contains(&name.name)
                    && self.instance_event_declared(&name.name) =>
            {
                self.emit(Insn::TriggerMember(Box::new(Name(name.name.as_str().into())), *nonblocking));
                true
            }
            // Process-FSM mode: a statement-level timing control becomes a
            // wait insn followed by its guarded statement. Star (`@*`) and
            // intra-assignment forms never reach here (gated by the caller /
            // canonicalized into marker calls that fail compile_expr).
            StatementKind::TimingControl {
                control,
                stmt: inner,
            } if self.allow_waits => {
                match control {
                    crate::ast::stmt::TimingControl::Delay(d) => {
                        // §3.14.3: `1step` is one global tick, not a value the
                        // wait rounds to the scope's precision; the
                        // interpreter's delay path handles it (#615).
                        if matches!(&d.kind, ExprKind::SystemCall(__z)
                            if matches!(&**__z, SystemCallData { name, .. }
                                if name == crate::compiler::elaborate::ONE_STEP_DELAY))
                        {
                            return false;
                        }
                        let Some(r) = self.compile_expr(d, 0) else {
                            return false;
                        };
                        self.emit(Insn::WaitDelayReg(r));
                    }
                    crate::ast::stmt::TimingControl::Event(ev) => {
                        if matches!(
                            ev,
                            crate::ast::stmt::EventControl::Star
                                | crate::ast::stmt::EventControl::ParenStar
                        ) {
                            return false;
                        }
                        self.wait_specs.push(ev.clone());
                        self.emit(Insn::WaitEdge((self.wait_specs.len() - 1) as u32));
                    }
                }
                return self.compile_stmt(inner);
            }
            // Process-FSM mode: `forever <body-with-waits>` is the FSM's
            // native shape — body then an unconditional back-jump. The ≥1
            // wait gate at registration guarantees each iteration suspends.
            StatementKind::Forever { body } if self.allow_waits && Self::stmt_is_blocking(body) => {
                let top = self.insns.len() as u32;
                if !self.compile_stmt(body) {
                    return false;
                }
                self.emit(Insn::Jump(top));
                return true;
            }
            // Process-FSM mode: `repeat (N) <body-with-waits>` compiles to a
            // counted loop (count evaluated ONCE, §12.7.2) so the classic
            // `repeat (n) @(posedge clk);` cycle-wait works. Wait-free
            // repeats keep the existing unroll paths below.
            StatementKind::Repeat { count, body }
                if self.allow_waits && Self::stmt_is_blocking(body) =>
            {
                // A real count rounds to an integer (§12.7.2); the counted
                // loop below would decrement the real itself. Interpret it.
                if self.expr_may_be_real(count) {
                    self.bail("Repeat_real_count");
                    return false;
                }
                let Some(cnt) = self.compile_expr(count, 0) else {
                    return false;
                };
                let ctr = self.alloc_reg();
                self.emit(Insn::Move(ctr, cnt));
                // §12.7.2/§6.12.2: a signed-negative count (e.g. `repeat(-1)`)
                // means ZERO iterations — mirrors the interpreter's
                // `repeat_count`, which clamps signed values with `.max(0)`.
                // Without this guard, `repeat(-1)` would read back as
                // 0xFFFFFFFF (non-zero, non-XZ) and spin ~2^32 times.
                let neg_test = self.alloc_reg();
                let signed_zero = self.alloc_reg();
                let mut zv = Value::from_u64(0, 32);
                zv.is_signed = true;
                self.emit(Insn::LoadConst(signed_zero, Box::new(zv)));
                // Signed compare (both operands need is_signed for `Lt` to
                // use signed semantics): neg = (signed ctr < 0).
                self.emit(Insn::Lt(neg_test, ctr, signed_zero));
                let neg_jump = self.insns.len();
                // Skip the counted loop when the count is negative or X/Z
                // (`BranchUnlessZero` jumps unless the test is a definite 0;
                // the BranchIfFalse below would exit on X/Z as well).
                self.emit(Insn::BranchUnlessZero(neg_test, 0));
                let top = self.insns.len() as u32;
                let branch_idx = self.insns.len();
                // Exits when the counter is no longer definitely non-zero
                // (X/Z counts as zero, matching the interpreter's repeat).
                self.emit(Insn::BranchIfFalse(ctr, 0));
                if !self.compile_stmt(body) {
                    return false;
                }
                let one = self.alloc_reg();
                self.emit(Insn::LoadConst(one, Box::new(Value::from_u64(1, 32))));
                self.emit(Insn::Sub(ctr, ctr, one));
                self.emit(Insn::Jump(top));
                let end = self.insns.len() as u32;
                self.insns[branch_idx] = Insn::BranchIfFalse(ctr, end);
                self.insns[neg_jump] = Insn::BranchUnlessZero(neg_test, end);
                return true;
            }

            StatementKind::Null | StatementKind::Import(_) => true,
            // §13.4.1 early return inside an INLINED body: move the value
            // into the result register and jump to the body end (patched by
            // the inliner). Outside an inline there is nothing to return to.
            // class-perf method-mode: an explicit `return e;` in a compiled
            // class method writes e into the designated return register and
            // jumps to the method's common exit (the prologue reads that
            // register's value and returns it to the caller). Trailing/jump
            // targets are back-patched like `inline_ret_jumps` below.
            // §13.4.1: a nested inline returns to its caller inside this
            // method, using inline_ret below, rather than ending the method.
            StatementKind::Return(e) if self.method_mode && self.inline_ret.is_none() => {
                // class-perf collection-return: only `return '{…}` literals
                // are admitted — each element lands in a contiguous arg slot
                // and one `RetCollection` hands the range to the interpreter's
                // snapshot store (mirrors the AST path's
                // `populate_queue_from_init(RET_SNAP, e)` + pending hand-off).
                // Any other return expression form bails — the interpreter's
                // conversion/concat paths for queue-typed values are not
                // reproduced.
                if self.method_ret_is_collection {
                    let Some(items) = e else {
                        self.bail("Return_collection_empty");
                        return false;
                    };
                    let crate::ast::expr::ExprKind::AssignmentPattern(items) = &items.kind else {
                        self.bail("Return_collection_not_literal");
                        return false;
                    };
                    let element = self
                        .method_return_type
                        .and_then(|dt| self.local_kind_of(dt, None));
                    let n = items.len() as u32;
                    let arg_start = self.alloc_reg();
                    for _ in 1..items.len() {
                        self.alloc_reg();
                    }
                    if self.register_overflow {
                        return false;
                    }
                    for (i, item) in items.iter().enumerate() {
                        let crate::ast::expr::AssignmentPatternItem::Ordered(item) = item else {
                            self.bail("Return_collection_named_item");
                            return false;
                        };
                        // Other element types and replicated pattern items use the interpreter.
                        let Some(kind @ LocalKind::Int { width, .. }) = element else {
                            self.bail("Return_collection_element_type");
                            return false;
                        };
                        if matches!(
                            item.kind,
                            ExprKind::Replication(_) | ExprKind::AssignmentPattern(_)
                        ) {
                            self.bail("Return_collection_nested_pattern");
                            return false;
                        }
                        let Some(value) = self.compile_expr(item, width) else {
                            return false;
                        };
                        let slot = arg_start + i as RegId;
                        self.emit(Insn::Move(slot, value));
                        self.emit_real_to_int_fit(slot, item, width);
                        self.emit(Insn::Resize(slot, width));
                        self.local_kinds.insert(slot, kind);
                        self.emit_local_fit(slot);
                    }
                    self.emit(Insn::RetCollection(arg_start as u32, n));
                    let j = self.insns.len();
                    self.emit(Insn::Jump(0));
                    self.method_ret_jumps.push(j);
                    return true;
                }
                // §13.4.1: an unpacked-struct result is returned in its leaves;
                // a call returning one inlines once over the members.
                if !self.method_result_leaves.is_empty() {
                    if let Some(e) = e {
                        let ExprKind::Call(call) = &e.kind else {
                            self.bail("Return_struct_shape");
                            return false;
                        };
                        let leaves: Vec<(String, String, LocalKind)> = self
                            .method_result_leaves
                            .iter()
                            .map(|(k, kind)| {
                                let m = k.split_once('.').map_or(k.as_str(), |(_, m)| m);
                                (
                                    m.to_string(),
                                    crate::compiler::struct_formal_leaves::leaf_local_name(k),
                                    *kind,
                                )
                            })
                            .collect();
                        if !self.compile_struct_call_into(&call.func, &call.args, &leaves) {
                            return false;
                        }
                    }
                    let j = self.insns.len();
                    self.emit(Insn::Jump(0));
                    self.method_ret_jumps.push(j);
                    return true;
                }
                if let Some(e) = e {
                    let Some(rv) = self.method_return_val_reg else {
                        self.bail("Return_value_in_void");
                        return false;
                    };
                    // Class-handle returns pass the slot value through UNTOUCHED
                    // (no Resize), mirroring the interpreter, which never
                    // resizes/stamps a non-integral (handle) return. The result
                    // width is therefore allowed to be absent when
                    // `method_result_is_class` is set.
                    // §13.4.1: a `real` result converts the returned value.
                    if self.method_result_is_real {
                        let Some(v) = self.compile_expr(e, 0) else {
                            return false;
                        };
                        self.emit(Insn::Move(rv, v));
                        if !self.expr_is_real_static(e) {
                            self.emit_to_real(rv);
                        }
                        let j = self.insns.len();
                        self.emit(Insn::Jump(0));
                        self.method_ret_jumps.push(j);
                        return true;
                    }
                    let w = if let Some(w) = self
                        .method_result_reg
                        .and_then(|_| self.method_result_width)
                    {
                        w
                    } else if self.method_result_is_class || self.method_result_is_string {
                        0
                    } else {
                        self.bail("Return_unknown_width");
                        return false;
                    };
                    self.pattern_ctx = self.method_return_type.cloned();
                    let Some(v) = self.compile_expr(e, w) else {
                        return false;
                    };
                    self.emit(Insn::Move(rv, v));
                    if w > 0 {
                        // §13.4.1, §6.12.1: an integral result rounds a real.
                        if matches!(self.local_kinds.get(&rv), Some(LocalKind::Int { .. })) {
                            self.emit_real_to_int_fit(rv, e, w);
                        }
                        self.emit(Insn::Resize(rv, w));
                        self.emit_local_fit(rv);
                    }
                }
                let j = self.insns.len();
                self.emit(Insn::Jump(0));
                self.method_ret_jumps.push(j);
                true
            }
            StatementKind::Return(e) => {
                let Some((slot, w)) = self.inline_ret else {
                    self.bail("Return_outside_inline");
                    return false;
                };
                if let Some(e) = e {
                    let Some(slot) = slot else {
                        self.bail("Return_value_in_void");
                        return false;
                    };
                    self.pattern_ctx = self.inline_ret_ty.clone();
                    let Some(v) = self.compile_expr(e, w) else {
                        return false;
                    };
                    self.emit(Insn::Move(slot, v));
                    // §13.4.1: the returned value converts to the declared
                    // type. A real return converts an integral value; an
                    // integral return rounds a real (`emit_real_to_int_fit`
                    // for the 64-bit width `Resize` keeps a real at).
                    if self.inline_ret_real {
                        if w > 0 {
                            self.emit(Insn::Resize(slot, w));
                        }
                        if !self.expr_is_real_static(e) {
                            self.emit_to_real(slot);
                        }
                    } else if w > 0 {
                        self.emit_real_to_int_fit(slot, e, w);
                        self.emit(Insn::Resize(slot, w));
                        self.emit_local_fit(slot);
                    }
                }
                let j = self.insns.len();
                self.emit(Insn::Jump(0));
                self.inline_ret_jumps.push(j);
                true
            }
            StatementKind::VarDecl {
                data_type,
                lifetime,
                declarators,
            } => {
                if self.method_mode && self.class_alias_dynamic_width(data_type) {
                    self.bail("class_alias_runtime_width");
                    return false;
                }
                for decl in declarators {
                    if !self.compile_stmt_decl_item(stmt.span, data_type, lifetime, decl) {
                        return false;
                    }
                }
                true
            }
            StatementKind::ParamDecl {
                data_type,
                declarators,
                ..
            } => {
                if self.method_mode && self.class_alias_dynamic_width(data_type) {
                    self.bail("class_alias_runtime_width");
                    return false;
                }
                let untyped = matches!(
                    data_type,
                    crate::ast::types::DataType::Implicit { dimensions, .. }
                        if dimensions.is_empty()
                );
                for decl in declarators {
                    let eff_dt = if untyped
                        && let crate::ast::types::DataType::Implicit { signing, .. } = data_type
                    {
                        Some(self.untyped_param_effective_dt(
                            signing,
                            decl.init.as_deref(),
                            stmt.span,
                        ))
                    } else {
                        None
                    };
                    let dt = eff_dt.as_ref().unwrap_or(data_type);
                    if !self.compile_stmt_decl_item(stmt.span, dt, &None, decl) {
                        return false;
                    }
                }
                true
            }
            StatementKind::NonblockingAssign { lvalue, rvalue, .. } => {
                // §25.9: the interpreter binds a virtual interface; a compiled
                // store would only copy the instance name's signal value.
                if self.names_virtual_interface(lvalue) {
                    self.bail("virtual_interface_assign");
                    return self.emit_fallback(stmt);
                }
                // §9.4.5 / §14.16 intra-assignment timing markers
                // (`lhs <= #d rhs`, `<= @(e) rhs`, `<= ##n rhs`) must reach
                // the interpreter's NBA arm, which schedules the update d
                // ticks out. Compiled as a plain expression the marker is an
                // unknown system call that yields its RHS with the delay
                // silently dropped (issue #160).
                if Self::is_intra_timing_marker(rvalue) {
                    // §9.4.5: a whole module variable with a run-time
                    // `#(d)` compiles; every other form stays here.
                    if self.compile_nba_intra_delay(lvalue, rvalue) {
                        return true;
                    }
                    self.bail("nba_intra_timing");
                    return self.emit_fallback(stmt);
                }
                // §7.6: a whole copy between two same-shaped fixed-size
                // unpacked arrays is one element NBA per position (#2461).
                if self.try_compile_whole_array_copy(lvalue, rvalue, true) {
                    return true;
                }
                // Unpacked copies snapshot the RHS and schedule one update
                // per element. The scalar NBA instructions cannot do that.
                if self.names_unpacked_collection(lvalue)
                    || self.names_unpacked_collection(rvalue)
                {
                    self.bail("nba_unpacked_collection");
                    return self.emit_fallback(stmt);
                }
                if self.is_event_expr(lvalue) {
                    self.bail("event_assign");
                    return self.emit_fallback(stmt);
                }
                let width = self.store_width(lvalue, rvalue);
                let start = self.insns.len();
                let start_reg = self.next_reg;
                let rctx = self.assign_rhs_ctx(lvalue, width);
                self.pattern_ctx = self.lvalue_pattern_ctx(lvalue, rvalue);
                let compiled = self.compile_assign_rhs(rvalue, rctx);
                self.pattern_ctx = None;
                if let Some(mut val_reg) = compiled {
                    if self.lvalue_is_real(lvalue) && !self.expr_is_real_static(rvalue) {
                        let t = self.alloc_reg();
                        self.emit(Insn::Move(t, val_reg));
                        self.emit_real_target_fit(t, rvalue);
                        val_reg = t;
                    }
                    // Note: NbaAssign itself performs §10.7 assignment-padding resize,
                    // so we don't emit a generic (zero-extending) Resize here — that
                    // would strip X/Z from the MSB before the assignment could X/Z-extend.
                    if self.compile_nba_target(lvalue, val_reg, width) {
                        return true;
                    }
                    self.bail("nba_target");
                } else {
                    self.bail("nba_rvalue");
                }
                // Roll back partial work and emit fallback if allowed.
                self.truncate_insns(start);
                self.next_reg = start_reg;
                self.emit_fallback(stmt)
            }
            StatementKind::BlockingAssign { lvalue, rvalue } => {
                // §7.4, §7.5.1: an element store or `new[n]` of a frame array.
                if let Some(done) = self.compile_frame_array_assign(lvalue, rvalue) {
                    return done;
                }
                // §7.2: a whole unpacked-struct variable kept in leaf locals,
                // assigned from a call returning that struct.
                if let Some(done) = self.compile_struct_var_assign(lvalue, rvalue) {
                    return done;
                }
                // §25.9: the interpreter binds a virtual interface; a compiled
                // store would only copy the instance name's signal value.
                if self.names_virtual_interface(lvalue) {
                    self.bail("virtual_interface_assign");
                    return self.emit_fallback(stmt);
                }
                // Same intra-assignment timing markers on a blocking
                // assignment (`lhs = #d rhs`): the interpreter arm blocks
                // the process; a compiled expression drops the delay.
                if Self::is_intra_timing_marker(rvalue) {
                    self.bail("blocking_intra_timing");
                    return self.emit_fallback(stmt);
                }
                if self.method_mode
                    && let ExprKind::Concatenation(parts) = &rvalue.kind
                    && let Some(op) = self.concat_member_queues(lvalue, parts)
                {
                    self.emit(op);
                    return true;
                }
                // §7.6: a local queue or dynamic array lives in the call
                // frame, so a scalar load would lose its elements and size.
                if self.method_mode
                    && let Some(dst) = self.loop_collection_name(lvalue)
                    && self.coll_elem_member_names.contains(dst)
                    && let ExprKind::Ident(h) = &rvalue.kind
                    && !h.module_scoped
                    && h.root.is_none()
                    && let [seg] = h.path.as_slice()
                    && seg.selects.is_empty()
                    && !seg.scoped
                    && self.local_coll_names.contains(&seg.name.name)
                    && !self.local_var_regs.contains_key(&seg.name.name)
                    && let Some(cd) = self.classes.and_then(|cs| cs.get(self.method_class.as_ref()?))
                    && cd.queue_property_names.contains(dst)
                    && !cd.static_properties.contains(dst)
                    && !cd.prop_coll_shapes.contains_key(dst)
                {
                    self.emit(Insn::CopyLocalQueue(Box::new(NamePair(
                        dst.into(),
                        seg.name.name.as_str().into(),
                    ))));
                    return true;
                }
                if self.method_mode && matches!(rvalue.kind, ExprKind::AssignmentPattern(_)) {
                    let start = self.insns.len();
                    let next = self.next_reg;
                    if self.replace_literal_queue(lvalue, rvalue).is_some() {
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = next;
                }
                if let Some((w, _)) = self.fixed_element(lvalue) {
                    let start = self.insns.len();
                    let first = self.next_reg;
                    if let Some(r) = self.compile_expr(rvalue, w)
                        && self.emit_fixed_element(lvalue, Some(r)).is_some()
                    {
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = first;
                }
                if let ExprKind::Index { expr, index } = &lvalue.kind
                    && let Some(k) = self.own_package_var(expr, true)
                {
                    let width = self
                        .assoc_elem_widths
                        .and_then(|m| m.get(&k))
                        .copied()
                        .unwrap_or(0);
                    let start = self.insns.len();
                    let reg = self.next_reg;
                    if let Some(v) = self.compile_expr(rvalue, width)
                        && let Some(idx) = self.compile_expr(index, 0)
                    {
                        self.emit(Insn::StoreCollElem(StoreCollElemData::boxed(
                            0,
                            format!("\0pkg:{k}").into_boxed_str(),
                            idx,
                            v,
                        )));
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = reg;
                }
                if let Some((name, _)) = self.member_sequence(lvalue)
                    && let ExprKind::Call(c) = &rvalue.kind
                    && let ExprKind::Ident(h) = &c.func.kind
                    && h.path.len() == 1
                    && h.path[0].name.name == "new"
                    && let [size] = c.args.as_slice()
                    && let Some(receiver) = self.method_this_reg
                {
                    let start = self.insns.len();
                    let reg = self.next_reg;
                    if let Some(count) = self.compile_expr(size, 0) {
                        self.emit(Insn::NewSequence(
                            receiver,
                            count,
                            Box::new(Name(name.into_boxed_str())),
                        ));
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = reg;
                }
                // §7.5.1: an automatic array belongs to this call's frame.
                if self.method_mode
                    && self.inlining_stack.is_empty()
                    && let Some(key) = self.local_coll_lhs_key(lvalue)
                    && let ExprKind::Call(call) = &rvalue.kind
                    && let ExprKind::Ident(h) = &call.func.kind
                    && h.path.len() == 1
                    && h.path[0].name.name == "new"
                    && let [size] = call.args.as_slice()
                {
                    let start = self.insns.len();
                    let reg = self.next_reg;
                    if let Some(count) = self.compile_expr(size, 0) {
                        self.emit(Insn::NewSequence(
                            count,
                            count,
                            Box::new(Name(key.into_boxed_str())),
                        ));
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = reg;
                }
                // §7.5.1: the size is a bytecode operand. A constructor with
                // a source collection still needs a snapshot before resizing.
                if self.method_mode
                    && self.inlining_stack.is_empty()
                    && let ExprKind::Call(call) = &rvalue.kind
                    && let ExprKind::Ident(h) = &call.func.kind
                    && h.path.len() == 1
                    && h.path[0].name.name == "new"
                    && let [size] = call.args.as_slice()
                    && let ExprKind::Ident(lhs) = &lvalue.kind
                    && lhs.path.len() == 1
                    && lhs.path[0].selects.is_empty()
                    && let name = &lhs.path[0].name.name
                    && (self.coll_member_names.contains(name)
                        || self.static_coll_member_names.contains(name)
                        || self.lexical_collections.contains(name))
                    && !self.local_var_regs.contains_key(name)
                    && !self.local_coll_names.contains(name)
                    && !self.method_frame_formal_names.contains(name)
                    && (self.static_coll_member_names.contains(name)
                        || self.lexical_elements.contains(name)
                            && self
                                .classes
                                .and_then(|m| m.get(self.method_class.as_ref()?))
                                .is_some_and(|cd| cd.queue_properties.contains_key(name))
                        || self
                            .method_admission
                            .as_ref()
                            .and_then(|m| m.instance_colls.get(self.method_class.as_ref()?))
                            .is_some_and(|f| f.dense.contains(name)))
                    && let Some(receiver) = self.method_this_reg
                {
                    let start = self.insns.len();
                    let reg = self.next_reg;
                    if let Some(count) = self.compile_expr(size, 0) {
                        self.emit(Insn::NewSequence(
                            receiver,
                            count,
                            Box::new(Name(name.as_str().into())),
                        ));
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = reg;
                }
                if self.method_mode
                    && let Some(ok) = self.compile_struct_assignment(lvalue, rvalue)
                {
                    return ok;
                }
                if self.method_mode
                    && let Some(ok) = self.compile_vif_copy(lvalue, rvalue)
                {
                    return ok;
                }
                if self.method_mode
                    && matches!(
                        lvalue.kind,
                        ExprKind::Index { .. } | ExprKind::RangeSelect(_)
                    )
                {
                    let start = self.insns.len();
                    let reg = self.next_reg;
                    if self.compile_packed_element_update(lvalue, rvalue).is_some()
                        || self.compile_literal_slice(lvalue, rvalue).is_some()
                    {
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = reg;
                }
                // class-perf Step 9b-ii: member-collection ELEMENT store
                // (`q[i] = v`, `aa[k] = v`, dotted forms). Must hook BEFORE
                // the `infer_lhs_width` Resize below: its Index arm guesses
                // 1 bit for a member collection (no element-width signal
                // entry) and would destroy the value before the runtime
                // store sees it — the interpreter fits the element width
                // from the live store inside `assign_value_index`. The
                // rvalue compiles at its RAW width; the exec arm delegates
                // to the interpreter's §10.7 fit. Admission is the same
                // receiver matrix as the read; a rejection falls through to
                // the ordinary AST path (all-or-nothing statement).
                // `aa[k] = new(..)` on an associative member whose element
                // class is known (and not parameterized): construct, then a
                // plain element store of the handle (aionhw/xezim#2460).
                let new_elem_cls = match &lvalue.kind {
                    ExprKind::Index { expr, .. }
                        if Self::is_new_shape(rvalue) && !Self::is_dyn_new_shape(rvalue) =>
                    {
                        self.new_elem_target_for(expr)
                    }
                    _ => None,
                };
                if self.method_mode
                    && let ExprKind::Index { expr, index } = &lvalue.kind
                    && self.member_coll_elem_target(expr).is_some()
                    // The interpreter's statement path returns EARLY (before
                    // its member-element arm) for an aggregate-pattern RHS
                    // (`aa[k] = '{...}` spreads) and for a `new` RHS
                    // (`mb[i] = new(...)` allocates / constructs) — neither
                    // is a plain element store. Keep both shapes AST, except
                    // a `new` whose class is known (above).
                    && (new_elem_cls.is_some() || !match &rvalue.kind {
                        ExprKind::AssignmentPattern(..) | ExprKind::TypedPattern { .. } => true,
                        ExprKind::Call(bx_call1) => { let func = &bx_call1.func; matches!(
                            &func.kind,
                            ExprKind::Ident(h)
                                if h.path.len() == 1 && h.path[0].name.name == "new"
                        ) },
                        ExprKind::Ident(h) => {
                            h.path.len() == 1 && h.path[0].name.name == "new"
                        }
                        _ => false,
                    })
                {
                    let start = self.insns.len();
                    let start_reg = self.next_reg;
                    // §11.6.1: the element's declared width is the context
                    // (`d[i] = d[i] & ((1 << w) - 1)` on `bit [1023:0] d[]`).
                    let ctx = self.member_coll_elem_width(expr).unwrap_or(0);
                    let val = match &new_elem_cls {
                        Some(cls) => self.compile_new_construct(rvalue, cls),
                        None => self.compile_expr(rvalue, ctx),
                    };
                    if let Some(val_reg) = val
                        && self.compile_member_coll_elem_store(expr, index, val_reg)
                    {
                        return true;
                    }
                    self.truncate_insns(start);
                    self.next_reg = start_reg;
                    // Fall through to the AST fallback below.
                    self.bail("coll_elem_store");
                    return self.emit_fallback(stmt);
                }
                if self.is_event_expr(lvalue) {
                    self.bail("event_assign");
                    return self.emit_fallback(stmt);
                }
                // §7.6: a whole copy between two same-shaped fixed-size
                // unpacked arrays, element by element (#2461).
                if self.try_compile_whole_array_copy(lvalue, rvalue, false) {
                    return true;
                }
                let width = self.store_width(lvalue, rvalue);
                let start = self.insns.len();
                let start_reg = self.next_reg;
                // Step 9g: `lhs = new` / `lhs = new(args)` — the
                // constructed class is the LHS's DECLARED type (§8.8); a
                // handle needs no Resize regardless of the inferred width.
                let new_cls = if Self::is_new_shape(rvalue) {
                    let Some(class) = self.new_target_for(lvalue) else {
                        // §8.7: interpret the assignment as a whole when the
                        // bytecode compiler cannot resolve the target class.
                        self.bail("new_target_class");
                        return self.emit_fallback(stmt);
                    };
                    Some(class)
                } else {
                    None
                };
                let via_new =
                    new_cls.is_some() || matches!(rvalue.kind, ExprKind::ShallowCopy { .. });
                let compiled = if let Some(cls) = new_cls {
                    self.compile_new_construct(rvalue, &cls)
                } else {
                    let rctx = self.assign_rhs_ctx(lvalue, width);
                    self.pattern_ctx = self.lvalue_pattern_ctx(lvalue, rvalue);
                    let saved_impure = std::mem::replace(
                        &mut self.impure_inline_ok,
                        matches!(lvalue.kind, ExprKind::Ident(_))
                            && Self::calls_evaluated_once(rvalue),
                    );
                    let v = self.compile_assign_rhs(rvalue, rctx);
                    self.impure_inline_ok = saved_impure;
                    v
                };
                self.pattern_ctx = None;
                if let Some(val_reg) = compiled {
                    // class-perf collection-return store (§13.4):
                    // `q_local = coll_fn(..)`. The callee hands a queue /
                    // array result through the `pending_ret_collection` side
                    // channel, which the call's exec arm records in
                    // `vm_ret_coll`; AssignPendingColl copies it whole into
                    // the local (or assigns the scalar result when nothing was
                    // handed back). Only when the value register is the
                    // result of the LAST call instruction emitted for the
                    // RHS, so the recorded collection is this call's.
                    if self.method_mode
                        && matches!(rvalue.kind, ExprKind::Call(_))
                        && let Some(key) = self.local_coll_lhs_key(lvalue)
                        && self.insns[start..]
                            .iter()
                            .rev()
                            .find_map(Self::call_insn_dest)
                            == Some(val_reg)
                    {
                        self.emit(Insn::AssignPendingColl(AssignPendingCollData::boxed(
                            key.into_boxed_str(),
                            val_reg,
                        )));
                        return true;
                    }
                    let lhs_is_str = self.lvalue_is_string_target_static(lvalue);
                    let store_reg = if matches!(&lvalue.kind, ExprKind::Ident(h)
                        if h.path.len()==1 && h.path[0].selects.is_empty()
                        && self.bare_real_property(&h.path[0].name.name))
                    {
                        // A real property has no packed width. Resizing to the
                        // inferred integral width would round every update.
                        self.emit_real_target_fit(val_reg, rvalue);
                        val_reg
                    } else if lhs_is_str {
                        if !self.expr_has_string_type_static(rvalue) {
                            let tr = self.alloc_reg();
                            self.emit(Insn::StrOp(StrOpData::boxed(tr, StrOpKind::ToStr, Box::new(vec![val_reg]))));
                            tr
                        } else {
                            val_reg
                        }
                    } else {
                        if width > 0 && !via_new && !self.expr_is_string_static(rvalue) {
                            // §10.7, §6.12.1: a real stored into an integral
                            // variable is rounded (`l = r;` with `longint l`).
                            if !self.value_may_be_real(lvalue) {
                                self.emit_real_to_int_fit(val_reg, rvalue, width);
                            } else if self.lvalue_is_real(lvalue) {
                                self.emit_real_target_fit(val_reg, rvalue);
                            }
                            self.emit(Insn::Resize(val_reg, width));
                        }
                        val_reg
                    };
                    // class-perf P2: STRING member store (`m_leaf_name = name`)
                    // whose RHS is from the string-valued expr universe. The
                    // heap round-trip is exact for string Values — the store
                    // executor's fit_class_prop has no declared integral
                    // width for a string slot and clones the Value verbatim,
                    // same as the AST store. Bare this-relative and dotted
                    // chain targets only; shadow-gated like the integral path.
                    if self.method_mode
                        && width == 0
                        && !via_new
                        && (lhs_is_str || self.expr_is_string_static(rvalue))
                        && self.method_string_store_target(lvalue, store_reg)
                    {
                        return true;
                    }
                    if self.compile_blocking_target(lvalue, store_reg, width) {
                        return true;
                    }
                    self.bail("blocking_target");
                } else {
                    self.bail("blocking_rvalue");
                }
                self.truncate_insns(start);
                self.next_reg = start_reg;
                self.emit_fallback(stmt)
            }
            StatementKind::If {
                unique_priority,
                condition,
                then_stmt,
                else_stmt,
                ..
            } => {
                // §12.4.2: a qualified chain compiles its violation checks
                // (overlap, or no true condition and no `else`) with it.
                let qual = unique_priority.as_ref().map(|up| match up {
                    crate::ast::stmt::UniquePriority::Unique => QualKind::Unique,
                    crate::ast::stmt::UniquePriority::Unique0 => QualKind::Unique0,
                    crate::ast::stmt::UniquePriority::Priority => QualKind::Priority,
                });
                if let Some(q) = qual {
                    // Flatten the if-else-if chain so the qualifier applies to
                    // the whole chain (§12.4.2).
                    let mut arms: Vec<(&Expression, &Statement)> = Vec::new();
                    let mut cur_cond: &Expression = condition;
                    let mut cur_then: &Statement = then_stmt;
                    let mut cur_else = else_stmt.as_deref();
                    let final_else: Option<&Statement>;
                    loop {
                        if super::super::simulator::Simulator::cond_uses_pattern_match(cur_cond) {
                            return false;
                        }
                        arms.push((cur_cond, cur_then));
                        match cur_else {
                            Some(Statement {
                                kind:
                                    StatementKind::If {
                                        condition: ic,
                                        then_stmt: it,
                                        else_stmt: ie,
                                        ..
                                    },
                                ..
                            }) => {
                                cur_cond = ic;
                                cur_then = it;
                                cur_else = ie.as_deref();
                            }
                            other => {
                                final_else = other;
                                break;
                            }
                        }
                    }
                    let start = self.insns.len();
                    let start_reg = self.next_reg;
                    if matches!(q, QualKind::Unique | QualKind::Unique0) && arms.len() > 1 {
                        let mut cond_regs = Vec::with_capacity(arms.len());
                        for (c, _) in &arms {
                            let Some(r) = self.compile_expr(c, 0) else {
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                return false;
                            };
                            cond_regs.push(r);
                        }
                        self.emit(Insn::QualCheck(Box::new(QualCheckData {
                            regs: cond_regs.clone(),
                            has_default: final_else.is_some(),
                            is_case: false,
                            qual: q,
                            span: stmt.span,
                        })));
                        let mut end_jumps = Vec::with_capacity(arms.len());
                        let arm_reg_start = self.next_reg;
                        let mut peak_reg = arm_reg_start;
                        for (r, (_, ts)) in cond_regs.into_iter().zip(&arms) {
                            let bidx = self.insns.len();
                            self.emit(Insn::BranchIfFalse(r, 0));
                            if !self.compile_stmt(ts) {
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                return false;
                            }
                            end_jumps.push(self.insns.len());
                            self.emit(Insn::Jump(0));
                            let next = self.insns.len() as u32;
                            self.insns[bidx] = Insn::BranchIfFalse(r, next);
                            peak_reg = peak_reg.max(self.next_reg);
                            self.next_reg = arm_reg_start;
                        }
                        if let Some(el) = final_else {
                            if !self.compile_stmt(el) {
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                return false;
                            }
                            peak_reg = peak_reg.max(self.next_reg);
                        }
                        self.next_reg = peak_reg;
                        let end = self.insns.len() as u32;
                        for idx in end_jumps {
                            self.insns[idx] = Insn::Jump(end);
                        }
                        return true;
                    } else {
                        // Priority-if (or 1-arm unique/unique0): overlap is
                        // allowed or impossible; only no-match without a final
                        // else can violate (for unique/priority).
                        let mut end_jumps = Vec::with_capacity(arms.len());
                        let arm_reg_start = self.next_reg;
                        let mut peak_reg = arm_reg_start;
                        for (c, ts) in &arms {
                            let Some(r) = self.compile_expr(c, 0) else {
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                return false;
                            };
                            let bidx = self.insns.len();
                            self.emit(Insn::BranchIfFalse(r, 0));
                            if !self.compile_stmt(ts) {
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                return false;
                            }
                            end_jumps.push(self.insns.len());
                            self.emit(Insn::Jump(0));
                            let next = self.insns.len() as u32;
                            self.insns[bidx] = Insn::BranchIfFalse(r, next);
                            peak_reg = peak_reg.max(self.next_reg);
                            self.next_reg = arm_reg_start;
                        }
                        if let Some(el) = final_else {
                            if !self.compile_stmt(el) {
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                return false;
                            }
                            peak_reg = peak_reg.max(self.next_reg);
                        } else if matches!(q, QualKind::Unique | QualKind::Priority) {
                            self.emit(Insn::QualViolation(Box::new(QualViolationData {
                                qual: q,
                                is_case: false,
                                overlap: false,
                                span: stmt.span,
                            })));
                        }
                        self.next_reg = peak_reg;
                        let end = self.insns.len() as u32;
                        for idx in end_jumps {
                            self.insns[idx] = Insn::Jump(end);
                        }
                        return true;
                    }
                }
                // §12.6 `if (e matches p)` / `if (... &&& ...)` binds the
                // pattern's `.name`s for the then-branch. That needs the AST
                // interpreter — compiling it to a conditional jump would
                // evaluate the match but drop the bindings, so the branch ran
                // with `n` unset.
                if super::super::simulator::Simulator::cond_uses_pattern_match(condition) {
                    return false;
                }
                let saved_impure = std::mem::replace(
                    &mut self.impure_inline_ok,
                    Self::calls_evaluated_once(condition),
                );
                let cond = self.compile_expr(condition, 0);
                self.impure_inline_ok = saved_impure;
                if let Some(cond_reg) = cond {
                    let branch_idx = self.insns.len();
                    self.emit(Insn::BranchIfFalse(cond_reg, 0)); // placeholder target
                    if !self.compile_stmt(then_stmt) {
                        return false;
                    }
                    if let Some(el) = else_stmt {
                        let jump_idx = self.insns.len();
                        self.emit(Insn::Jump(0)); // placeholder
                        let else_start = self.insns.len() as u32;
                        self.insns[branch_idx] = Insn::BranchIfFalse(cond_reg, else_start);
                        if !self.compile_stmt(el) {
                            return false;
                        }
                        let end = self.insns.len() as u32;
                        self.insns[jump_idx] = Insn::Jump(end);
                    } else {
                        let end = self.insns.len() as u32;
                        self.insns[branch_idx] = Insn::BranchIfFalse(cond_reg, end);
                    }
                    true
                } else {
                    false
                }
            }
            StatementKind::Case {
                unique_priority,
                kind,
                expr,
                items,
                ..
            } => {
                // §12.5.3: a qualified `case` compiles its violation checks
                // with it; one with patterns runs interpreted.
                if unique_priority.is_some() && items.iter().any(|i| i.pattern.is_some()) {
                    return false;
                }
                let qual = unique_priority.as_ref().map(|up| match up {
                    crate::ast::stmt::UniquePriority::Unique => QualKind::Unique,
                    crate::ast::stmt::UniquePriority::Unique0 => QualKind::Unique0,
                    crate::ast::stmt::UniquePriority::Priority => QualKind::Priority,
                });
                // §12.5.4: `case inside` matches each item with the `inside`
                // operator: a range by `>=`/`<=`, a value by `==?` (the
                // item's x/z bits are wildcards) and a real by `==`
                // (§11.4.13). The compare chain below matches by `===`, which
                // agrees with that only for an integral selector and x/z-free
                // integral constant items; anything else leaves the statement
                // to the interpreter's matcher.
                let inside_kind = matches!(kind, crate::ast::stmt::CaseKind::CaseInside);
                // §12.5: a real selector or item compares numerically, not
                // bit for bit (`case (r) 1:` matches `r = 1.0`); the
                // interpreter's matcher does that.
                if matches!(kind, crate::ast::stmt::CaseKind::Case)
                    && (self.expr_is_real_static(expr)
                        || items
                            .iter()
                            .flat_map(|it| it.patterns.iter())
                            .any(|p| self.expr_is_real_static(p)))
                {
                    self.bail("Stmt_Case_real");
                    return self.emit_fallback(stmt);
                }
                // The masked compare reads the selector at its own width, so an
                // operation selector (sized with the items, below) keeps `===`.
                let wild_sel_w = if inside_kind
                    && !matches!(
                        expr.kind,
                        ExprKind::Binary { .. }
                            | ExprKind::Unary { .. }
                            | ExprKind::Conditional { .. }
                    )
                    && self.expr_signedness(expr) == Some(false)
                {
                    Some(self.expr_max_width(expr)).filter(|w| (1..=64).contains(w))
                } else {
                    None
                };
                if inside_kind && !self.case_inside_matches_by_case_eq(expr, items, wild_sel_w) {
                    if qual.is_none() && items.iter().all(|i| i.pattern.is_none()) {
                        let start = self.insns.len();
                        let reg = self.next_reg;
                        if self.compile_scalar_inside_case(expr, items).is_some() {
                            return true;
                        }
                        self.truncate_insns(start);
                        self.next_reg = reg;
                    }
                    self.bail("Stmt_CaseInside");
                    return self.emit_fallback(stmt);
                }
                // §5.7.1, §12.5: a fill selector has the width of the widest item,
                // which the chain cannot give it when their widths differ.
                if !inside_kind && Self::case_fill(expr).is_some() {
                    let mut widths = items
                        .iter()
                        .flat_map(|it| &it.patterns)
                        .map(|p| self.lrm_self_width(p));
                    let first = widths.next();
                    if first == Some(0) || widths.any(|w| Some(w) != first) {
                        self.bail("Stmt_Case_fill");
                        return self.emit_fallback(stmt);
                    }
                }
                // §12.5: the selector and the items are sized to the widest
                // of them. An operation selector (`a8 + 8'd1`) narrower than
                // an item is computed at that width, in the compare chain.
                // Parentheses do not end the operation (§11.6.1): a selector
                // written `(('1 << k))` is still sized with the items, so its
                // `'1` fills 32 bits against an item `1`, not one.
                let operation = |e: &Expression| {
                    let mut e = e;
                    while let ExprKind::Paren(inner) = &e.kind {
                        e = inner;
                    }
                    matches!(
                        e.kind,
                        ExprKind::Binary { .. }
                            | ExprKind::Unary { .. }
                            | ExprKind::Conditional { .. }
                    )
                };
                let patterns = items.iter().flat_map(|it| &it.patterns);
                let op_selector = operation(expr);
                let op_item = !inside_kind && patterns.clone().any(operation);
                let common_w = if op_selector || op_item {
                    let own = self.lrm_self_width(expr);
                    patterns
                        .clone()
                        .filter(|p| !matches!(p.kind, ExprKind::Range(..)))
                        .fold(own, |w, p| w.max(self.lrm_self_width(p)))
                } else {
                    0
                };
                let sel_w =
                    (op_selector && common_w > self.lrm_self_width(expr)).then_some(common_w);
                // The widest item, where a fill label may be wider than the selector.
                let fill_w = if !inside_kind
                    && patterns.clone().any(|p| Self::case_fill(p).is_some())
                {
                    let own = self.lrm_self_width(expr);
                    let widest = patterns.clone().map(|p| self.lrm_self_width(p)).max();
                    widest.filter(|&w| w > own).unwrap_or(0)
                } else {
                    0
                };
                let case_unsigned = !inside_kind
                    && (self.expr_signedness(expr) == Some(false)
                        || patterns
                            .clone()
                            .any(|p| self.expr_signedness(p) == Some(false)));
                // ROM shape: plain `case` whose every arm assigns a CONSTANT
                // to the SAME variable, constant patterns throughout. One
                // table lookup replaces the whole compare chain. `===`
                // semantics hold exactly: the patterns are fully defined, so
                // a selector with any x/z bit matches none of them → default.
                // The lookup reads 64 bits of the selector.
                if sel_w.is_none() && matches!(kind, crate::ast::stmt::CaseKind::Case) {
                    if case_unsigned
                        && (1..=64).contains(&self.expr_max_width(expr))
                        && !matches!(qual, Some(QualKind::Unique | QualKind::Unique0))
                        && let Some((lhs, table, default, res_w)) = self.case_lut_shape(items)
                    {
                        if let Some(sel) = self.compile_expr(expr, 0) {
                            let dst = self.alloc_reg();
                            self.emit(Insn::CaseLut(Box::new(CaseLutData {
                                dest: dst,
                                base: sel,
                                table,
                                default,
                            })));
                            if self.compile_blocking_target(&lhs, dst, res_w) {
                                return true;
                            }
                        }
                        // fall through to the generic chain on any failure
                    }
                    if self.compile_case_jump(expr, items, qual, stmt.span) {
                        return true;
                    }
                }
                if sel_w.is_none()
                    && matches!(
                        kind,
                        crate::ast::stmt::CaseKind::Casez | crate::ast::stmt::CaseKind::Casex
                    )
                    && self.compile_case_mask_jump(kind, expr, items, qual, stmt.span)
                {
                    return true;
                }
                if let Some(val_reg) =
                    self.compile_expr_typed(expr, sel_w.unwrap_or(0), case_unsigned)
                {
                    let mut end_jumps: Vec<usize> = Vec::new();
                    let mut default_item: Option<&Statement> = None;
                    if matches!(qual, Some(QualKind::Unique | QualKind::Unique0)) {
                        let mut item_regs: Vec<(usize, RegId)> = Vec::with_capacity(items.len());
                        for (ii, item) in items.iter().enumerate() {
                            if item.is_default {
                                default_item = Some(&item.stmt);
                                continue;
                            }
                            let mut item_reg: Option<RegId> = None;
                            for pat in &item.patterns {
                                let wild =
                                    wild_sel_w.and_then(|w| self.case_inside_wildcard_item(pat, w));
                                let cmp_reg = if let Some((mask, known)) = wild {
                                    let mask_reg = self.alloc_reg();
                                    self.emit(Insn::LoadConst(mask_reg, Box::new(mask)));
                                    let masked = self.alloc_reg();
                                    self.emit(Insn::BitAnd(masked, val_reg, mask_reg));
                                    let known_reg = self.alloc_reg();
                                    self.emit(Insn::LoadConst(known_reg, Box::new(known)));
                                    let cmp_reg = self.alloc_reg();
                                    self.emit(Insn::CaseEq(cmp_reg, masked, known_reg));
                                    Some(cmp_reg)
                                } else if let Some(pat_reg) =
                                    self.compile_expr_typed(pat, common_w, case_unsigned)
                                {
                                    let cmp_reg = self.alloc_reg();
                                    self.emit(match kind {
                                        crate::ast::stmt::CaseKind::Casez => {
                                            Insn::CasezEq(cmp_reg, val_reg, pat_reg)
                                        }
                                        crate::ast::stmt::CaseKind::Casex => {
                                            Insn::CasexEq(cmp_reg, val_reg, pat_reg)
                                        }
                                        _ => Insn::CaseEq(cmp_reg, val_reg, pat_reg),
                                    });
                                    Some(self.compile_case_fill(pat, kind, val_reg, fill_w, cmp_reg))
                                } else {
                                    None
                                };
                                let Some(cmp_reg) = cmp_reg else {
                                    return false;
                                };
                                item_reg = Some(match item_reg {
                                    None => cmp_reg,
                                    Some(prev) => {
                                        let or_reg = self.alloc_reg();
                                        self.emit(Insn::LogOr(or_reg, prev, cmp_reg));
                                        or_reg
                                    }
                                });
                            }
                            if let Some(ireg) = item_reg {
                                item_regs.push((ii, ireg));
                            }
                        }
                        self.emit(Insn::QualCheck(Box::new(QualCheckData {
                            regs: item_regs.iter().map(|&(_, r)| r).collect(),
                            has_default: default_item.is_some(),
                            is_case: true,
                            qual: qual.unwrap(),
                            span: stmt.span,
                        })));
                        let arm_reg_start = self.next_reg;
                        let mut peak_reg = arm_reg_start;
                        for (ii, ireg) in item_regs {
                            let branch_idx = self.insns.len();
                            self.emit(Insn::BranchIfFalse(ireg, 0));
                            if !self.compile_stmt(&items[ii].stmt) {
                                return false;
                            }
                            end_jumps.push(self.insns.len());
                            self.emit(Insn::Jump(0));
                            let next = self.insns.len() as u32;
                            self.insns[branch_idx] = Insn::BranchIfFalse(ireg, next);
                            peak_reg = peak_reg.max(self.next_reg);
                            self.next_reg = arm_reg_start;
                        }
                        if let Some(def_stmt) = default_item {
                            if !self.compile_stmt(def_stmt) {
                                return false;
                            }
                            peak_reg = peak_reg.max(self.next_reg);
                        }
                        self.next_reg = peak_reg;
                        let end = self.insns.len() as u32;
                        for idx in end_jumps {
                            self.insns[idx] = Insn::Jump(end);
                        }
                        return true;
                    }
                    // Every pattern arm is mutually exclusive and jumps to the
                    // case end after its body. Reuse its temporary registers so
                    // a large constant map does not exhaust the register id
                    // space merely by having many alternatives.
                    let arm_reg_start = self.next_reg;
                    let mut peak_reg = arm_reg_start;
                    for item in items {
                        if item.is_default {
                            default_item = Some(&item.stmt);
                            continue;
                        }
                        // Compile pattern match: val === pattern (or casez/casex
                        // wildcard match per CaseKind).
                        for pat in &item.patterns {
                            // §12.5.4: a wildcard `case inside` item compares
                            // the masked selector with its known bits.
                            let wild =
                                wild_sel_w.and_then(|w| self.case_inside_wildcard_item(pat, w));
                            let cmp_reg = if let Some((mask, known)) = wild {
                                let mask_reg = self.alloc_reg();
                                self.emit(Insn::LoadConst(mask_reg, Box::new(mask)));
                                let masked = self.alloc_reg();
                                self.emit(Insn::BitAnd(masked, val_reg, mask_reg));
                                let known_reg = self.alloc_reg();
                                self.emit(Insn::LoadConst(known_reg, Box::new(known)));
                                let cmp_reg = self.alloc_reg();
                                self.emit(Insn::CaseEq(cmp_reg, masked, known_reg));
                                Some(cmp_reg)
                            } else if let Some(pat_reg) =
                                self.compile_expr_typed(pat, common_w, case_unsigned)
                            {
                                let cmp_reg = self.alloc_reg();
                                self.emit(match kind {
                                    crate::ast::stmt::CaseKind::Casez => {
                                        Insn::CasezEq(cmp_reg, val_reg, pat_reg)
                                    }
                                    crate::ast::stmt::CaseKind::Casex => {
                                        Insn::CasexEq(cmp_reg, val_reg, pat_reg)
                                    }
                                    _ => Insn::CaseEq(cmp_reg, val_reg, pat_reg),
                                });
                                Some(self.compile_case_fill(pat, kind, val_reg, fill_w, cmp_reg))
                            } else {
                                None
                            };
                            if let Some(cmp_reg) = cmp_reg {
                                let branch_idx = self.insns.len();
                                self.emit(Insn::BranchIfFalse(cmp_reg, 0));
                                if !self.compile_stmt(&item.stmt) {
                                    return false;
                                }
                                end_jumps.push(self.insns.len());
                                self.emit(Insn::Jump(0));
                                let next = self.insns.len() as u32;
                                self.insns[branch_idx] = Insn::BranchIfFalse(cmp_reg, next);
                                peak_reg = peak_reg.max(self.next_reg);
                                self.next_reg = arm_reg_start;
                            } else {
                                return false;
                            }
                        }
                    }
                    // Default case
                    if let Some(def_stmt) = default_item {
                        if !self.compile_stmt(def_stmt) {
                            return false;
                        }
                        peak_reg = peak_reg.max(self.next_reg);
                    } else if qual == Some(QualKind::Priority) {
                        self.emit(Insn::QualViolation(Box::new(QualViolationData {
                            qual: QualKind::Priority,
                            is_case: true,
                            overlap: false,
                            span: stmt.span,
                        })));
                    }
                    self.next_reg = peak_reg;
                    let end = self.insns.len() as u32;
                    for idx in end_jumps {
                        self.insns[idx] = Insn::Jump(end);
                    }
                    true
                } else {
                    false
                }
            }
            // §9.3.2: a fork's children are CONCURRENT PROCESSES. Compiling
            // a ParBlock like a SeqBlock ran them sequentially INLINE — for
            // `fork ... join_none` with a delaying child that meant the edge
            // block itself executed the child's infinite `#1` loop on its own
            // stack: the design froze (no other always block could ever fire
            // again, so even $finish became unreachable) and the run had to
            // be SIGKILLed. Always leave fork/join to the AST interpreter's
            // ParBlock arm, which spawns real child processes.
            StatementKind::ParBlock { .. } => {
                self.bail("Stmt_ParBlock");
                self.emit_fallback(stmt)
            }
            StatementKind::SeqBlock { name, stmts } => {
                // §7.2: unpacked-struct locals of a process block become one
                // register local per member (`struct_block_locals`); the
                // rewritten block is compiled in place of this one.
                if !self.method_mode
                    && self.inlining_stack.is_empty()
                    && let Some((split, leaves)) = self.split_struct_block_locals(stmts)
                {
                    let saved = self.struct_local_leaves.clone();
                    self.struct_local_leaves.extend(leaves);
                    let block = Statement::new(
                        StatementKind::SeqBlock {
                            name: name.clone(),
                            stmts: split.into(),
                        },
                        stmt.span,
                    );
                    let ok = self.compile_stmt(&block);
                    self.struct_local_leaves = saved;
                    return ok;
                }
                // §6.21: a static local of a process block keeps its value
                // between activations. The block works on it in a register
                // seeded from the variable's cell after its declaration and
                // written back where the block ends (`static_cells_fit`);
                // any other shape stays with the interpreter.
                let carried: Vec<String> = if !self.method_mode && self.inlining_stack.is_empty() {
                    // §7.2: a split struct local's `r = f(...)` writes each
                    // of its member locals whole (`struct_block_locals`).
                    let judged_owned;
                    let judged: &[Statement] = if self.struct_local_leaves.is_empty() {
                        stmts
                    } else {
                        judged_owned = crate::compiler::struct_block_locals::judged_for_carry(
                            stmts,
                            &self.struct_local_leaves,
                        );
                        &judged_owned
                    };
                    let decls = Self::carried_static_decls(judged, Some(self));
                    if !decls.is_empty() && !self.static_cells_fit(judged, name.as_ref(), &decls) {
                        self.bail("static_block_local");
                        return false;
                    }
                    decls.iter().map(|d| d.name.name.clone()).collect()
                } else {
                    Vec::new()
                };
                let saved_written_first = self.decl_written_first.clone();
                if !self.method_mode && self.inlining_stack.is_empty() {
                    let judged = crate::compiler::struct_block_locals::judged_for_carry(
                        stmts,
                        &self.struct_local_leaves,
                    );
                    let judged = self.outputs_as_writes(&judged);
                    for (i, s) in stmts.iter().enumerate() {
                        let StatementKind::VarDecl {
                            declarators,
                            data_type,
                            ..
                        } = &s.kind
                        else {
                            continue;
                        };
                        for d in declarators {
                            if d.init.is_none()
                                && d.dimensions.is_empty()
                                && !carried.contains(&d.name.name)
                                && !Self::static_local_carries(
                                    &d.name.name,
                                    Some(data_type),
                                    &judged[i + 1..],
                                )
                            {
                                self.decl_written_first.insert(d.name.name.clone());
                            } else {
                                self.decl_written_first.remove(&d.name.name);
                            }
                        }
                    }
                }
                let mut cells: Vec<(String, RegId)> = Vec::new();
                let saved_locals = self.local_var_regs.clone();
                let saved_decl_locals = self.decl_local_regs.clone();
                let saved_frame_arrays = self.frame_array_vars.clone();
                // A block's declarations re-type their names only inside it.
                let saved_reals = self.local_var_is_real.clone();
                let saved_strings = self.local_var_is_string.clone();
                let m_depth = self.m_labels.len();
                let prev_block_patches = if let Some(n) = name {
                    self.m_labels.push(n.clone());
                    self.named_block_patches.insert(n.name.clone(), Vec::new())
                } else {
                    None
                };
                // §9.3.1: a labelled block whose sole real statement is an
                // assertion lends it its name — the compiler-side mirror of
                // the interpreter's `assert_wrap_label`, so a lowered
                // assertion reports the same site label (§16.5). A coverage
                // marker is not a real statement of the block.
                if let Some(n) = name {
                    let mut real = stmts.iter().filter(|s| !Self::is_cov_marker_stmt(s));
                    let lends = matches!(real.next(), Some(s) if matches!(s.kind, StatementKind::Assertion(_)))
                        && real.next().is_none();
                    if lends {
                        self.assert_wrap_label = Some(n.name.clone());
                    }
                }
                let mut ok = true;
                let block_start = self.insns.len();
                for s in stmts {
                    if !self.compile_stmt(s) {
                        ok = false;
                        break;
                    }
                    if let StatementKind::VarDecl {
                        declarators,
                        data_type,
                        ..
                    } = &s.kind
                        && !carried.is_empty()
                    {
                        for d in declarators
                            .iter()
                            .filter(|d| carried.contains(&d.name.name))
                        {
                            match self.static_cell_reg(&d.name.name, data_type) {
                                Some((reg, default)) => {
                                    // §6.21: a constant initializer seeds only a missing cell.
                                    let mut default = default;
                                    if let Some(init) = &d.init {
                                        let ExprKind::Number(num) = &init.kind else {
                                            return false;
                                        };
                                        let Some(value) = self.eval_number_static(num) else {
                                            return false;
                                        };
                                        if value.width != default.width
                                            || value.is_real
                                            || value.has_xz()
                                        {
                                            return false;
                                        }
                                        let signed = default.is_signed;
                                        default = value;
                                        default.is_signed = signed;
                                    }
                                    self.emit(Insn::LoadStaticLocal(
                                        reg,
                                        Box::new((d.name.name.as_str().into(), default)),
                                    ));
                                    cells.push((d.name.name.clone(), reg));
                                }
                                None => {
                                    self.bail("static_block_local");
                                    ok = false;
                                }
                            }
                        }
                        if !ok {
                            break;
                        }
                    }
                }
                // A `disable` of this block jumps to the write-backs.
                if let Some(n) = name {
                    if let Some(patches) = self.named_block_patches.remove(&n.name) {
                        let end = self.insns.len() as u32;
                        for idx in patches {
                            self.insns[idx] = Insn::Jump(end);
                        }
                    }
                    if let Some(prev) = prev_block_patches {
                        self.named_block_patches.insert(n.name.clone(), prev);
                    }
                }
                if ok {
                    for (nm, reg) in &cells {
                        self.emit(Insn::StoreStaticLocal(StoreStaticLocalData::boxed(
                            nm.as_str().into(),
                            *reg,
                        )));
                    }
                }
                if ok
                    && self.method_mode
                    && stmts.iter().any(|s| self.register_constructor(s))
                    && self.insns[block_start..].iter().any(|insn| {
                        matches!(insn, Insn::StmtFallback(..) | Insn::EvalExprFallback(..))
                    })
                {
                    self.bail("VarDecl_shadows_signal");
                    ok = false;
                }
                self.m_labels.truncate(m_depth);
                self.local_var_regs = saved_locals;
                self.decl_local_regs = saved_decl_locals;
                self.frame_array_vars = saved_frame_arrays;
                self.local_var_is_real = saved_reals;
                self.decl_written_first = saved_written_first;
                self.local_var_is_string = saved_strings;
                ok
            }
            // Bail out on anything else (timing controls, loops, system tasks, etc.)
            StatementKind::Expr(e)
                if matches!(&e.kind, ExprKind::SystemCall(__z)
                    if matches!(&**__z, SystemCallData { name, .. }
                        if name == crate::compiler::simulator::COV_HIT_TASK)) =>
            {
                let ExprKind::SystemCall(bx_system_call) = &e.kind else {
                    return false;
                };let args = &bx_system_call.args;
                match args
                    .first()
                    .and_then(crate::compiler::simulator::cov_marker_id)
                {
                    Some(c) => {
                        self.emit(Insn::CovHit(c));
                        true
                    }
                    None => false,
                }
            }
            StatementKind::Expr(e) => {
                // §6.24.1: `void'(expr)` lowers to `Paren(expr)` (the cast is
                // a pure discard). The old `Paren(_) => no-op` arm below then
                // swallowed the whole statement, so `void'(q.pop_front())`
                // inside a compiled always block never popped — while the
                // bare `q.pop_front();` form fell through to the AST fallback
                // and worked, which is exactly how the difference hid. Peel
                // the wrappers so the inner expression's own arm decides.
                // §6.24.2: a discarded function result still uses the silent
                // function form of $cast, unlike the bare task statement.
                let discarded = matches!(e.kind, ExprKind::Paren(_));
                let mut e = e;
                while let ExprKind::Paren(inner) = &e.kind {
                    e = inner;
                }
                // §21.3.3: format into a temporary before assigning the string.
                if self.method_mode
                    && let ExprKind::SystemCall(call) = &e.kind
                    && (call.name == "$sformat"
                        || (call.name == "$swrite" && call.args.len() == 2))
                    && call.args.len() >= 2
                    && self.expr_is_string_static(&call.args[0])
                    && matches!(call.args[1].kind, ExprKind::StringLiteral(_))
                {
                    let mut fmt = call.clone();
                    fmt.name = "$sformatf".into();
                    let lvalue = fmt.args.remove(0);
                    let rvalue = Expression::new(ExprKind::SystemCall(fmt), e.span);
                    return self.compile_stmt_strict(&Statement::new(
                        StatementKind::BlockingAssign { lvalue, rvalue },
                        e.span,
                    ));
                }
                if self.method_mode
                    && let ExprKind::Call(c) = &e.kind
                    && let [arg] = c.args.as_slice()
                    && let Some((recv, "push_back")) = Self::coll_call_receiver(&c.func)
                    && self.compile_struct_push(&recv, arg)
                {
                    return true;
                }
                match &e.kind {
                    // Bare identifier as statement: side-effect-free read, compile as no-op
                    // — BUT only if it actually resolves to a signal. A bare ident that
                    // doesn't resolve is typically a task-enable (`task_name;`) whose
                    // dispatch must happen in the AST interpreter's `exec_expr_stmt`.
                    ExprKind::Ident(hier) if hier.path.len() == 1 => {
                        if self.lookup_signal_id(hier).is_some() {
                            return true;
                        }
                        let name = hier.path[0].name.name.clone();
                        if self.try_inline_task(&name) {
                            return true;
                        }
                        self.bail("Expr_TaskEnable");
                        return self.emit_fallback(stmt);
                    }
                    ExprKind::Ident(hier) if hier.path.len() > 1 => {
                        let mname = hier.path.last().unwrap().name.name.as_str();
                        if matches!(
                            mname,
                            "delete"
                                | "sort"
                                | "rsort"
                                | "reverse"
                                | "unique"
                                | "unique_index"
                                | "pop_front"
                                | "pop_back"
                        ) {
                            return self
                                .emit_fallback(&Statement::new(stmt.kind.clone(), stmt.span));
                        }
                        if self.lookup_signal_id(hier).is_some() {
                            return true;
                        }
                        let leaf = hier.path.last().unwrap().name.name.clone();
                        if self.try_inline_task(&leaf) {
                            return true;
                        }
                        self.bail("Expr_TaskEnable");
                        return self.emit_fallback(stmt);
                    }
                    // A literal as a statement is genuinely side-effect-free.
                    // (`Paren` can no longer appear here — peeled above.)
                    ExprKind::Number(_) => {
                        return true;
                    }
                    // Pre/post increment/decrement have side effects — compile them
                    ExprKind::Unary {
                        op: UnaryOp::PreIncr,
                        operand,
                    }
                    | ExprKind::Unary {
                        op: UnaryOp::PostIncr,
                        operand,
                    } => {
                        // §6.21, §13.4: inside an inlined body a local of the
                        // callee shadows a module signal of the same name; it
                        // compiles through the assignment lowering below.
                        if !self.operand_is_inlined_local(operand)
                            && let Some(sig_id) = self.expr_to_signal_id(operand)
                        {
                            let r = self.alloc_reg();
                            self.emit(Insn::LoadSignal(r, as_sig_id(sig_id)));
                            let one = self.alloc_reg();
                            let w = self.signal_widths[sig_id];
                            self.emit(Insn::LoadConst(one, Box::new(Value::from_u64(1, w))));
                            let result = self.alloc_reg();
                            self.emit(Insn::Add(result, r, one));
                            self.emit(Insn::Resize(result, w));
                            self.emit(Insn::BlockingAssign(as_sig_id(sig_id), result, w));
                            return true;
                        }
                        // class-perf P2: statement-position ++ on a register-
                        // backed method target (class member via any handle
                        // chain, block local, formal) — read, +1, store
                        // through the ordinary assignment machinery. The
                        // POST forms discard the value in statement
                        // position, so one lowering serves all four ops.
                        if self.method_mode {
                            // Width 0 = a self-determined member/static store
                            // (the heap truncates at the declared width —
                            // `++cnt` on a 4-bit member wraps exactly like
                            // `cnt = cnt + 1`, verified against the AST
                            // interpreter); Resize only for width>0 targets.
                            let width = self.infer_lhs_width(operand);
                            let start = self.insns.len();
                            let start_reg = self.next_reg;
                            let lowered = (|| {
                                let r = self.compile_expr(operand, width)?;
                                let one = self.alloc_reg();
                                self.emit(Insn::LoadConst(
                                    one,
                                    Box::new(Value::from_u64(
                                        1,
                                        if width > 0 { width } else { 32 },
                                    )),
                                ));
                                let result = self.alloc_reg();
                                self.emit(Insn::Add(result, r, one));
                                if width > 0 {
                                    self.emit(Insn::Resize(result, width));
                                }
                                self.compile_blocking_target(operand, result, width)
                                    .then_some(())
                            })();
                            if lowered == Some(()) {
                                return true;
                            }
                            self.truncate_insns(start);
                            self.next_reg = start_reg;
                        }
                        if self.compile_incdec_as_assign(operand, BinaryOp::Add, stmt.span) {
                            return true;
                        }
                        self.bail("Expr_PreIncr");
                        return self.emit_fallback(stmt);
                    }
                    ExprKind::Unary {
                        op: UnaryOp::PreDecr,
                        operand,
                    }
                    | ExprKind::Unary {
                        op: UnaryOp::PostDecr,
                        operand,
                    } => {
                        // §6.21, §13.4: inside an inlined body a local of the
                        // callee shadows a module signal of the same name; it
                        // compiles through the assignment lowering below.
                        if !self.operand_is_inlined_local(operand)
                            && let Some(sig_id) = self.expr_to_signal_id(operand)
                        {
                            let r = self.alloc_reg();
                            self.emit(Insn::LoadSignal(r, as_sig_id(sig_id)));
                            let one = self.alloc_reg();
                            let w = self.signal_widths[sig_id];
                            self.emit(Insn::LoadConst(one, Box::new(Value::from_u64(1, w))));
                            let result = self.alloc_reg();
                            self.emit(Insn::Sub(result, r, one));
                            self.emit(Insn::Resize(result, w));
                            self.emit(Insn::BlockingAssign(as_sig_id(sig_id), result, w));
                            return true;
                        }
                        // class-perf P2: the -- mirror of the ++ lowering above
                        // (statement position, register-backed targets).
                        if self.method_mode {
                            // Width 0 = a self-determined member/static store
                            // (the heap truncates at the declared width —
                            // `++cnt` on a 4-bit member wraps exactly like
                            // `cnt = cnt + 1`, verified against the AST
                            // interpreter); Resize only for width>0 targets.
                            let width = self.infer_lhs_width(operand);
                            let start = self.insns.len();
                            let start_reg = self.next_reg;
                            let lowered = (|| {
                                let r = self.compile_expr(operand, width)?;
                                let one = self.alloc_reg();
                                self.emit(Insn::LoadConst(
                                    one,
                                    Box::new(Value::from_u64(
                                        1,
                                        if width > 0 { width } else { 32 },
                                    )),
                                ));
                                let result = self.alloc_reg();
                                self.emit(Insn::Sub(result, r, one));
                                if width > 0 {
                                    self.emit(Insn::Resize(result, width));
                                }
                                self.compile_blocking_target(operand, result, width)
                                    .then_some(())
                            })();
                            if lowered == Some(()) {
                                return true;
                            }
                            self.truncate_insns(start);
                            self.next_reg = start_reg;
                        }
                        if self.compile_incdec_as_assign(operand, BinaryOp::Sub, stmt.span) {
                            return true;
                        }
                        self.bail("Expr_PreDecr");
                        return self.emit_fallback(stmt);
                    }
                    // Call-as-statement: a task enable with arguments, or a
                    // void function. Tasks first (they are not in the function
                    // table); a void function call compiles through the
                    // ordinary expression path below, discarding its (empty)
                    // result register.
                    ExprKind::Call(bx_call2) => {let (func, args) = (&bx_call2.func, &bx_call2.args);
                        // §6.16.4/§6.16.10 in-place string mutators as
                        // statements: compute the modified text natively,
                        // store it back to the receiver.
                        if let Some((recv, method)) = self.string_method_shape(func, e.span) {
                            let kind = match (method, args.len()) {
                                ("putc", 2) => Some(StrOpKind::PutC),
                                ("itoa", 1) => Some(StrOpKind::IToA),
                                ("hextoa", 1) => Some(StrOpKind::HexToA),
                                ("octtoa", 1) => Some(StrOpKind::OctToA),
                                ("bintoa", 1) => Some(StrOpKind::BinToA),
                                _ => None,
                            };
                            if let Some(kind) = kind {
                                let start = self.insns.len();
                                let start_reg = self.next_reg;
                                let mut regs: Vec<RegId> = Vec::new();
                                let mut ok = true;
                                // PutC reads the current text; the *toa
                                // family overwrites it wholesale.
                                if kind == StrOpKind::PutC {
                                    match self.compile_expr(&recv, 0) {
                                        Some(r) => regs.push(r),
                                        None => ok = false,
                                    }
                                }
                                if ok {
                                    for a in args {
                                        match self.compile_expr(a, 0) {
                                            Some(r) => regs.push(r),
                                            None => {
                                                ok = false;
                                                break;
                                            }
                                        }
                                    }
                                }
                                if ok {
                                    let dst = self.alloc_reg();
                                    self.emit(Insn::StrOp(StrOpData::boxed(dst, kind, Box::new(regs))));
                                    if self.compile_blocking_target(&recv, dst, 0) {
                                        return true;
                                    }
                                }
                                self.truncate_insns(start);
                                self.next_reg = start_reg;
                                // fall through to the task/AST paths
                            }
                        }
                        if let ExprKind::Ident(h) = &func.kind {
                            let raw = Self::hier_raw_name(h);
                            // Step 9e: a bare name that is a CLASS method of
                            // the enclosing chain must not inline a
                            // same-named module task — class scope shadows
                            // module scope. Fall through to the expression
                            // path's CallMethod lowering.
                            let this_bounded = self.method_mode
                                && h.path.len() == 1
                                && h.path[0].selects.is_empty()
                                && self.class_method_names.contains(raw.as_str());
                            // §26.3: `P::t(...)` arrives as `Ident([P, t])`. It
                            // never names the calling module's own `t`.
                            let packaged = self.package_task_name(h);
                            let key = packaged.as_deref().unwrap_or(&raw);
                            if !this_bounded
                                && self.try_inline_task_args(key, args, Some(&raw))
                            {
                                return true;
                            }
                            if let Some(leaf) = raw.rsplit('.').next() {
                                if !this_bounded
                                    && packaged.is_none()
                                    && leaf != raw
                                    && self.try_inline_task_args(leaf, args, Some(&raw))
                                {
                                    return true;
                                }
                            }
                        }
                        let start = self.insns.len();
                        let start_reg = self.next_reg;
                        if self.compile_expr(e, 0).is_some() {
                            return true;
                        }
                        // A call can be emitted before its write-back
                        // declines; the fallback below runs it again.
                        self.truncate_insns(start);
                        self.next_reg = start_reg;
                        self.bail("Expr_Call_stmt");
                        return self.emit_fallback(stmt);
                    }
                    // §21.3: no descriptor flushes all open channels.
                    ExprKind::SystemCall(call) if self.method_mode && call.name == "$fflush" && call.args.len() <= 1 => {
                        let fd = if let Some(arg) = call.args.first() {
                            let Some(reg) = self.compile_expr(arg, 0) else { return false; };
                            Some(reg)
                        } else {
                            None
                        };
                        self.emit(Insn::FlushChannels(fd));
                        return true;
                    }
                    // class-perf Step 9c: `$cast(dest, src);` in statement
                    // position — the §8.16 task form (failure prints a
                    // runtime error, unlike the silent function form). Same
                    // insn as the expression form, `stmt_form` set.
                    ExprKind::SystemCall(bx_system_call1) if bx_system_call1.name == "$cast" && self.method_mode => {let (_name, args) = (&bx_system_call1.name, &bx_system_call1.args);
                        if self.compile_cast_call(args, 0, !discarded).is_some() {
                            return true;
                        }
                        self.bail("Expr_cast_stmt");
                        return self.emit_fallback(stmt);
                    }
                    _ => {}
                }
                // Void diagnostic system tasks ($display family, $finish,
                // $stop): they never produce a value, so route them through
                // the AST-fallback insn — the runtime interpreter prints
                // byte-identical output. Method bodies only (their
                // allow_ast_fallback is off, deliberately not consulted here:
                // these are leaf statements with no control-flow effect);
                // module code keeps `emit_fallback` below.
                if self.method_mode
                    && let ExprKind::SystemCall(bx_system_call2) = &e.kind
                    && matches!(
                        bx_system_call2.name.as_str(),
                        "$display" | "$write" | "$strobe" | "$monitor" | "$finish" | "$stop"
                    )
                {
                    if self.compile_console_write(&bx_system_call2.name, &bx_system_call2.args) {
                        return true;
                    }
                    let locals = if self.fb_live() {
                        match self.fb_stmt_locals(stmt) {
                            Ok(l) => l,
                            Err(why) => {
                                self.bail(why);
                                return false;
                            }
                        }
                    } else {
                        FbLocals::default()
                    };
                    self.push_stmt_fallback(stmt, "Expr_syscall_void", locals);
                    return true;
                }
                // §21.3.1: a process's `$fwrite`/`$fdisplay` with a literal
                // template the native filler covers.
                if self.allow_waits
                    && let ExprKind::SystemCall(c) = &e.kind
                    && self.compile_format_write(&c.name, &c.args)
                {
                    return true;
                }
                let n: &'static str = match &e.kind {
                    ExprKind::SystemCall(bx_system_call3) => { let name = &bx_system_call3.name; match name.as_str() {
                        "$display" => "Expr_display",
                        "$write" => "Expr_write",
                        "$strobe" => "Expr_strobe",
                        "$monitor" => "Expr_monitor",
                        "$finish" => "Expr_finish",
                        "$stop" => "Expr_stop",
                        _ => "Expr_syscall_other",
                    } },
                    ExprKind::Call(_bx_call3) => { "Expr_Call" },
                    ExprKind::Binary { .. } => "Expr_Binary",
                    ExprKind::Concatenation(_) => "Expr_Concat",
                    ExprKind::Replication(_bx_replication) => { "Expr_Replication" },
                    ExprKind::MemberAccess(_bx_member_access1) => { "Expr_MemberAccess" },
                    ExprKind::AssignmentPattern(_) => "Expr_AsgnPat",
                    ExprKind::TypedPattern { .. } => "Expr_TypedPat",
                    ExprKind::Index { .. } => "Expr_Index",
                    ExprKind::RangeSelect(_bx_range_select1) => { "Expr_RangeSelect" },
                    ExprKind::Conditional { .. } => "Expr_Conditional",
                    _ => "Expr_other",
                };
                self.bail(n);
                self.emit_fallback(stmt)
            }
            StatementKind::For {
                init,
                condition,
                step,
                body,
            } => {
                if self.method_mode
                    && init.iter().any(|i| {
                        matches!(i,
                    ForInit::VarDecl { data_type, .. } if self.class_alias_dynamic_width(data_type))
                    })
                {
                    self.bail("class_alias_runtime_width");
                    return false;
                }
                if self.try_reduce_loop(init, condition.as_ref(), step, body) {
                    return true;
                }
                let (vector_plans, vectorized_body) =
                    match self.full_range_nba_copy_plan(init, condition.as_ref(), step, body) {
                        Some((plans, pruned)) => (plans, Some(pruned)),
                        None => (Vec::new(), None),
                    };
                let body_to_compile = vectorized_body.as_ref().unwrap_or(body);
                // LRM §12.7 — `break`/`continue` are now compiled to direct
                // jumps; we push fresh patch lists on entry and apply them
                // once we know the step-start and loop-end addresses.
                self.loop_break_patches.push(Vec::new());
                self.loop_continue_patches.push(Vec::new());
                // Save outer for-loop overrides so nested loops don't leak.
                let saved_for_vars = std::mem::take(&mut self.for_loop_var_ids);
                let saved_locals = self.local_var_regs.clone();
                let mut reg_vars_registered: u32 = 0;
                // Inherit the outer overrides too — a nested loop's body
                // can still reference the outer counter.
                self.for_loop_var_ids = saved_for_vars.clone();
                for fi in init {
                    match fi {
                        ForInit::Assign { lvalue, rvalue } => {
                            if self.is_event_expr(lvalue) {
                    self.bail("event_assign");
                    return self.emit_fallback(stmt);
                }
                            let width = self.store_width(lvalue, rvalue);
                            let val_reg = match self.compile_expr(rvalue, width) {
                                Some(r) => r,
                                None => {
                                    self.bail("For_init_rvalue");
                                    return false;
                                }
                            };
                            let lhs_is_str = self.lvalue_is_string_target_static(lvalue);
                            let store_reg = if lhs_is_str {
                                if !self.expr_has_string_type_static(rvalue) {
                                    let tr = self.alloc_reg();
                                    self.emit(Insn::StrOp(StrOpData::boxed(
                                        tr,
                                        StrOpKind::ToStr,
                                        Box::new(vec![val_reg]),
                                    )));
                                    tr
                                } else {
                                    val_reg
                                }
                            } else {
                                if width > 0 && !self.expr_is_string_static(rvalue) {
                                    self.emit(Insn::Resize(val_reg, width));
                                }
                                val_reg
                            };
                            if !self.compile_blocking_target(lvalue, store_reg, width) {
                                self.bail("For_init_target");
                                return false;
                            }
                            self.members_as_int.set(false);
                            // Capture init's lvalue signal_id keyed by leaf
                            // name. The for-loop's step / body expressions
                            // often re-parse bare-ident references that the
                            // elaborator did not scope-qualify (only init's
                            // lvalue gets qualified through an elaboration
                            // path). Without this, a bare `i` in step
                            // `i = i+1` collides with an unrelated top-level
                            // signal of the same name and resolves to the
                            // wrong signal_id. On c910 the always-block
                            // counter was clobbering the testbench's
                            // top-level `integer i` (signal_id 9), and the
                            // actual counter never advanced — the loop ran
                            // forever (10M+ insns per call, hung the sim
                            // in iter 1 of the event loop).
                            // Capture init's resolved signal_id keyed by the
                            // *leaf* of the lvalue's hier path. The
                            // elaborator may have rewritten init's lvalue
                            // from bare `i` to a multi-segment `module.i`
                            // form (which is why init resolves correctly
                            // to the module-local id), while leaving the
                            // for-step's bare `i` untouched. Capturing by
                            // leaf bridges that asymmetry: bare `i` in step
                            // gets re-routed to init's resolved id.
                            if let ExprKind::Ident(hier) = &lvalue.kind {
                                let leaf = if hier.path.len() == 1
                                    && hier.path[0].name.name.contains('.')
                                {
                                    // Parser flattened a hier path into one segment with dots.
                                    hier.path[0]
                                        .name
                                        .name
                                        .rsplit('.')
                                        .next()
                                        .unwrap_or("")
                                        .to_string()
                                } else {
                                    hier.path
                                        .last()
                                        .map(|s| s.name.name.clone())
                                        .unwrap_or_default()
                                };
                                if !leaf.is_empty() && !leaf.contains('.') {
                                    if let Some(id) = self.lookup_signal_id(hier) {
                                        self.for_loop_var_ids.insert(leaf, id);
                                    }
                                }
                            }
                        }
                        // NOTE the ORDER: the register-backed path (below)
                        // keeps every loop the specialized fast paths
                        // (vectorized packed-copy, fused array NBA) know how
                        // to handle; the unroller is the CATCH-ALL for bodies
                        // they cannot compile at all — task/function calls,
                        // register-bank locals, const-index folding.
                        //
                        // Process-FSM mode (`allow_waits`) adds a third shape:
                        // a body that suspends on `#` delays ONLY (§9.4.2).
                        // The generic body compile below lowers each `#d` to
                        // a WaitDelayReg and the loop variable's register
                        // lives in the process frame across the suspension,
                        // so `for (int i = 0; i < n; i++) begin stimulus;
                        // #2; end` — the canonical testbench stimulus loop,
                        // and the body of the `run()` task a clocked initial
                        // block calls — compiles instead of keeping the whole
                        // process on the AST interpreter (issue #1920: that
                        // path paid per-write name resolution for every
                        // stimulus assignment). A body that suspends on
                        // anything else (`@`, `wait`) keeps the two gates
                        // above and the AST path: the interpreter's
                        // vectorized collapses fire there, and an `@` on an
                        // array element in a compiled loop diverges
                        // (§9.4.2).
                        //
                        // A body that is simple but for constant part-select
                        // stores into signals (§11.5.1) unrolls when it can:
                        // the unroller keeps the selects constant and lets
                        // one statement fall back. The register-backed loop
                        // is for more trips than it takes.
                        ForInit::VarDecl {
                            name,
                            init,
                            data_type,
                        } if !self.for_body_is_simple(body)
                            && self.for_body_is_simple_with(body, false, true)
                            && self
                                .try_unroll_for(name, data_type, init, condition, step, body) =>
                        {
                            self.loop_break_patches.pop();
                            self.loop_continue_patches.pop();
                            self.for_loop_var_ids = saved_for_vars;
                            self.local_var_regs = saved_locals;
                            return true;
                        }
                        ForInit::VarDecl {
                            data_type,
                            name,
                            init,
                        } if (self.for_body_is_simple(body)
                            || (!self.method_mode
                                && self.for_body_is_simple_with(body, false, true))
                            || (self.fold_const_i64(init).is_none()
                                && self.for_body_is_simple_with(
                                    body,
                                    true,
                                    !self.method_mode,
                                ))
                            || (self.allow_waits
                                && Self::stmt_holds_wait(body)
                                && !Self::stmt_suspends_beyond_delay(body)))
                            && !self.stmt_touches_reg_bank(body)
                            // §6.21: an enclosing unrolled loop's constant
                            // of this name is read before the register, so
                            // the condition would never change. That loop
                            // then takes the register-backed path itself.
                            && !self.local_const_vars.contains_key(&name.name) =>
                        {
                            // §12.7.1: `for (int i = ...)` — the loop var
                            // lives in a VM REGISTER (it has no signal).
                            // Body/step reads resolve through local_var_regs,
                            // which compile_expr consults BEFORE the signal
                            // tables, so a same-named outer signal can never
                            // capture. Array indexing through the register is
                            // safe: the register path (Nba/BlockingAssignArray)
                            // takes a RegId, and the SigId-fusion peepholes
                            // pattern-match LoadSignal, which a register-backed
                            // index never emits. This bail was 83% of a
                            // customer run's wall time (For_init_vardecl,
                            // 204µs per AST execution of a lane-copy loop).
                            let w = self.decl_width(data_type);
                            let slot = self.alloc_reg();
                            let Some(v) = self.compile_expr(init, w) else {
                                self.for_loop_var_ids = saved_for_vars;
                                self.local_var_regs = saved_locals;
                                self.bail("For_init_vardecl_rvalue");
                                return false;
                            };
                            self.emit(Insn::Move(slot, v));
                            // §6.12.1: an integral loop variable rounds a
                            // real initial value.
                            if !self.decl_is_real(data_type, None) {
                                self.emit_real_to_int_fit(slot, init, w);
                            }
                            if w > 0 {
                                self.emit(Insn::Resize(slot, w));
                            }
                            // §6.11: int/byte/shortint/longint/integer are
                            // SIGNED by default — the init literal may not be
                            // (`for (int i = 4'hF; ...)`), and an unsigned
                            // slot makes `i >= 0` never terminate / negative
                            // comparisons go unsigned.
                            let decl_signed = crate::compiler::elaborate::is_type_signed(
                                self.resolved_decl_type(data_type, None),
                            );
                            if decl_signed {
                                self.emit(Insn::SetSigned(slot));
                            } else {
                                self.emit(Insn::ClearSigned(slot));
                            }
                            if let Some(k) = self.local_kind_of(data_type, None) {
                                self.local_kinds.insert(slot, k);
                                self.drop_xz_new_two_state_local(slot);
                            }
                            self.local_var_regs.insert(name.name.clone(), (slot, w));
                            self.reg_var_loop_depth += 1;
                            reg_vars_registered += 1;
                        }
                        // Catch-all: bodies the specialized paths above
                        // decline (task/function calls, register-bank locals,
                        // const-index folding) unroll with a const-bound loop
                        // variable.
                        #[allow(unreachable_patterns)]
                        ForInit::VarDecl {
                            name,
                            init,
                            data_type,
                        } if self.try_unroll_for(name, data_type, init, condition, step, body) => {
                            // §12.8: an unrolled loop holds no jump of its own,
                            // so its patch lists are empty; left pushed, the
                            // enclosing loop pops them in place of its own.
                            self.loop_break_patches.pop();
                            self.loop_continue_patches.pop();
                            self.for_loop_var_ids = saved_for_vars;
                            self.local_var_regs = saved_locals;
                            return true;
                        }
                        #[allow(unreachable_patterns)]
                        ForInit::VarDecl {
                            data_type,
                            name,
                            init,
                        } if (self.method_mode || !self.inlining_stack.is_empty())
                            && !self.local_const_vars.contains_key(&name.name) =>
                        {
                            // General loop-scoped declaration in a method
                            // or inlined subroutine: bind the induction variable to a plain
                            // register (no reg-bank fast path, no unrolling)
                            // and let the ordinary loop skeleton below drive
                            // it. Module-process loops keep the AST path —
                            // exec_statement's vectorized collapses (packed
                            // fill / copy, fused array NBA) fire there and a
                            // compiled loop would bypass them.
                            let w = self.decl_width(data_type);
                            let slot = self.alloc_reg();
                            let Some(v) = self.compile_expr(init, w) else {
                                self.for_loop_var_ids = saved_for_vars;
                                self.local_var_regs = saved_locals;
                                self.bail("For_init_vardecl_rvalue");
                                return false;
                            };
                            self.emit(Insn::Move(slot, v));
                            // §6.12.1: an integral loop variable rounds a
                            // real initial value.
                            if !self.decl_is_real(data_type, None) {
                                self.emit_real_to_int_fit(slot, init, w);
                            }
                            if w > 0 {
                                self.emit(Insn::Resize(slot, w));
                            }
                            let decl_signed = crate::compiler::elaborate::is_type_signed(
                                self.resolved_decl_type(data_type, None),
                            );
                            if decl_signed {
                                self.emit(Insn::SetSigned(slot));
                            } else {
                                self.emit(Insn::ClearSigned(slot));
                            }
                            if let Some(k) = self.local_kind_of(data_type, None) {
                                self.local_kinds.insert(slot, k);
                                self.drop_xz_new_two_state_local(slot);
                            }
                            self.local_var_regs.insert(name.name.clone(), (slot, w));
                        }
                        #[allow(unreachable_patterns)]
                        ForInit::VarDecl { .. } => {
                            self.for_loop_var_ids = saved_for_vars;
                            self.local_var_regs = saved_locals;
                            self.bail("For_init_vardecl");
                            return false;
                        }
                    }
                }
                // The plan proves this canonical loop executes its complete
                // packed range. Queue each identity copy once at the point
                // where its first iteration would sample the source.
                for &(dst, src, width) in &vector_plans {
                    let r = self.alloc_reg();
                    self.emit(Insn::LoadSignal(r, as_sig_id(src)));
                    self.emit(Insn::NbaAssign(as_sig_id(dst), r, width));
                }
                let loop_start = self.insns.len() as u32;
                let cond_branch_idx = if let Some(c) = condition {
                    let cond_reg = match self.compile_expr(c, 0) {
                        Some(r) => r,
                        None => {
                            self.bail("For_condition");
                            self.for_loop_var_ids = saved_for_vars;
                            self.local_var_regs = saved_locals;
                            self.reg_var_loop_depth -=
                                reg_vars_registered.min(self.reg_var_loop_depth);
                            return false;
                        }
                    };
                    let idx = self.insns.len();
                    self.emit(Insn::BranchIfFalse(cond_reg, 0));
                    Some(idx)
                } else {
                    None
                };
                let bounds = self.proven_loop_index(init, condition.as_ref(), step, body_to_compile);
                if let Some((reg, range)) = bounds {
                    self.loop_index_bounds.insert(reg, range);
                }
                let compiled = self.compile_stmt(body_to_compile);
                if let Some((reg, _)) = bounds {
                    self.loop_index_bounds.remove(&reg);
                }
                if !compiled {
                    // Bail path — pop patches so they don't leak.
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    self.for_loop_var_ids = saved_for_vars;
                    self.local_var_regs = saved_locals;
                    self.reg_var_loop_depth -= reg_vars_registered.min(self.reg_var_loop_depth);
                    return false;
                }
                let step_start = self.insns.len() as u32;
                // `continue` jumps to the step (or to loop_start if there is
                // no step) — patch now.
                let cont_targ = if step.is_empty() {
                    loop_start
                } else {
                    step_start
                };
                if let Some(patches) = self.loop_continue_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(cont_targ);
                    }
                }
                for s in step {
                    // For-loop step can be either the legacy `Binary{Assign,…}`
                    // shape or the newer `AssignExpr { lvalue, rvalue }` emitted
                    // by the parser for `i = i+1` / `i += 2` / etc. after
                    // xezim-core 8b9c88c (ibex parsing). Both collapse to a
                    // blocking assign.
                    // `i++` / `++i` / `i--` / `--i` on a REGISTER-backed block
                    // local: increment in place. (The signal-backed case is
                    // handled by the generic assign shapes below.)
                    if let ExprKind::Unary { op, operand } = &s.kind {
                        let delta: i64 = match op {
                            UnaryOp::PostIncr | UnaryOp::PreIncr => 1,
                            UnaryOp::PostDecr | UnaryOp::PreDecr => -1,
                            _ => 0,
                        };
                        if delta != 0 {
                            if let ExprKind::Ident(h) = &operand.kind {
                                if let Some((slot, dw)) = self.local_var_reg_of(h) {
                                    let one = self.alloc_reg();
                                    let w = if dw > 0 { dw } else { 32 };
                                    // SIGNED one: signed+signed stays signed
                                    // (an unsigned 1 silently stripped the
                                    // loop var's sign on the first step, so
                                    // `i >= -2` compared unsigned);
                                    // signed+unsigned still yields unsigned,
                                    // so unsigned loop vars are unaffected.
                                    let mut one_v = Value::from_u64(1, w);
                                    one_v.is_signed = true;
                                    self.emit(Insn::LoadConst(one, Box::new(one_v)));
                                    let dst = self.alloc_reg();
                                    self.emit(Insn::Move(dst, slot));
                                    if delta > 0 {
                                        self.emit(Insn::Add(dst, dst, one));
                                    } else {
                                        self.emit(Insn::Sub(dst, dst, one));
                                    }
                                    if w > 0 {
                                        self.emit(Insn::Resize(dst, w));
                                    }
                                    self.emit(Insn::Move(slot, dst));
                                    continue;
                                }
                                // SIGNAL-backed loop counter (`int i;` at
                                // module/block scope): load, ±1, store.
                                // Previously bailed the whole loop to the AST
                                // path ("For_step_other") — ~30µs per edge.
                                // §8.10: a class property of a signal's name
                                // is not that signal.
                                if let Some(id) = self.expr_to_signal_id(operand).filter(|_| {
                                    self.for_body_is_simple_with(body, false, !self.method_mode)
                                }) {
                                    let w =
                                        self.signal_widths.get(id).copied().unwrap_or(32).max(1);
                                    let cur = self.alloc_reg();
                                    self.emit(Insn::LoadSignal(cur, id as u32));
                                    let one = self.alloc_reg();
                                    let mut one_v = Value::from_u64(1, w);
                                    one_v.is_signed = true; // see register arm
                                    self.emit(Insn::LoadConst(one, Box::new(one_v)));
                                    if delta > 0 {
                                        self.emit(Insn::Add(cur, cur, one));
                                    } else {
                                        self.emit(Insn::Sub(cur, cur, one));
                                    }
                                    self.emit(Insn::Resize(cur, w));
                                    self.emit(Insn::BlockingAssign(id as u32, cur, w));
                                    continue;
                                }
                            }
                        }
                    }
                    let (lhs, rhs) = match &s.kind {
                        ExprKind::Binary {
                            op: BinaryOp::Assign,
                            left,
                            right,
                        } => (&**left, &**right),
                        ExprKind::AssignExpr { lvalue, rvalue } => (&**lvalue, &**rvalue),
                        _ => {
                            self.bail("For_step_other");
                            return false;
                        }
                    };
                    let width = self.store_width(lhs, rhs);
                    let val_reg = match self.compile_expr(rhs, width) {
                        Some(r) => r,
                        None => {
                            self.bail("For_step_rvalue");
                            return false;
                        }
                    };
                    let lhs_is_str = self.lvalue_is_string_target_static(lhs);
                    let store_reg = if lhs_is_str {
                        if !self.expr_has_string_type_static(rhs) {
                            let tr = self.alloc_reg();
                            self.emit(Insn::StrOp(StrOpData::boxed(
                                tr,
                                StrOpKind::ToStr,
                                Box::new(vec![val_reg]),
                            )));
                            tr
                        } else {
                            val_reg
                        }
                    } else {
                        if width > 0 && !self.expr_is_string_static(rhs) {
                            self.emit(Insn::Resize(val_reg, width));
                        }
                        val_reg
                    };
                    if !self.compile_blocking_target(lhs, store_reg, width) {
                        self.bail("For_step_target");
                        return false;
                    }
                    self.members_as_int.set(false);
                }
                self.emit(Insn::Jump(loop_start));
                let end = self.insns.len() as u32;
                if let Some(idx) = cond_branch_idx {
                    if let Insn::BranchIfFalse(reg, _) = self.insns[idx] {
                        self.insns[idx] = Insn::BranchIfFalse(reg, end);
                    }
                }
                // `break` jumps to the loop-exit address.
                if let Some(patches) = self.loop_break_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(end);
                    }
                }
                // Restore outer for-loop's override map and block locals.
                self.for_loop_var_ids = saved_for_vars;
                self.local_var_regs = saved_locals;
                self.reg_var_loop_depth -= reg_vars_registered.min(self.reg_var_loop_depth);
                if !vector_plans.is_empty() {
                    PACKED_LOOP_NBA_COPIES.fetch_add(
                        vector_plans.len() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                }
                true
            }
            StatementKind::Disable(target) => {
                // LRM §9.6.2: disable <named_block> terminates execution of that block.
                // If the block is an active enclosing named block in this compiled unit,
                // emit a forward Jump(0) and record the patch.
                let name = crate::ast::stmt::disable_name(target);
                // A path (`g1.blk`) may name another scope's block of the same
                // label: the interpreter resolves it (§9.6.2).
                if target.path.len() == 1 && self.named_block_patches.contains_key(name) {
                    // §16.14.6.2/§16.14.6.4: disabling the outermost
                    // named block of the procedure is a flush point
                    // for its pending procedural assertion queue,
                    // which only the interpreter's disable arm knows
                    // how to clear. Run it there first, then jump out
                    // of the block as compiled. A nested block flushes
                    // nothing and keeps the bare jump; a method or
                    // inlined body has no outermost procedure scope of
                    // its own here.
                    if !self.method_mode
                        && self.inlining_stack.is_empty()
                        && self
                            .m_labels
                            .first()
                            .is_some_and(|n| n.name == name)
                    {
                        self.bail("Disable");
                        if !self.emit_fallback(stmt) {
                            return false;
                        }
                    }
                    let idx = self.insns.len();
                    self.emit(Insn::Jump(0));
                    self.named_block_patches.get_mut(name).unwrap().push(idx);
                    true
                } else {
                    self.bail("Disable");
                    self.emit_fallback(stmt)
                }
            }
            StatementKind::Break => {
                // LRM §12.7 — exits innermost enclosing loop. Compiled as a
                // forward Jump(0) patched after the loop body+step finish.
                // Outside a loop in the compiled scope: bail so the AST path
                // can produce the right diagnostic.
                if self.loop_break_patches.last().is_some() {
                    let idx = self.insns.len();
                    self.emit(Insn::Jump(0));
                    self.loop_break_patches.last_mut().unwrap().push(idx);
                    true
                } else {
                    self.bail("Break_outside_loop");
                    self.emit_fallback(stmt)
                }
            }
            StatementKind::Continue => {
                // LRM §12.7 — restart innermost enclosing loop at its step.
                if self.loop_continue_patches.last().is_some() {
                    let idx = self.insns.len();
                    self.emit(Insn::Jump(0));
                    self.loop_continue_patches.last_mut().unwrap().push(idx);
                    true
                } else {
                    self.bail("Continue_outside_loop");
                    self.emit_fallback(stmt)
                }
            }
            StatementKind::While { condition, body } => {
                // §12.7.2: a while is a For with no init and no step. The
                // condition is re-evaluated at the loop head each iteration;
                // `continue` jumps back to the head, `break` to the end.
                // Compiling it (rather than bailing "Stmt_While") is what
                // lets a pure while-loop helper inline (issue #146) — the
                // purity arm alone would only have moved the bail here.
                self.loop_break_patches.push(Vec::new());
                self.loop_continue_patches.push(Vec::new());
                let top = self.insns.len() as u32;
                let Some(c) = self.compile_expr(condition, 0) else {
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    self.bail("While_cond");
                    return false;
                };
                let br = self.insns.len();
                self.emit(Insn::BranchIfFalse(c, 0));
                if !self.compile_stmt(body) {
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    return false;
                }
                self.emit(Insn::Jump(top));
                let end = self.insns.len() as u32;
                if let Insn::BranchIfFalse(reg, _) = self.insns[br] {
                    self.insns[br] = Insn::BranchIfFalse(reg, end);
                }
                if let Some(patches) = self.loop_continue_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(top);
                    }
                }
                if let Some(patches) = self.loop_break_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(end);
                    }
                }
                true
            }
            StatementKind::DoWhile { body, condition } => {
                // Body first, then the condition; `continue` re-tests the
                // condition (§12.7.4), `break` exits.
                self.loop_break_patches.push(Vec::new());
                self.loop_continue_patches.push(Vec::new());
                let top = self.insns.len() as u32;
                if !self.compile_stmt(body) {
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    return false;
                }
                let cond_at = self.insns.len() as u32;
                let Some(c) = self.compile_expr(condition, 0) else {
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    self.bail("DoWhile_cond");
                    return false;
                };
                // §12.7.5: loop back only while the condition is true. An
                // x condition is false (§12.4) and ends the loop, as in
                // `while`; `BranchUnlessZero` jumps on x, so the loop never
                // ended on one.
                let exit_br = self.insns.len();
                self.emit(Insn::BranchIfFalse(c, 0));
                self.emit(Insn::Jump(top));
                let end = self.insns.len() as u32;
                self.insns[exit_br] = Insn::BranchIfFalse(c, end);
                if let Some(patches) = self.loop_continue_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(cond_at);
                    }
                }
                if let Some(patches) = self.loop_break_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(end);
                    }
                }
                true
            }
            StatementKind::Repeat { count, body } => {
                // §12.7.5: repeat (count) body
                // Lowered as an internal countdown loop to 0.
                // §12.7.2: a real count rounds to an integer (ties away from
                // zero). compile_expr(count,32) would ceiling the real to an
                // int (10.4 -> 11), so let the interpreter's `repeat_count`
                // handle real counts — mirrors the Process-FSM path's
                // `bail("Repeat_real_count")` above.
                if self.expr_may_be_real(count) {
                    self.bail("Repeat_real_count");
                    return false;
                }
                let Some(cnt_reg) = self.compile_expr(count, 32) else {
                    self.bail("Repeat_count");
                    return false;
                };
                let iter_reg = self.alloc_reg();
                self.emit(Insn::Move(iter_reg, cnt_reg));
                let zero_reg = self.alloc_reg();
                self.emit(Insn::LoadConst(zero_reg, Box::new(Value::from_u64(0, 32))));
                let one_reg = self.alloc_reg();
                self.emit(Insn::LoadConst(one_reg, Box::new(Value::from_u64(1, 32))));

                // §12.7.2/§6.12.2: a signed-negative count (e.g. `repeat(-1)`)
                // means ZERO iterations — mirrors the interpreter's
                // `repeat_count`, which clamps signed values with `.max(0)`.
                // Without this, `repeat(-1)` reads back as 0xFFFFFFFF
                // (non-zero) and the Gt-based loop below spins ~2^32 times.
                let neg_rs = self.alloc_reg();
                let signed_zero_reg = self.alloc_reg();
                let mut zsv = Value::from_u64(0, 32);
                zsv.is_signed = true;
                self.emit(Insn::LoadConst(signed_zero_reg, Box::new(zsv)));
                // Signed compare: `Lt` is signed only when BOTH operands are.
                self.emit(Insn::Lt(neg_rs, iter_reg, signed_zero_reg));
                let neg_jmp = self.insns.len();
                // `BranchUnlessZero` jumps unless the test is a definite 0, so
                // an X count skips the loop, as the Gt condition below would.
                self.emit(Insn::BranchUnlessZero(neg_rs, 0));

                self.loop_break_patches.push(Vec::new());
                self.loop_continue_patches.push(Vec::new());

                let top = self.insns.len() as u32;
                let cond_reg = self.alloc_reg();
                self.emit(Insn::Gt(cond_reg, iter_reg, zero_reg));
                let br = self.insns.len();
                self.emit(Insn::BranchIfFalse(cond_reg, 0));

                if !self.compile_stmt(body) {
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    return false;
                }

                let step_top = self.insns.len() as u32;
                self.emit(Insn::Sub(iter_reg, iter_reg, one_reg));
                self.emit(Insn::Jump(top));

                let end = self.insns.len() as u32;
                if let Insn::BranchIfFalse(reg, _) = self.insns[br] {
                    self.insns[br] = Insn::BranchIfFalse(reg, end);
                }
                self.insns[neg_jmp] = Insn::BranchUnlessZero(neg_rs, end);
                if let Some(patches) = self.loop_continue_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(step_top);
                    }
                }
                if let Some(patches) = self.loop_break_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(end);
                    }
                }
                true
            }
            StatementKind::Forever { body } => {
                // §12.7.1: forever body
                // Infinite loop: jumps to top at the end; break exits, continue loops.
                self.loop_break_patches.push(Vec::new());
                self.loop_continue_patches.push(Vec::new());
                let top = self.insns.len() as u32;
                if !self.compile_stmt(body) {
                    self.loop_break_patches.pop();
                    self.loop_continue_patches.pop();
                    return false;
                }
                self.emit(Insn::Jump(top));
                let end = self.insns.len() as u32;
                if let Some(patches) = self.loop_continue_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(top);
                    }
                }
                if let Some(patches) = self.loop_break_patches.pop() {
                    for idx in patches {
                        self.insns[idx] = Insn::Jump(end);
                    }
                }
                true
            }
            StatementKind::Foreach { array, vars, body } => {
                // class-perf Step 9d FIRST: `foreach` over a class MEMBER
                // collection (queue / dynamic / associative) inside a
                // compiled method — a REAL bytecode loop over a runtime
                // key snapshot. Admission reuses the 9b-ii element-access
                // probe (`member_coll_elem_target`): bare receivers must
                // be in the collision-excluded `coll_elem_member_names`
                // set and unshadowed; dotted receivers must pass
                // `method_handle_chain_ok` with the member in
                // `coll_member_names`. Queue/dynamic-array FORMALS and
                // locals land in `local_var_regs`, so they decline here
                // and keep the AST path. Everything else (multi-var,
                // packed, `$`-shaped, local collections) falls through to
                // the existing arms below.
                if let Some(outcome) = self.try_compile_member_foreach(array, vars, body) {
                    return outcome;
                }
                // §12.7.3 foreach over a small register-bound local array
                // (`local_var_array`): when the array is 1-D ascending with
                // `lo >= 0`, `<= 32` elements, and no `break`/`continue`,
                // unroll so `const_var_binds` folds element selects directly.
                if let ExprKind::Ident(h) = &array.kind
                    && h.root.is_none()
                    && h.path.len() == 1
                    && h.path[0].selects.is_empty()
                    && let [Some(v)] = vars.as_slice()
                    && let Some(ab) = self.local_var_array.get(&h.path[0].name.name).cloned()
                    && ab.lo >= 0
                    && ab.regs.len() <= 32
                    && !Self::stmt_has_break_or_continue(body)
                {
                    let var = v.name.clone();
                    let var_reg = self.alloc_reg();
                    let saved_local = self.local_var_regs.insert(var.clone(), (var_reg, 32));
                    self.local_kinds.insert(
                        var_reg,
                        LocalKind::Int {
                            width: 32,
                            signed: true,
                            two_state: true,
                        },
                    );
                    let saved_const = self.const_var_binds.get(&var).copied();
                    let mut ok = true;
                    for k in 0..ab.regs.len() {
                        let idx = (ab.lo + k as i64) as u64;
                        let mut iv = Value::from_u64(idx, 32);
                        iv.is_signed = true;
                        self.emit(Insn::LoadConst(var_reg, Box::new(iv)));
                        self.const_var_binds.insert(var.clone(), idx);
                        if !self.compile_stmt(body) {
                            ok = false;
                            break;
                        }
                    }
                    match saved_const {
                        Some(v) => {
                            self.const_var_binds.insert(var.clone(), v);
                        }
                        None => {
                            self.const_var_binds.remove(&var);
                        }
                    }
                    match saved_local {
                        Some(b) => {
                            self.local_var_regs.insert(var, b);
                        }
                        None => {
                            self.local_var_regs.remove(&var);
                        }
                    }
                    if !ok {
                        self.bail("Stmt_Foreach_body");
                        return false;
                    }
                    return true;
                }
                if self.try_compile_fixed_bounds_foreach(array, vars, body) {
                    return true;
                }
                self.bail("Stmt_Foreach");
                false
            }
            StatementKind::Assertion(a) => {
                // #1920: an immediate `assert`/`assume`/`cover` with no
                // action blocks lowers to `AssertImm` — the predicate
                // compiles to a register and only the site tally (plus, on
                // failure, the default report) runs outside the compiled
                // insns. Property (§16.5), deferred (§16.4) and action-block
                // forms keep the fallback below, as does a predicate whose
                // compilation reaches the interpreter: §20.12 keeps an
                // assertion that `$assertcontrol` turned off from being
                // evaluated at all, so a predicate with observable side
                // effects cannot be pre-computed. #1955: that includes a
                // predicate that WRITES — an increment, an assignment or a
                // call whose body may write — the interpreter must run it
                // for the side effect to happen exactly once.
                let wrap_label = self.assert_wrap_label.take();
                let lowerable = !a.is_property
                    && !a.is_sequence
                    && a.deferred.is_none()
                    && a.action.is_none()
                    && a.else_action.is_none()
                    && !Self::expr_has_write(&a.expr);
                if lowerable {
                    // The register-backed locals the statement names, when
                    // the fb machinery is live: only the two-state bridge
                    // cares (it must not re-run the statement); the
                    // four-state handler needs none of them.
                    let carried = if self.fb_live() {
                        self.fb_stmt_locals(stmt).ok()
                    } else {
                        Some(FbLocals::default())
                    };
                    if let Some(carried) = carried {
                        let mark = self.insns.len();
                        let mark_reg = self.next_reg;
                        if let Some(pred) = self.compile_expr(&a.expr, 0)
                            && !self.insns[mark..]
                                .iter()
                                .any(|i| Self::insn_bridges_interpreter(i))
                        {
                            let data = Box::new(AssertImmData {
                                stmt: Arc::new(stmt.clone()),
                                scope: self
                                    .m_labels
                                    .iter()
                                    .map(|n| Box::from(n.name.clone()))
                                    .collect(),
                                label: a
                                    .label
                                    .as_ref()
                                    .map(|l| Box::from(l.name.clone()))
                                    .or_else(|| wrap_label.map(Box::from)),
                                callee: self
                                    .inline_attr_stack
                                    .last()
                                    .map(|k| Box::from(k.as_str())),
                                reads_local_regs: !carried.is_empty(),
                            });
                            self.emit(Insn::AssertImm(pred, data));
                            return true;
                        }
                        // #1954: the predicate lowered but must run under
                        // the interpreter — a bridge insn appeared, or the
                        // lowering emitted code before declining. Rewind the
                        // partial lowering so the fallback below re-runs the
                        // predicate exactly once; without it a writing
                        // predicate (the `count++` inside the called
                        // function) fires twice — once from the emitted
                        // insns, once from the interpreter's re-run.
                        self.truncate_insns(mark);
                        self.next_reg = mark_reg;
                    }
                }
                self.bail_reason = Some("Assertion");
                self.emit_fallback(stmt)
            }
            other => {
                let name: &'static str = match other {
                    StatementKind::Expr(_) => "Expr",
                    StatementKind::For { .. } => "For",
                    StatementKind::Foreach { .. } => "Foreach",
                    StatementKind::While { .. } => "While",
                    StatementKind::DoWhile { .. } => "DoWhile",
                    StatementKind::Repeat { .. } => "Repeat",
                    StatementKind::Forever { .. } => "Forever",
                    StatementKind::TimingControl { .. } => "TimingControl",
                    StatementKind::EventTrigger { .. } => "EventTrigger",
                    StatementKind::Wait { .. } => "Wait",
                    StatementKind::WaitFork => "WaitFork",
                    StatementKind::Disable(_) => "Disable",
                    StatementKind::Return(_) => "Return",
                    StatementKind::Break => "Break",
                    StatementKind::Continue => "Continue",
                    StatementKind::Assertion(_) => "Assertion",
                    StatementKind::ProceduralContinuous(_) => "ProceduralContinuous",
                    StatementKind::VarDecl { .. } => "VarDecl",
                    StatementKind::ParamDecl { .. } => "ParamDecl",
                    StatementKind::Coverpoint { .. } => "Coverpoint",
                    StatementKind::Cross { .. } => "Cross",
                    _ => "Other",
                };
                self.bail_reason = Some(name);
                self.emit_fallback(stmt)
            }
        }
    }

    /// #1920: does `insn` reach the AST interpreter — a fallback, a
    /// delegated call, a dynamic-collection write, a static-local store or
    /// a coverage count? An assertion predicate containing one cannot be
    /// pre-computed into a register: §20.12 keeps an assertion that
    /// `$assertcontrol` turned off from being evaluated at all, and the
    /// side effect would fire anyway.
    fn insn_bridges_interpreter(insn: &Insn) -> bool {
        matches!(
            insn,
            Insn::StmtFallback(..)
                | Insn::EvalExprFallback(..)
                | Insn::InitLocalColl(..)
                | Insn::CallFreeFunction(..)
                | Insn::CallMethod(..)
                | Insn::CallScopedMethod(..)
                | Insn::CallStaticScoped(..)
                | Insn::QueuePop(..)
                | Insn::StoreDynElem(..)
                | Insn::StoreStaticLocal(..)
                | Insn::StoreMethodStatic(..)
                | Insn::CovHit(..)
        )
    }

    /// #1955: does evaluating `e` write anything? An increment/decrement, an
    /// assignment (including the expression form), or a call — a callee is
    /// conservatively assumed to write, because the interpreter must run
    /// such a predicate for its side effects to happen exactly once
    /// (§20.12: an assertion turned off is not evaluated at all, so a
    /// compiled pre-computation would run the write even inside an off
    /// window).
    pub(super) fn expr_has_write(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Unary {
                op: UnaryOp::PreIncr | UnaryOp::PostIncr | UnaryOp::PreDecr | UnaryOp::PostDecr,
                ..
            } => true,
            ExprKind::AssignExpr { .. } => true,
            ExprKind::Call(_bx_call4) => true,
            ExprKind::RandomizeWith(_bx_randomize_with) => true,
            ExprKind::Unary { operand, .. } => Self::expr_has_write(operand),
            ExprKind::Binary { left, right, .. } => {
                Self::expr_has_write(left) || Self::expr_has_write(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::expr_has_write(condition)
                    || Self::expr_has_write(then_expr)
                    || Self::expr_has_write(else_expr)
            }
            ExprKind::Concatenation(exprs) => exprs.iter().any(Self::expr_has_write),
            ExprKind::Replication(bx_replication1) => {let (count, exprs) = (&bx_replication1.count, &bx_replication1.exprs);
                Self::expr_has_write(count) || exprs.iter().any(Self::expr_has_write)
            }
            ExprKind::AssignmentPattern(items) => items.iter().any(|i| match i {
                AssignmentPatternItem::Ordered(e)
                | AssignmentPatternItem::Named(_, e)
                | AssignmentPatternItem::Typed(_, e)
                | AssignmentPatternItem::Default(e)
                | AssignmentPatternItem::Keyed(_, e) => Self::expr_has_write(e),
            }),
            ExprKind::SystemCall(bx_system_call4) => { let args = &bx_system_call4.args; args.iter().any(Self::expr_has_write) },
            ExprKind::NamedArg(bx_named_arg) => { let expr = &bx_named_arg.expr; expr.as_deref().is_some_and(Self::expr_has_write) },
            ExprKind::Inside(bx_inside) => {let (expr, ranges) = (&bx_inside.expr, &bx_inside.ranges);
                Self::expr_has_write(expr) || ranges.iter().any(Self::expr_has_write)
            }
            ExprKind::Matches { expr, .. } => {
                Self::expr_has_write(expr)
             },
            ExprKind::SvaClocked(bx_sva_clocked) => {let expr = &bx_sva_clocked.body;
                Self::expr_has_write(expr)
             }
            ExprKind::MemberAccess(bx_member_access2) => {let expr = &bx_member_access2.expr;
                Self::expr_has_write(expr)
             },
            ExprKind::Specialization(bx_specialization) => {let expr = &bx_specialization.base;
                Self::expr_has_write(expr)
             }
            ExprKind::Index { expr, index } => {
                Self::expr_has_write(expr) || Self::expr_has_write(index)
            }
            ExprKind::RangeSelect(bx_range_select2) => {let (expr, left, right) = (&bx_range_select2.expr, &bx_range_select2.left, &bx_range_select2.right);
                Self::expr_has_write(expr)
                    || Self::expr_has_write(left)
                    || Self::expr_has_write(right)
            }
            ExprKind::Range(l, r) => Self::expr_has_write(l) || Self::expr_has_write(r),
            ExprKind::Paren(e) => Self::expr_has_write(e),
            ExprKind::WithClause { expr, filter } => {
                Self::expr_has_write(expr) || Self::expr_has_write(filter)
            }
            ExprKind::StreamOp(bx_stream_op) => {let (slice_size, exprs) = (&bx_stream_op.slice_size, &bx_stream_op.exprs);
                slice_size.as_ref().is_some_and(|b| Self::expr_has_write(b))
                    || exprs.iter().any(Self::expr_has_write)
            }
            ExprKind::Tagged(bx_tagged) => {let inner = &bx_tagged.inner;
                inner.as_ref().is_some_and(|b| Self::expr_has_write(b))
            }
            ExprKind::TypedPattern { pattern, .. } | ExprKind::ShallowCopy { source: pattern } => {
                Self::expr_has_write(pattern)
            }
            _ => false,
        }
    }

    /// A `--code-coverage` marker statement (the compiler-side twin of the
    /// interpreter's `is_cov_marker`): not a real statement of its block,
    /// so it does not stop a named block from lending an assertion its
    /// label (§9.3.1).
    fn is_cov_marker_stmt(s: &Statement) -> bool {
        matches!(&s.kind, StatementKind::Expr(e)
            if matches!(&e.kind, ExprKind::SystemCall(__z)
                if matches!(&**__z, SystemCallData { name, .. }
                    if name == crate::compiler::simulator::COV_HIT_TASK
                        || name == crate::compiler::simulator::COV_FSM_TASK)))
    }

    /// Compile an expression, returning the register holding the result.
    /// Returns None if the expression can't be compiled to bytecode.
    /// class-perf method-mode: does `expr` (single-segment, rootless Ident,
    /// or a select chain rooted in one) name a CLASS-SCOPE entity the compiled path cannot model (shadowed
    /// member, static, localparam, array/struct member)? Locals and loadable
    /// bare members never match.
    pub(super) fn method_bares_to_shadowed(&self, expr: &Expression) -> bool {
        if !self.method_mode {
            return false;
        }
        // §7.4.5, §8.25, §23.9: the base of `g[1][0]` is itself a select;
        // its root names the array. A class member array hides a same-named
        // module array, whose flattened element the selects would resolve to.
        let mut root = expr;
        loop {
            match &root.kind {
                ExprKind::Index { expr: base, .. } => root = base,
                ExprKind::RangeSelect(__z) => root = &__z.expr,
                ExprKind::Paren(base) => root = base,
                _ => break,
            }
        }
        let ExprKind::Ident(h) = &root.kind else {
            return false;
        };
        if h.root.is_some() || h.path.len() != 1 {
            return false;
        }
        let bare = h.path[0].name.name.as_str();
        !self.local_var_regs.contains_key(bare)
            && !self.local_array_regs.contains_key(bare)
            && self.class_shadow_names.contains(bare)
    }

    /// Step 9g: is `e` a `new` construction shape — bare `new` or a
    /// call whose func is the unqualified Ident `new`?
    pub(super) fn is_new_shape(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => {
                h.root.is_none() && h.path.len() == 1 && h.path[0].name.name == "new"
            }
            ExprKind::Call(bx_call5) => { let func = &bx_call5.func; matches!(
                &func.kind,
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() == 1
                        && h.path[0].name.name == "new"
            ) },
            _ => false,
        }
    }

    /// Step 9g: the DECLARED class type of a bare lvalue name (§8.8 —
    /// `lhs = new` constructs the lhs's class), when admitted.
    fn new_target_for(&self, lhs: &Expression) -> Option<String> {
        if !self.method_mode {
            return None;
        }
        if let ExprKind::Ident(h) = &lhs.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            return self.new_type_map.get(h.path[0].name.name.as_str()).cloned();
        }
        None
    }

    /// `new[n]` / `new[n](src)` (§7.5.1): a dynamic-array constructor, which
    /// parses as the `new` identifier with a select.
    fn is_dyn_new_shape(e: &Expression) -> bool {
        let id = match &e.kind {
            ExprKind::Ident(h) => Some(h),
            ExprKind::Call(c) => match &c.func.kind {
                ExprKind::Ident(h) => Some(h),
                _ => None,
            },
            _ => None,
        };
        id.is_some_and(|h| h.path.iter().any(|s| !s.selects.is_empty()))
    }

    /// The element class of an associative class member `m` for
    /// `m[key] = new(..)` (§7.8, §8.8), recorded as `m[]` when admitted.
    fn new_elem_target_for(&self, coll: &Expression) -> Option<String> {
        if !self.method_mode {
            return None;
        }
        if let ExprKind::Ident(h) = &coll.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            return self.new_type_map.get(&format!("{}[]", h.path[0].name.name)).cloned();
        }
        None
    }

    /// Step 9g: lower `new` / `new(args)` for a KNOWN target class into
    /// ConstructObject (allocation + ctor chain stay in instantiate_class).
    pub(super) fn compile_new_construct(
        &mut self,
        expr: &Expression,
        class: &str,
    ) -> Option<RegId> {
        let args: Vec<&Expression> = match &expr.kind {
            ExprKind::Ident(..) => Vec::new(),
            ExprKind::Call(bx_call6) => { let args = &bx_call6.args; args.iter().collect() },
            _ => return None,
        };
        // §8.7, §13.5.1: an unpacked-array formal of the constructor.
        if self.coll_formal_actual(Some(class), "new", args.iter().copied()) {
            self.bail("method_coll_literal_actual");
            return None;
        }
        let call_start = self.insns.len();
        let call_next = self.next_reg;
        let mut arg_values: Vec<RegId> = Vec::with_capacity(args.len());
        // §13.5.3: an empty actual (`new(a, , c)`) takes its default; the
        // positions travel with the class name (`class\0mask`).
        let mut empty_mask: u64 = 0;
        for (i, a) in args.iter().enumerate() {
            if matches!(a.kind, ExprKind::Empty) {
                if i >= 64 {
                    self.truncate_insns(call_start);
                    self.next_reg = call_next;
                    self.bail("Expr_New_args");
                    return None;
                }
                empty_mask |= 1 << i;
                let r = self.alloc_reg();
                self.emit(Insn::LoadConst(r, Box::new(Value::zero(1))));
                arg_values.push(r);
                continue;
            }
            match self.compile_expr(a, 0) {
                Some(r) => arg_values.push(r),
                None => {
                    self.truncate_insns(call_start);
                    self.next_reg = call_next;
                    self.bail("Expr_New_args");
                    return None;
                }
            }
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
        let name = if empty_mask == 0 {
            class.to_string()
        } else {
            format!("{class}\u{0}{empty_mask}")
        };
        self.emit(Insn::ConstructObject(ConstructObjectData::boxed(
            dest,
            Box::new(Name(name.into_boxed_str())),
            arg_start,
            n,
        )));
        Some(dest)
    }

    /// Resolve declared `(left, right)` bounds for each dimension of a fixed-size
    /// local array, module 1-D/2-D/N-D unpacked array, or packed vector.
    pub(super) fn fixed_foreach_dims(&self, array: &Expression) -> Option<Vec<(i64, i64)>> {
        if self.method_mode && self.inlining_stack.is_empty() {
            let name = match &array.kind {
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() == 1
                        && h.path[0].selects.is_empty()
                        && !self.local_var_regs.contains_key(&h.path[0].name.name)
                        && !self.local_var_array.contains_key(&h.path[0].name.name)
                        && !self.local_array_regs.contains_key(&h.path[0].name.name)
                        && !self.local_coll_names.contains(&h.path[0].name.name)
                        && !self
                            .method_frame_formal_names
                            .contains(&h.path[0].name.name) =>
                {
                    Some(&h.path[0].name.name)
                }
                ExprKind::Ident(h)
                    if h.root.is_none()
                        && h.path.len() == 2
                        && h.path[0].name.name == "this"
                        && h.path.iter().all(|s| s.selects.is_empty()) =>
                {
                    Some(&h.path[1].name.name)
                }
                ExprKind::MemberAccess(m) if !m.scoped && matches!(m.expr.kind, ExprKind::This) => {
                    Some(&m.member.name)
                }
                _ => None,
            };
            if let Some(dims) = name.and_then(|n| self.class_foreach_bounds.get(n)) {
                return Some(dims.clone());
            }
        }
        let ExprKind::Ident(h) = &array.kind else {
            return None;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        if h.root.is_none() && h.path.len() == 1 {
            let bare = h.path[0].name.name.as_str();
            // #2250 / §12.7.3, §7.4, §7.5: a `foreach` over a formal declared
            // through a typedef of an unpacked array, queue or dynamic array
            // visits its elements at run time, like the control `int q[$]`.
            // The formal's placeholder register is sized by the ELEMENT type,
            // so walking its bits below would visit `elem_width` zeros (for a
            // `typedef int qi_t[$]`, 32 zeros) instead of the actual elements.
            if self.local_var_regs.contains_key(bare)
                && self.is_typedef_inferred_collection_formal(bare)
            {
                return None;
            }
            if let Some(ab) = self.local_var_array.get(bare) {
                let lo = ab.lo;
                let hi = ab.lo + ab.regs.len() as i64 - 1;
                return Some(vec![(lo, hi)]);
            }
            if let Some(bank) = self.local_array_regs.get(bare) {
                let range = |lo: i64, n: usize, desc: bool| {
                    let hi = lo + n as i64 - 1;
                    if desc { (hi, lo) } else { (lo, hi) }
                };
                // §7.4.2: a two-dimensional bank has both ranges.
                if let Some((row_len, inner_lo, inner_desc)) = bank.cols {
                    return Some(vec![
                        range(bank.lo, bank.len / row_len, bank.descending),
                        range(inner_lo, row_len, inner_desc),
                    ]);
                }
                return Some(vec![range(bank.lo, bank.len, bank.descending)]);
            }
            // §12.7.3: a formal's argument register is a placeholder for
            // an unpacked collection, including dimensions on a typedef.
            if let Some(ports) = self.method_formal_types
                && let Some(index) = ports.iter().position(|p| p.name.name == bare)
                && (!ports[index].dimensions.is_empty()
                    || matches!(
                        Self::port_effective_type(ports, index),
                        crate::ast::types::DataType::TypeReference { name, .. }
                            if self.typedef_entry(&self.typedef_coll_dims, name, None)
                                .is_some_and(|(_, dims)| !dims.is_empty())
                    ))
            {
                return None;
            }
            if let Some((_, w)) = self.local_var_regs.get(bare)
                && *w > 0
            {
                if let Some(ew) = self.local_var_elem.get(bare).copied().filter(|&e| e > 0) {
                    let n = (*w / ew) as i64;
                    if n >= 1 {
                        return Some(vec![(n - 1, 0), (ew as i64 - 1, 0)]);
                    }
                }
                return Some(vec![(*w as i64 - 1, 0)]);
            }
        }
        if self.method_mode || self.is_assoc_target(h) {
            return None;
        }
        let mut dims: Vec<(i64, i64)> = Vec::new();
        let mut key_opt: Option<String> = None;

        // Check N-D unpacked arrays first, then 2-D, then 1-D.
        let raw = Self::hier_raw_name(h);
        if let Some(nd_map) = self.arrays_nd {
            let nd_hit = nd_map
                .get(raw.as_str())
                .map(|s| (raw.clone(), s))
                .or_else(|| {
                    self.scope_hint.as_ref().and_then(|sc| {
                        let q = cat_dot(sc, &raw);
                        nd_map.get(q.as_str()).map(|s| (q, s))
                    })
                });
            if let Some((k, (shape, _))) = nd_hit {
                if self.is_dynamic_collection(&k)
                    || self.coll_shapes.is_some_and(|c| c.contains_key(&k))
                {
                    return None;
                }
                let decl = self.unpacked_decl_dims.and_then(|m| m.get(k.as_str()));
                for (i, &(lo, hi)) in shape.iter().enumerate() {
                    if let Some(&(l, r)) = decl.and_then(|d| d.get(i)) {
                        dims.push((l, r));
                    } else {
                        dims.push((lo, hi));
                    }
                }
                key_opt = Some(k);
            }
        }
        if dims.is_empty()
            && let Some((k, ((lo1, hi1), (lo2, hi2), _))) = self.arrays_2d_entry(h)
        {
            if self.is_dynamic_collection(&k)
                || self.coll_shapes.is_some_and(|c| c.contains_key(&k))
            {
                return None;
            }
            let decl = self.unpacked_decl_dims.and_then(|m| m.get(k.as_str()));
            let d0 = decl.and_then(|d| d.first().copied()).unwrap_or((lo1, hi1));
            let d1 = decl.and_then(|d| d.get(1).copied()).unwrap_or((lo2, hi2));
            dims.push(d0);
            dims.push(d1);
            key_opt = Some(k);
        }
        if dims.is_empty()
            && let Some(k) = self.lookup_array_name(h)
            && let Some(&(lo, hi, _)) = self.arrays.get(&k)
        {
            if self.is_dynamic_collection(&k)
                || self.coll_shapes.is_some_and(|c| c.contains_key(&k))
            {
                return None;
            }
            let decl = self
                .unpacked_decl_dims
                .and_then(|m| m.get(k.as_str()))
                .and_then(|d| d.first().copied());
            let pair = if let Some((l, r)) = decl {
                (l, r)
            } else if self.descending_arrays.is_some_and(|s| s.contains(&k)) {
                (hi, lo)
            } else {
                (lo, hi)
            };
            dims.push(pair);
            key_opt = Some(k);
        }

        // Append packed dimensions when present (`packed_full_dims_of`, or single-range vector).
        if let Some(pdims) = self.packed_full_dims_of(h) {
            dims.extend_from_slice(pdims);
        } else if dims.is_empty()
            && let Some(id) = self.lookup_signal_id(h)
        {
            if self
                .string_signals
                .is_some_and(|s| s.contains(&raw))
            {
                return None;
            }
            let w = self.signal_widths.get(id).copied().unwrap_or(0);
            if w > 1 {
                dims.push((w as i64 - 1, 0));
            }
        } else if let Some(ref k) = key_opt
            && let Some(pdims) = self.packed_full_dims_for(h).and_then(|m| m.get(k.as_str()))
        {
            dims.extend_from_slice(pdims);
        }

        (!dims.is_empty()).then_some(dims)
    }

    /// Is `name` a formal declared through a typedef that carries unpacked
    /// collection dimensions (`typedef int qi_t[$]`, `typedef byte bq_t[]`)?
    /// The compiled binding sizes such a formal's placeholder register by the
    /// element type, so `fixed_foreach_dims` must NOT walk its bits as fixed
    /// packed dims; a `foreach` over it falls back to the interpreter, the
    /// same as over a formal declared with the unpacked dimension itself
    /// (`int q[$]`). Mirrors the `unpacked_alias` test in the class-method
    /// formal binder (class_methods.rs).
    pub(super) fn is_typedef_inferred_collection_formal(&self, name: &str) -> bool {
        let Some(ports) = self.method_formal_types else {
            return false;
        };
        let Some(i) = ports.iter().position(|p| p.name.name == name) else {
            return false;
        };
        let dt = Self::port_effective_type(ports, i);
        matches!(dt,
            crate::ast::types::DataType::TypeReference { name: tn, .. }
            if self
                .typedef_entry(&self.typedef_coll_dims, tn, None)
                .is_some_and(|(_, dims)| !dims.is_empty()))
    }

    /// Compile a `foreach (arr[i, j, ...])` over fixed-bounds dimensions into
    /// nested bytecode loops. Supports ascending and descending bounds, negative
    /// bounds, omitted loop variables (`foreach (arr[, j])`), and `break`/`continue`.
    pub(super) fn try_compile_fixed_bounds_foreach(
        &mut self,
        array: &Expression,
        vars: &[Option<crate::ast::Identifier>],
        body: &Statement,
    ) -> bool {
        if self.allow_waits && Self::stmt_is_blocking(body) {
            return false;
        }
        let Some(dims) = self.fixed_foreach_dims(array) else {
            return false;
        };
        if vars.is_empty() || vars.len() > dims.len() {
            return false;
        }
        let active: Vec<(String, i64, i64)> = vars
            .iter()
            .zip(dims.iter())
            .filter_map(|(v_opt, &(l, r))| v_opt.as_ref().map(|id| (id.name.clone(), l, r)))
            .collect();
        if active.is_empty() {
            return false;
        }

        let start_insn = self.insns.len();
        let start_reg = self.next_reg;
        let mut saved_locals: Vec<(String, Option<(RegId, u32)>)> =
            Vec::with_capacity(active.len());
        let mut loop_regs: Vec<RegId> = Vec::with_capacity(active.len());
        for (name, _, _) in &active {
            let r = self.alloc_reg();
            self.local_kinds.insert(
                r,
                LocalKind::Int {
                    width: 32,
                    signed: true,
                    two_state: true,
                },
            );
            let prev = self.local_var_regs.insert(name.clone(), (r, 32));
            saved_locals.push((name.clone(), prev));
            loop_regs.push(r);
        }

        self.reg_var_loop_depth += 1;
        self.loop_break_patches.push(Vec::new());
        self.loop_continue_patches.push(Vec::new());

        let ok = self.emit_fixed_foreach_level(&active, &loop_regs, 0, body);

        let cont_patches = self.loop_continue_patches.pop();
        let brk_patches = self.loop_break_patches.pop();
        self.reg_var_loop_depth -= 1;
        for (name, prev) in saved_locals.into_iter().rev() {
            match prev {
                Some(b) => {
                    self.local_var_regs.insert(name, b);
                }
                None => {
                    self.local_var_regs.remove(&name);
                }
            }
        }

        if !ok {
            self.truncate_insns(start_insn);
            self.next_reg = start_reg;
            return false;
        }
        let end = self.insns.len() as u32;
        if let Some(patches) = brk_patches {
            for idx in patches {
                self.insns[idx] = Insn::Jump(end);
            }
        }
        // `cont_patches` is drained at the innermost level in `emit_fixed_foreach_level`.
        let _ = cont_patches;
        true
    }

    fn emit_fixed_foreach_level(
        &mut self,
        active: &[(String, i64, i64)],
        loop_regs: &[RegId],
        level: usize,
        body: &Statement,
    ) -> bool {
        let (_, left, right) = active[level];
        let var_reg = loop_regs[level];
        let mut init_v = Value::from_u64((left as u64) & 0xFFFF_FFFF, 32);
        init_v.is_signed = true;
        self.emit(Insn::LoadConst(var_reg, Box::new(init_v)));

        let mut bound_v = Value::from_u64((right as u64) & 0xFFFF_FFFF, 32);
        bound_v.is_signed = true;
        let bound_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(bound_reg, Box::new(bound_v)));

        let mut one_v = Value::from_u64(1, 32);
        one_v.is_signed = true;
        let one_reg = self.alloc_reg();
        self.emit(Insn::LoadConst(one_reg, Box::new(one_v)));

        let top = self.insns.len() as u32;
        let cond_reg = self.alloc_reg();
        if left <= right {
            self.emit(Insn::Leq(cond_reg, var_reg, bound_reg));
        } else {
            self.emit(Insn::Geq(cond_reg, var_reg, bound_reg));
        }
        let br_idx = self.insns.len();
        self.emit(Insn::BranchIfFalse(cond_reg, 0));

        let inner_ok = if level + 1 < active.len() {
            self.emit_fixed_foreach_level(active, loop_regs, level + 1, body)
        } else {
            self.compile_stmt(body)
        };
        if !inner_ok {
            return false;
        }

        let step_pc = self.insns.len() as u32;
        if level + 1 == active.len()
            && let Some(patches) = self.loop_continue_patches.last_mut()
        {
            for idx in patches.drain(..) {
                self.insns[idx] = Insn::Jump(step_pc);
            }
        }
        if left <= right {
            self.emit(Insn::Add(var_reg, var_reg, one_reg));
        } else {
            self.emit(Insn::Sub(var_reg, var_reg, one_reg));
        }
        self.emit(Insn::Resize(var_reg, 32));
        self.emit(Insn::SetSigned(var_reg));
        self.emit(Insn::Jump(top));

        let level_end = self.insns.len() as u32;
        self.insns[br_idx] = Insn::BranchIfFalse(cond_reg, level_end);
        true
    }
}

impl BytecodeCompiler<'_> {
    /// The right side of a blocking or nonblocking assignment; see
    /// `urandom_rhs` for the one call it lets the fallback take.
    fn compile_assign_rhs(&mut self, rvalue: &Expression, ctx: u32) -> Option<RegId> {
        if !self.process_loop {
            return self.compile_expr(rvalue, ctx);
        }
        let saved = std::mem::replace(&mut self.urandom_rhs, rvalue as *const Expression as usize);
        let r = self.compile_expr(rvalue, ctx);
        self.urandom_rhs = saved;
        r
    }
}
