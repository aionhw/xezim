//! `$bits` of a class-typed operand (§20.6.2).
//!
//! §20.6.2 sizes its operand as a bit stream and defers to §6.24.3 for the
//! legal types; §6.24.3 makes a class of bit-stream types a bit-stream type,
//! and §11.4.14.1 streams a class handle as the data members of the object it
//! references, in declaration order with the base class members first, not as
//! the handle itself (§8.4 gives a handle no bit representation). A null
//! handle contributes nothing. So `$bits` of a class handle is the size of
//! the referenced object's data members, and `$bits` of a class TYPE (a class
//! name, a typedef of one, a specialization, a type parameter bound to one) is
//! that of an object of the class whose handle and dynamically sized members
//! are still null or empty — the only sizes the type itself fixes.

use super::*;

/// Slots of `Simulator::class_bits_plain` (a power of two).
pub(super) const PLAIN_BITS_SLOTS: usize = 1024;

impl Simulator {
    /// The class (and specialization signature) a type name denotes: a class
    /// name, a `Base#(args)` text, a typedef of either, or a type parameter
    /// bound to one of them. `None` for any other type.
    fn class_of_type_text(&self, name: &str) -> Option<(String, Option<String>)> {
        let bound = self.resolve_type_param_binding(name);
        let t = bound.as_deref().unwrap_or(name).trim();
        if self.module.classes.contains_key(t) {
            return Some((t.to_string(), None));
        }
        if let Some((b, sig)) = self
            .extract_spec_from_string(t)
            .or_else(|| self.resolve_typedef_spec(t))
        {
            return Some((b, Some(sig)));
        }
        self.resolve_simple_typedef_class(t)
            .filter(|c| self.module.classes.contains_key(c.as_str()))
            .map(|c| (c, None))
    }

    /// Whether a bare identifier is a variable or property in scope (it then
    /// is an expression operand, not a type operand).
    fn bits_ident_is_value(&self, hier: &HierarchicalIdentifier) -> bool {
        let name = self.resolve_hier_name(hier);
        self.signal_name_to_id.contains_key(name.as_ref())
            || self
                .local_stack
                .iter()
                .rev()
                .any(|m| m.contains_key(&*name))
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .is_some_and(|h| self.class_prop_declarer(h, &name).is_some())
            || self
                .get_expr_type_name(&Expression::new(
                    ExprKind::Ident(Box::new(hier.clone())),
                    crate::ast::Span::dummy(),
                ))
                .is_some()
    }

    /// §20.6.2: `$bits` of a class-typed operand or of an associative array
    /// or collection of collections, or `None` for any other operand, which
    /// keeps the general `$bits` path. `stable` says `arg` is the design's own
    /// expression, not a temporary: an operand found to be neither, from its
    /// declaration alone, is then kept by its address and not examined again.
    pub(super) fn special_bits_operand(&mut self, arg: &Expression, stable: bool) -> Option<u64> {
        let key = arg as *const Expression as usize;
        let ExprKind::Ident(hier) = &arg.kind else {
            return self
                .class_bits_operand(arg, &mut false)
                .or_else(|| self.dyn_aggregate_bits(arg))
                .or_else(|| self.struct_member_bits(arg));
        };
        let seg = hier.path.first()?;
        let entry = (key, seg.name.name.as_ptr() as usize, seg.name.name.len());
        let slot = (key >> 4) & (PLAIN_BITS_SLOTS - 1);
        if stable && self.class_bits_plain.get(slot) == Some(&entry) {
            return None;
        }
        let mut plain = false;
        if let Some(bits) = self.class_bits_operand(arg, &mut plain) {
            return Some(bits);
        }
        if let Some(bits) = self.dyn_aggregate_bits(arg) {
            return Some(bits);
        }
        if let Some(bits) = self.struct_member_bits(arg) {
            return Some(bits);
        }
        if stable
            && plain
            && let Some(s) = self.class_bits_plain.get_mut(slot)
        {
            *s = entry;
        }
        None
    }

