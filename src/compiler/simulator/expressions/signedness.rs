//! Signedness of selects and expressions.

use super::*;

impl Simulator {
    /// §7.4.1: whether `expr` (an index chain on a plain packed variable,
    /// not a local or an unpacked array) selects an element of the named
    /// signed type the variable is a packed array of.
    #[inline(never)]
    pub(in crate::compiler::simulator) fn packed_named_select_signed(
        &mut self,
        expr: &Expression,
    ) -> bool {
        let mut root = expr;
        let mut selects = 0usize;
        while let ExprKind::Index { expr: base, .. } = &root.kind {
            selects += 1;
            root = base;
        }
        // Rebase a virtual interface receiver before asking for the signal's
        // declared element type. A selected generate scope likewise names
        // independently stored signals.
        let physical = match &root.kind {
            ExprKind::MemberAccess(_bx_member_access) => { self.vif_rebase_expr(root)
                .or_else(|| self.fold_indexed_hier_path(root)) },
            ExprKind::Ident(h) if h.path.len() > 1 || h.path.iter().any(|s| !s.selects.is_empty()) =>
                self.vif_rebase_expr(root).or_else(|| {
                    h.path.iter().any(|s| !s.selects.is_empty())
                        .then(|| self.fold_indexed_hier_path(root)).flatten()
                }),
            _ => None,
        };
        if let Some(ref physical) = physical {
            root = physical;
        }
        // A class property (`h.m_amb[1]`, or `m_amb[1]` in a method): its
        // declared type is its class's.
        if !self.packed_named_signed_props.is_empty() {
            let prop = match &root.kind {
                ExprKind::MemberAccess(bx_member_access1) => { let member = &bx_member_access1.member; Some(member.name.as_str()) },
                ExprKind::Ident(h) if h.root.is_none() => h
                    .path
                    .last()
                    .filter(|s| s.selects.is_empty())
                    .map(|s| s.name.name.as_str()),
                _ => None,
            };
            if prop.is_some_and(|p| self.packed_named_signed_props.get(p) == Some(&selects))
                && self.class_prop_named_signed_depth(root) == Some(selects)
            {
                return true;
            }
        }
        let ExprKind::Ident(h) = &root.kind else {
            // Rebasing intentionally leaves an identity-bound interface
            // unchanged. Its source node can still be a member access while
            // its physical signal declaration uses the flat instance path.
            if let ExprKind::MemberAccess(bx_member_access2) = &root.kind
                && let Some((bound, _)) = self.vif_recv_target(&bx_member_access2.expr)
            {let (_receiver, member) = (&bx_member_access2.expr, &bx_member_access2.member);
                let name = format!("{bound}.{}", member.name);
                return self.declared_signed_select_depth(&name) == Some(selects);
            }
            // §7.2, §7.4.1: a member written as a member access
            // (`sa[1].m[1]`, `f().m[1]`, `h.st.m[1]`).
            return matches!(&root.kind, ExprKind::MemberAccess(__z)
                if self.packed_named_signed_members.contains(__z.member.name.as_str()))
                && self.lvalue_static_type(root).is_some_and(|dt| {
                    super::bytecode::signed_named_packed_elem_depth(&dt, &self.module.typedef_types)
                        == Some(selects)
                });
        };
        if h.root.is_some() {
            // Virtual-interface rebasing marks the physical instance rooted.
            if h.root.as_deref() != Some("$root")
                || h.path.iter().any(|seg| !seg.selects.is_empty())
            {
                return false;
            }
            let name = self.resolve_hier_name(h);
            let flat = name.strip_prefix(&self.module.name)
                .and_then(|tail| tail.strip_prefix('.')).unwrap_or(&name);
            return self.declared_signed_select_depth(flat).or_else(|| {
                let dt = super::bytecode::declared_type_of(
                    flat, &self.module.var_decl_types, &self.module.typedef_types)?;
                super::bytecode::signed_named_packed_elem_depth(dt, &self.module.typedef_types)
            }) == Some(selects);
        }
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            // A variable of an indexed scope (`g_loop[0].gv[1]`).
            if h.path.last().is_some_and(|s| s.selects.is_empty()) {
                let name = self.resolve_hier_name(h);
                let name = name.as_ref();
                if self.packed_named_signed.get(name) == Some(&selects)
                    && !self.has_array_entry(name)
                {
                    return true;
                }
            }
            // An element of a packed array of structures on the way
            // (`sa[1].m` as one path): the member's declared type.
            return h.path.len() >= 2
                && h.path.last().is_some_and(|s| {
                    s.selects.is_empty()
                        && self
                            .packed_named_signed_members
                            .contains(s.name.name.as_str())
                })
                && self.lvalue_static_type(root).is_some_and(|dt| {
                    super::bytecode::signed_named_packed_elem_depth(&dt, &self.module.typedef_types)
                        == Some(selects)
                });
        }
        // §7.4.1, §13.3: a formal or a local of the running subroutine or
        // block. Its declaration is recorded under the bare name while the
        // frame is live, so the element type comes from there; the table
        // built at start-up only holds the design's own variables.
        if let [seg] = h.path.as_slice()
            && selects > 1
            && let Some(store) = self.dyn_name_lookup(&seg.name.name)
            && let Some(depth) = self.declared_signed_select_depth(store)
        {
            return depth == selects;
        }
        if let Some(n) = self.frame_bound_bare_name(h) {
            return self.frame_named_signed_depth(n) == Some(selects);
        }
        let name = self.resolve_hier_name(h);
        let name = name.as_ref();
        let depth = self.declared_signed_select_depth(name);
        if depth == Some(selects) {
            return true;
        }
        // §7.2, §7.4.1: a packed-array member reached through structure
        // members, elements of a packed array of structures or an instance
        // (`nst.i.m[1]`, `sa[1].m[1]`, `u.st.m[1]`) has its declared type.
        depth.is_none()
            && h.path.len() >= 2
            && h.path.last().is_some_and(|s| {
                self.packed_named_signed_members
                    .contains(s.name.name.as_str())
            })
            && self.lvalue_static_type(root).is_some_and(|dt| {
                super::bytecode::signed_named_packed_elem_depth(&dt, &self.module.typedef_types)
                    == Some(selects)
            })
    }

    fn declared_signed_select_depth(&self, name: &str) -> Option<usize> {
        let packed = self.packed_named_signed.get(name).copied().or_else(|| {
            if name.starts_with('@') {
                let dt = self.p_elem_type_ref(name)?;
                super::bytecode::signed_named_packed_elem_depth(&dt, &self.module.typedef_types)
            } else {
                let dt = self.module.var_decl_types.get(name)?;
                super::bytecode::signed_named_packed_elem_depth(dt, &self.module.typedef_types)
            }
        })?;
        let unpacked = self.unpacked_dims_of(name).max(usize::from(
            self.has_dynamic_array(name) || self.has_queue_var(name)
                || self.is_associative_array(name),
        ));
        Some(unpacked + packed)
    }

    /// §7.4.1: whether `dt` is a packed array of a named type, written with
    /// its own dimensions (`lane_t [0:1]`) or carried by a typedef
    /// (`typedef lane_t [0:1] arr_t;`).
    pub(in crate::compiler::simulator) fn names_packed_array_of_named(
        &self,
        dt: &DataType,
    ) -> bool {
        let mut cur = dt;
        for _ in 0..16 {
            let DataType::TypeReference {
                name, dimensions, ..
            } = cur
            else {
                return false;
            };
            if !dimensions.is_empty() {
                return true;
            }
            match super::elaborate::lookup_scoped_type(name, &self.module.typedef_types) {
                Some(next) => cur = next,
                None => return false,
            }
        }
        false
    }

    /// §7.4.1: the select depth at which the formal or local `n` of the
    /// running frame, a packed array, reaches a named signed element type.
    /// None for any other variable, an unpacked array of such arrays
    /// included: its first selects are unpacked, and its declaration here
    /// is that of one element.
    fn frame_named_signed_depth(&self, n: &str) -> Option<usize> {
        let dt = self.module.var_decl_types.get(n)?;
        let depth =
            super::bytecode::signed_named_packed_elem_depth(dt, &self.module.typedef_types)?;
        let frame = self.local_stack.last()?;
        let whole = frame.get(n)?;
        let width = super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (whole.width == width
            && !frame.contains_key(format!("\u{1}array_formal:{n}").as_str())
            && !self.has_array_entry(n)
            && !self.has_array_2d_or_nd(n)
            && !self.has_dynamic_array(n)
            && !self.has_queue_var(n))
        .then_some(depth)
    }

    /// §7.4.1: the select depth at which the class property `e` names
    /// reaches a named signed element type, from the property's declaration
    /// in its class.
    fn class_prop_named_signed_depth(&self, e: &Expression) -> Option<usize> {
        let dt = match &e.kind {
            // A bare property of the running method's object.
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let name = h.path[0].name.name.as_str();
                if self
                    .local_stack
                    .last()
                    .is_some_and(|f| f.contains_key(name))
                {
                    return None;
                }
                let th = self.this_stack.last().copied().flatten()?;
                let class = &self.heap.get(th)?.as_ref()?.class_name;
                let base = class.split('#').next().unwrap_or(class).trim();
                let owners = self.prop_owners(base);
                let (_, cd) = owners.get(name)?;
                cd.property_types.get(name)?.clone()
            }
            _ => self.lvalue_static_type(e)?,
        };
        super::bytecode::signed_named_packed_elem_depth(&dt, &self.module.typedef_types)
    }

    /// Declared expression signedness without executing conditional arms or
    /// calls. Context-determined operands need this type before evaluation.
    /// §11.8.1 signedness of `expr` for a context-determined operand, without
    /// executing conditional arms or calls. The operator-shape rules live in
    /// the shared `expr_typing` oracle; this engine only supplies the
    /// leaf-signedness of names/members/calls/numbers that the oracle recurses
    /// into.
    #[inline(never)]
    pub(in crate::compiler::simulator) fn expression_signed_hint(
        &mut self,
        expr: &Expression,
    ) -> Option<bool> {
        super::elaborate::expression_signedness(expr, self)
    }

    /// §6.24.1: the sign of the type cast `T'(v)` or the named cast `id'(v)`
    /// (`name` and `args` of the call the parser lowers it to), as the
    /// interpreter evaluates it: an integral keyword type or a typedef of the
    /// design gives its own sign, a typedef known only by its width is
    /// unsigned, and a parameter that sizes the cast gives the operand's.
    /// None for any other target (a real, a string, a class type parameter),
    /// and for a named cast in a class method, which resolves names through
    /// its class.
    fn cast_target_signed(&mut self, name: &str, args: &[Expression]) -> Option<bool> {
        let target = args.first()?;
        if name == "$__xz_type_cast" {
            let ExprKind::TypeLiteral(dt) = &target.kind else {
                return None;
            };
            return matches!(
                **dt,
                DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
            )
            .then(|| super::elaborate::is_type_signed(dt));
        }
        if matches!(self.class_context_stack.last(), Some(Some(_))) {
            return None;
        }
        let key = self.named_cast_key(target)?;
        if self.named_cast_is_string(&key) {
            return None;
        }
        if let Some(dt) = self.module.typedef_types.get(&key) {
            return (!self.dt_is_real(dt)).then(|| {
                super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
            });
        }
        if self.module.typedefs.contains_key(&key) {
            return Some(false);
        }
        if self.module.parameters.contains_key(&key) {
            return super::elaborate::expression_signedness(args.get(1)?, self);
        }
        None
    }
}