    /// §20.6.2, §6.24.3: `$bits` of an unpacked struct with dynamically
    /// sized members is the size of what it holds now, as its bit
    /// stream packs it; `None` for any other operand.
    fn struct_member_bits(&mut self, arg: &Expression) -> Option<u64> {
        if !self.design_has_unpacked_structs() {
            return None;
        }
        let (_, su) = self.stream_struct_operand(arg)?;
        self.struct_streams_member_wise(&su, 0)
            .then(|| u64::from(self.struct_member_stream_packed(arg, &su).width))
    }

    /// §20.6.2: `$bits` of a class-typed operand, or `None` when `arg` is
    /// not class-typed. See the module documentation. `plain` is set when the
    /// operand's declaration alone shows it is no class handle.
    pub(super) fn class_bits_operand(&mut self, arg: &Expression, plain: &mut bool) -> Option<u64> {
        if self.module.classes.is_empty() {
            *plain = true;
            return None;
        }
        // The common operand, a bare property of `this` or a module variable,
        // is decided from its declaration alone: only a type name can be a
        // class.
        if let ExprKind::Ident(hier) = &arg.kind
            && hier.root.is_none()
            && hier.path.len() == 1
            && hier.path[0].selects.is_empty()
        {
            let n = hier.path[0].name.name.as_str();
            let local = self.frame_declares(n);
            if !local
                && let Some(this) = self.this_stack.last().copied().flatten()
                && let Some(cd) = self.class_prop_declarer(this, n)
            {
                let type_name = cd.properties.get(n).and_then(|s| s.type_name.clone());
                if type_name.is_none() || self.prop_handle_class(this, n).is_none() {
                    // Plain, or a type name that is no class and no class
                    // parameter: the answer holds for every evaluation.
                    *plain = type_name
                        .as_ref()
                        .is_none_or(|t| !cd.type_param_names.iter().any(|p| p == t.as_str()));
                    return None;
                }
                let handle = self.eval_handle_expr(arg).or_else(|| {
                    self.eval_expr(arg)
                        .to_u64()
                        .and_then(|h| usize::try_from(h).ok())
                })?;
                let mut seen = Vec::new();
                return Some(self.object_stream_bits(arg, handle, &mut seen));
            }
            if !local
                && let Some(id) = self
                    .signal_name_to_id
                    .get(self.resolve_hier_name(hier).as_ref())
                && !self.signal_type_names.contains_key(id)
            {
                *plain = true;
                return None;
            }
        }
        // A TYPE operand.
        let type_name = match &arg.kind {
            ExprKind::TypeLiteral(dt) => match dt.as_ref() {
                DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    ..
                } if dimensions.is_empty() && type_args.is_empty() && !name.has_scope() => {
                    Some(name.name.name.clone())
                }
                _ => None,
            },
            ExprKind::Ident(hier)
                if hier.root.is_none()
                    && hier.path.len() == 1
                    && hier.path[0].selects.is_empty()
                    && !self.bits_ident_is_value(hier) =>
            {
                Some(hier.path[0].name.name.clone())
            }
            ExprKind::Specialization(bx_specialization) => {let (base, type_args_text) = (&bx_specialization.base, &bx_specialization.type_args_text);
                let b = self.expr_type_leaf_name(base);
                return self
                    .module
                    .classes
                    .contains_key(b.as_str())
                    .then(|| self.class_type_stream_bits(&b, Some(type_args_text)));
            }
            _ => None,
        };
        if let Some(t) = type_name {
            let (base, sig) = self.class_of_type_text(&t)?;
            return Some(self.class_type_stream_bits(&base, sig.as_deref()));
        }
        // An EXPRESSION operand: a class-typed variable, property or `this`.
        if !matches!(
            arg.kind,
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::This
        ) {
            return None;
        }
        if !matches!(arg.kind, ExprKind::This) && !self.operand_is_class_handle(arg) {
            return None;
        }
        let handle = self.eval_handle_expr(arg).or_else(|| {
            self.eval_expr(arg)
                .to_u64()
                .and_then(|h| usize::try_from(h).ok())
        })?;
        let mut seen = Vec::new();
        Some(self.object_stream_bits(arg, handle, &mut seen))
    }

    /// Whether a frame of the running subroutine or block declares `name`
    /// (the frames `local_class_type_of` reads).
    pub(super) fn frame_declares(&self, name: &str) -> bool {
        let frames = match self.method_local_base.last() {
            Some(&base) => self.local_stack.get(base..).unwrap_or(&[]),
            None => &self.local_stack[..],
        };
        frames.iter().any(|m| m.contains_key(name))
    }

    /// The class or typedef name the innermost frame that declares local
    /// `name` gives it: an outer frame's same-named local (a forked block's
    /// parent) does not count.
    fn declaring_frame_type_of(&self, name: &str) -> Option<String> {
        let base = self.method_local_base.last().copied().unwrap_or(0);
        let i = (base..self.local_stack.len())
            .rev()
            .find(|&i| self.local_stack[i].contains_key(name))?;
        match self.local_type_stack.get(i) {
            Some((classes, typedefs)) => classes
                .get(name)
                .cloned()
                .or_else(|| typedefs.get(name).filter(|t| !t.is_empty()).cloned()),
            None => self.local_class_type_of(name),
        }
    }

    /// Whether a variable or property operand is declared with a class type.
    /// A property's type is read from the class that declares it.
    pub(super) fn operand_is_class_handle(&mut self, arg: &Expression) -> bool {
        // A local of the running subroutine or block is what its own frame
        // declares; a name-keyed table shared by every subroutine may hold
        // another subroutine's same-named local.
        if let ExprKind::Ident(h) = &arg.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self.frame_declares(&h.path[0].name.name)
        {
            let n = h.path[0].name.name.as_str();
            return self
                .declaring_frame_type_of(n)
                .is_some_and(|t| self.class_of_type_text(&t).is_some());
        }
        // A design variable declared without a type name is no handle.
        if let ExprKind::Ident(h) = &arg.kind
            && h.root.is_none()
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
            && self.this_stack.last().copied().flatten().is_none()
            && let Some(id) = self
                .signal_name_to_id
                .get(self.resolve_hier_name(h).as_ref())
            && !self.signal_type_names.contains_key(id)
        {
            return false;
        }
        let prop = match &arg.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => {
                let n = &h.path[0].name.name;
                match self.this_stack.last().copied().flatten() {
                    Some(this) if h.path[0].selects.is_empty() => {
                        self.class_prop_declarer(this, n).map(|_| (this, n.clone()))
                    }
                    _ => None,
                }
            }
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                self.class_prop_receiver(arg)
            }
            ExprKind::MemberAccess(_bx_member_access) => { self.class_prop_receiver(arg) },
            _ => return false,
        };
        if let Some((h, p)) = prop {
            return self.prop_handle_class(h, &p).is_some();
        }
        matches!(&arg.kind, ExprKind::Ident(_))
            && self
                .get_expr_type_name(arg)
                .is_some_and(|t| self.class_of_type_text(&t).is_some())
    }

    /// The class (and specialization) property `p` of object `h` is declared
    /// with: a class, a type parameter bound to one, or a typedef of one.
    fn prop_handle_class(&self, h: usize, p: &str) -> Option<(String, Option<String>)> {
        let cd = self.class_prop_declarer(h, p)?;
        let t = cd.properties.get(p)?.type_name.clone()?;
        let t = t.as_str();
        if self.module.classes.contains_key(t) {
            return Some((t.to_string(), None));
        }
        if cd.type_param_names.iter().any(|n| n == t) {
            let b = self.obj_type_param(h, &cd.name, t)?;
            return self.class_of_type_text(&b);
        }
        // A typedef of the declaring class names its own target.
        if let Some(dt) = cd.typedef_targets.get(t) {
            return match dt {
                DataType::TypeReference {
                    name,
                    dimensions,
                    type_args,
                    ..
                } if dimensions.is_empty() && type_args.is_empty() => {
                    self.class_of_type_text(&name.name.name)
                }
                _ => None,
            };
        }
        self.class_of_type_text(t)
    }

    /// The class chain of `cls`, base class first.
    fn class_chain_base_first(
        &self,
        cls: &str,
    ) -> Vec<std::sync::Arc<super::elaborate::ElaboratedClass>> {
        let mut chain = Vec::new();
        let mut cur = Some(cls.to_string());
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            if chain.len() == 64 {
                break;
            }
            cur = cd.extends.clone();
            chain.push(cd.clone());
        }
        chain.reverse();
        chain
    }

    /// The data members of `cd` that an object streams (§11.4.14.1): every
    /// property but statics, class parameters and class-body constants.
    fn streamed_members(cd: &super::elaborate::ElaboratedClass) -> impl Iterator<Item = &String> {
        cd.property_order.iter().filter(move |p| {
            !cd.static_properties.contains(*p)
                && !cd.param_order.contains(*p)
                && !cd.param_defaults.iter().any(|(n, _)| n == *p)
                && cd.properties.contains_key(*p)
        })
    }

    /// Whether member `p` of `cd` is sized only by an object: a class or
    /// covergroup handle, a virtual interface, a string or a dynamically
    /// sized array.
    fn member_sized_by_object(&self, cd: &super::elaborate::ElaboratedClass, p: &str) -> bool {
        let sig = &cd.properties[p];
        let handle_typed = sig.type_name.as_ref().is_some_and(|t| {
            self.module.classes.contains_key(t.as_str())
                || self.module.covergroups.contains_key(t.as_str())
        });
        handle_typed
            || cd.string_properties.contains(p)
            || cd.virtual_iface_properties.contains_key(p)
            || cd.queue_property_names.contains(p)
            || cd.queue_properties.contains_key(p)
            || cd.assoc_properties.contains_key(p)
            || cd.array_of_coll_properties.contains_key(p)
            || cd.dynamic_assoc_properties.contains_key(p)
            || cd.dynamic_tail_properties.contains_key(p)
    }

    /// `$bits` of the class TYPE `cls` (specialized by `sig`): the data
    /// members of an object of it whose handles and dynamically sized
    /// members are null or empty, which stream nothing (§11.4.14.1, §20.6.2).
    pub(super) fn class_type_stream_bits(&mut self, cls: &str, sig: Option<&str>) -> u64 {
        let saved = sig.map(|s| {
            std::mem::replace(
                &mut self.current_spec,
                Some((cls.to_string(), s.to_string())),
            )
        });
        let mut total = 0u64;
        for cd in self.class_chain_base_first(cls) {
            for p in Self::streamed_members(&cd) {
                if self.member_sized_by_object(&cd, p) {
                    continue;
                }
                total = total.saturating_add(self.type_member_bits(&cd, p));
            }
        }
        if let Some(prev) = saved {
            self.current_spec = prev;
        }
        total
    }

    /// The bits one fixed-size member `p` of `cd` holds, for the type form.
    fn type_member_bits(&mut self, cd: &super::elaborate::ElaboratedClass, p: &str) -> u64 {
        let sig = &cd.properties[p];
        let count: u64 = if let Some(&(lo, hi, _)) = cd.array_properties.get(p) {
            (hi - lo).unsigned_abs() + 1
        } else if let Some((shape, _)) = cd.array_nd_properties.get(p) {
            shape
                .iter()
                .map(|(l, h)| (h - l).unsigned_abs() + 1)
                .product()
        } else {
            1
        };
        let elem = if let Some(&(_, _, ew)) = cd.array_properties.get(p) {
            u64::from(ew)
        } else if let Some((_, ew)) = cd.array_nd_properties.get(p) {
            u64::from(*ew)
        } else if sig.is_real {
            64
        } else if let Some(t) = sig
            .type_name
            .as_ref()
            .filter(|t| cd.type_param_names.iter().any(|n| n == t.as_str()))
        {
            // §8.25: a member typed by a TYPE parameter is sized by the
            // binding; one bound to a class is a handle and streams nothing.
            match self.resolve_type_param_binding(t) {
                Some(b) if self.class_of_type_text(&b).is_some() || b == "string" => 0,
                Some(b) if matches!(b.as_str(), "real" | "realtime") => 64,
                Some(b) if b == "shortreal" => 32,
                Some(b) => self
                    .concrete_type_width(&b)
                    .map_or(u64::from(sig.width), u64::from),
                None => u64::from(sig.width),
            }
        } else if self.current_spec.is_some()
            && let Some(dt) = cd.property_types.get(p).cloned()
            && let Some(w) = self.bound_type_param_width(&dt).or_else(|| {
                let spec = self.class_spec_value_params();
                let params = self.spec_param_env(&spec);
                let w = super::elaborate::resolve_type_width_env(
                    &dt,
                    Some(&params),
                    Some(&self.module.typedefs),
                );
                (w > 0).then_some(w)
            })
        {
            u64::from(w)
        } else {
            u64::from(sig.width)
        };
        elem.saturating_mul(count)
    }

    /// `expr.p` as the parser spells it: a dotted name extends its path.
    fn member_of_expr(expr: &Expression, p: &str) -> Expression {
        let id = crate::ast::Identifier {
            name: p.to_string(),
            span: expr.span,
        };
        if let ExprKind::Ident(h) = &expr.kind
            && h.path.last().is_some_and(|s| s.selects.is_empty())
        {
            let mut path = h.path.clone();
            path.push(crate::ast::expr::HierPathSegment {
                name: id,
                selects: Vec::new(),
                scoped: false,
            });
            let hier = HierarchicalIdentifier {
                root: h.root.clone(),
                module_scoped: h.module_scoped,
                path,
                span: h.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            };
            return Expression::new(ExprKind::Ident(Box::new(hier)), expr.span);
        }
        Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(expr.clone()),
                member: id,
                scoped: false,
            })),
            expr.span,
        )
    }

    /// `$bits` of the object `handle` that `expr` reads: the bit-stream size
    /// of its data members, base class first (§11.4.14.1); 0 for null, and
    /// 0 for an object met again inside its own stream (a cycle, which the LRM leaves
    /// undefined). Each member is sized as `$bits(expr.member)` is, so a
    /// string, queue or dynamic array counts its current contents.
    fn object_stream_bits(
        &mut self,
        expr: &Expression,
        handle: usize,
        seen: &mut Vec<usize>,
    ) -> u64 {
        if handle == 0 || seen.contains(&handle) || seen.len() >= 64 {
            return 0;
        }
        let Some(cls) = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.clone())
        else {
            return 0;
        };
        seen.push(handle);
        let mut total = 0u64;
        for cd in self.class_chain_base_first(&cls) {
            for p in Self::streamed_members(&cd) {
                let member = Self::member_of_expr(expr, p);
                let handle_typed = cd.properties[p.as_str()]
                    .type_name
                    .as_ref()
                    .is_some_and(|t| self.module.covergroups.contains_key(t.as_str()))
                    || self.prop_handle_class(handle, p).is_some();
                let bits = if handle_typed {
                    match self.member_handle(handle, p) {
                        Some(h) => self.object_stream_bits(&member, h, seen),
                        None => 0,
                    }
                } else if cd.virtual_iface_properties.contains_key(p.as_str()) {
                    0
                } else {
                    let call = Expression::new(
                        ExprKind::SystemCall(Box::new(SystemCallData {
                            name: "$bits".to_string(),
                            args: vec![member],
                        })),
                        expr.span,
                    );
                    self.eval_expr(&call).to_u64().unwrap_or(0)
                };
                total = total.saturating_add(bits);
            }
        }
        seen.pop();
        total
    }

    /// §11.4.14.1: the operands of a stream with each class handle replaced
    /// by the data members of its object, base class members first and in
    /// declaration order (a member that is itself a handle is replaced the
    /// same way); a null handle streams nothing, and an object met again
    /// inside its own stream (a cycle, whose result the LRM leaves undefined)
    /// streams nothing there. `None` when no operand is a class handle.
    pub(super) fn expand_class_stream_operands(
        &mut self,
        exprs: &[Expression],
    ) -> Option<Vec<Expression>> {
        if self.module.classes.is_empty() {
            return None;
        }
        if !exprs.iter().any(|e| self.stream_operand_is_handle(e)) {
            return None;
        }
        let mut out = Vec::new();
        let mut seen = Vec::new();
        for e in exprs {
            self.push_stream_operand(e, &mut out, &mut seen, 0);
        }
        Some(out)
    }

    /// Whether stream operand `e` is a class handle. A bare property or
    /// design variable declared without a type name never is; that answer is
    /// kept by the operand's address (tagged apart from the `$bits` answers)
    /// so a stream evaluated again does not look again.
    fn stream_operand_is_handle(&mut self, e: &Expression) -> bool {
        const STREAM_TAG: usize = 1 << (usize::BITS - 1);
        match &e.kind {
            ExprKind::This => true,
            ExprKind::Ident(h)
                if h.root.is_none() && h.path.len() == 1 && h.path[0].selects.is_empty() =>
            {
                let key = e as *const Expression as usize;
                let n = h.path[0].name.name.as_str();
                let entry = (key, n.as_ptr() as usize, n.len() | STREAM_TAG);
                let slot = (key >> 4) & (PLAIN_BITS_SLOTS - 1);
                if self.class_bits_plain.get(slot) == Some(&entry) {
                    return false;
                }
                if self.operand_is_class_handle(e) {
                    return true;
                }
                let local = self.frame_declares(n);
                let untyped = !local
                    && match self.this_stack.last().copied().flatten() {
                        Some(this) => self.class_prop_declarer(this, n).is_some_and(|cd| {
                            cd.properties.get(n).is_some_and(|s| s.type_name.is_none())
                        }),
                        None => self
                            .signal_name_to_id
                            .get(self.resolve_hier_name(h).as_ref())
                            .is_some_and(|id| !self.signal_type_names.contains_key(id)),
                    };
                if untyped && let Some(s) = self.class_bits_plain.get_mut(slot) {
                    *s = entry;
                }
                false
            }
            ExprKind::Ident(_) => self.operand_is_class_handle(e),
            ExprKind::MemberAccess(_bx_member_access1) => self.operand_is_class_handle(e),
            _ => false,
        }
    }

    fn push_stream_operand(
        &mut self,
        e: &Expression,
        out: &mut Vec<Expression>,
        seen: &mut Vec<usize>,
        depth: usize,
    ) {
        let handle_typed = match &e.kind {
            ExprKind::This => true,
            ExprKind::Ident(_) => self.operand_is_class_handle(e),
            ExprKind::MemberAccess(_bx_member_access2) => self.operand_is_class_handle(e),
            _ => false,
        };
        if !handle_typed {
            out.push(e.clone());
            return;
        }
        let handle = self.eval_handle_expr(e).or_else(|| {
            self.eval_expr(e)
                .to_u64()
                .and_then(|h| usize::try_from(h).ok())
        });
        let Some(handle) = handle.filter(|&h| h != 0) else {
            return;
        };
        if seen.contains(&handle) || depth >= 64 {
            return;
        }
        let Some(cls) = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.clone())
        else {
            return;
        };
        seen.push(handle);
        for cd in self.class_chain_base_first(&cls) {
            for p in Self::streamed_members(&cd) {
                if cd.virtual_iface_properties.contains_key(p.as_str()) {
                    continue;
                }
                let member = Self::member_of_expr(e, p);
                self.push_stream_operand(&member, out, seen, depth + 1);
            }
        }
        seen.pop();
    }
}