impl super::elaborate::TypeEnv for Simulator {
    /// Engine-specific §11.8.1 leaf signedness: the declared signedness of a
    /// number, a named variable/formal/local, a member, an indexed element,
    /// a call result, or an unknown shape — the base type the shared
    /// operator-shape rules combine. Leaves are handed here only after the
    /// oracle has consumed every operator node, so none of the branches below
    /// sees an operator shape.
    fn leaf_signedness(&mut self, expr: &Expression) -> Option<bool> {
        match &expr.kind {
            ExprKind::Number(n) => Some(match &**n {
                // Signedness is a TYPE attribute of the literal itself; no
                // `Value` need be materialized just to read the 1-bit flag
                // `eval_number` would stamp on it (issue #2028 #3).
                NumberLiteral::Integer { signed, .. } => *signed,
                // Real/time literals load as `is_real` f64 values (unsigned
                // flag); an unbased-unsized literal is a 1-bit fill (unsigned).
                NumberLiteral::Real(_)
                | NumberLiteral::Time(_)
                | NumberLiteral::UnbasedUnsized(_) => false,
            }),
            ExprKind::Ident(h) => {
                if let Some(v) = self.package_constant_value(h) {
                    return Some(v.is_signed);
                }
                // Cheap borrow-only signedness probe (no `Value` is built or
                // cloned); the declared-signedness fallbacks below run only
                // when the name is not a plain local/property read.
                let hint = self.plain_ident_signed_hint(h).or_else(|| {
                    let name = self.resolve_hier_name(h);
                    self.signal_name_to_id
                        .get(name.as_ref())
                        .map(|&id| self.signal_signed[id])
                        .or_else(|| {
                            self.module.var_decl_types.get(name.as_ref()).map(|dt| {
                                super::elaborate::is_type_signed_resolved(
                                    dt,
                                    &self.module.typedef_types,
                                )
                            })
                        })
                        .or_else(|| {
                            self.get_expr_type_name(expr)
                                .and_then(|name| self.concrete_type_signed(&name))
                        })
                });
                if hint.is_none() && h.path.len() >= 2 {
                    return self
                        .member_signed_hint(expr)
                        .or_else(|| self.constant_value(expr).map(|v| v.is_signed));
                }
                hint
            }
            ExprKind::MemberAccess(_) => self
                .package_constant(expr, None)
                .map(|v| v.is_signed)
                .or_else(|| self.member_signed_hint(expr))
                .or_else(|| {
                    self.get_expr_type_name(expr)
                        .and_then(|name| self.concrete_type_signed(&name))
                }),
            ExprKind::Index { .. } => {
                let mut root = expr;
                let mut indices = 0;
                loop {
                    match &root.kind {
                        ExprKind::Index { expr, .. } => {
                            indices += 1;
                            root = expr;
                        }
                        ExprKind::Paren(inner) => root = inner,
                        _ => break,
                    }
                }
                let ExprKind::Ident(h) = &root.kind else {
                    return None;
                };
                if let Some(n) = self.frame_bound_bare_name(h) {
                    // §7.4.1: an element of a named signed type.
                    if self.packed_named_signed_types
                        && self.frame_named_signed_depth(n) == Some(indices)
                    {
                        return Some(true);
                    }
                    // §11.8.1. A select into a plain packed frame variable
                    // is unsigned, including a normalized [W-1:0] formal.
                    if self.frame_vector_range(n).is_some()
                        && !self.module.unpacked_decl_dims.contains_key(n)
                    {
                        return Some(false);
                    }
                    return self
                        .get_expr_type_name(expr)
                        .and_then(|name| self.concrete_type_signed(&name));
                }
                let name = self.resolve_hier_name(h);
                let unpacked = if let Some((dims, _)) = self.array_nd_opt(name.as_ref()) {
                    dims.len()
                } else if self.has_array_2d(name.as_ref()) {
                    2
                } else {
                    usize::from(
                        self.has_array_entry(name.as_ref())
                            || self.has_dynamic_array(name.as_ref())
                            || self.has_queue_var(name.as_ref())
                            || self.is_associative_array(name.as_ref()),
                    )
                };
                if self.declared_signed_select_depth(name.as_ref()) == Some(indices) {
                    // §7.4.1: an element of a named signed type.
                    return Some(true);
                }
                if indices > unpacked {
                    // More indices can enter a nested queue or associative
                    // row. Only a known scalar signal proves a packed select;
                    // unknown class/local storage must retain its own type.
                    if unpacked != 0 {
                        return None;
                    }
                    // §6.16.3. A string character is a signed byte, not
                    // an unsigned bit of a packed vector.
                    if self.declared_name_is_string(&name) {
                        return Some(indices == 1);
                    }
                    return (self.module.signals.contains_key(name.as_ref())
                        || self.signal_name_to_id.contains_key(name.as_ref()))
                        .then_some(false);
                }
                self.module.var_decl_types.get(name.as_ref()).map(|dt| {
                    super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
                })
            }
            // §11.8.1, §16.10: a signal, local variable or kept operand an
            // assertion reads through its marker has the sign of what it reads.
            ExprKind::SystemCall(call) if call.name == SVA_SIG_MARKER => {
                self.sva_sig_signed(&call.args)
            }
            // §16.9.3: `$sampled` and `$past` return a value of the type of
            // their first argument.
            ExprKind::SystemCall(call) if matches!(call.name.as_str(), "$sampled" | "$past") => {
                call.args
                    .first()
                    .and_then(|a| super::elaborate::expression_signedness(a, self))
            }
            // §16.9.3, §20.9: the value-change functions, `$onehot`,
            // `$onehot0` and `$isunknown` return a 1-bit unsigned value, and
            // `$countones` an `int`.
            ExprKind::SystemCall(call)
                if matches!(
                    call.name.as_str(),
                    "$rose"
                        | "$fell"
                        | "$stable"
                        | "$changed"
                        | "$onehot"
                        | "$onehot0"
                        | "$isunknown"
                ) =>
            {
                Some(false)
            }
            ExprKind::SystemCall(call) if call.name == "$countones" => Some(true),
            // §6.24.1: a size cast keeps the sign of its operand.
            ExprKind::SystemCall(call) if call.name == "$__xz_size_cast" => call
                .args
                .get(1)
                .and_then(|a| super::elaborate::expression_signedness(a, self)),
            ExprKind::SystemCall(call)
                if matches!(call.name.as_str(), "$__xz_type_cast" | "$__xz_named_cast") =>
            {
                self.cast_target_signed(&call.name, &call.args)
            }
            ExprKind::Call(bx_call) => { let func = &bx_call.func; self.call_return_type(func).map(|dt| {
                super::elaborate::is_type_signed_resolved(&dt, &self.module.typedef_types)
            }) },
            _ => self
                .get_expr_type_name(expr)
                .and_then(|name| self.concrete_type_signed(&name)),
        }
    }

    /// Engine-specific §11.8.2 leaf self-determined width. Reaches the
    /// simulator's leaf-width logic (`leaf_lrm_self_width`) directly — NOT
    /// `lrm_self_width`, which would re-enter the oracle and loop forever on
    /// this very hook.
    fn leaf_width_opt(&mut self, expr: &Expression) -> Option<u32> {
        self.leaf_lrm_self_width(expr)
    }
}
