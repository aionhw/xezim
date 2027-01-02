//! Simulator aggregate members.

use super::*;

impl Simulator {
    #[cold]
    #[inline(never)]
    pub(super) fn init_struct_coll_member_names(&self) -> &HashSet<String> {
        self.struct_coll_member_prop_names.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            let mut work: Vec<DataType> = Vec::new();
            for cd in self.module.classes.values() {
                work.extend(cd.property_types.values().cloned());
            }
            work.extend(self.module.typedef_types.values().cloned());
            // Inline struct types of module / package / local variables
            // (`struct { int q[$]; } s;`) appear in no typedef table. Only
            // the unpacked-struct ones can contribute.
            for dt in self.module.var_decl_types.values() {
                if matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if !su.packed) {
                    work.push(dt.clone());
                }
            }
            let mut budget = 65536usize;
            while let Some(dt) = work.pop() {
                if budget == 0 {
                    break;
                }
                budget -= 1;
                if let Some(su) = self.unpacked_struct_of(&dt) {
                    for m in &su.members {
                        for d in &m.declarators {
                            // §7.4.5: a fixed array OF collections
                            // (`T sp[4][$]`) names a collection per element.
                            if Self::coll_kind_of(&d.dimensions).is_some()
                                || d.dimensions.last().is_some_and(|l| {
                                    Self::coll_kind_of(std::slice::from_ref(l)).is_some()
                                })
                            {
                                set.insert(d.name.name.clone());
                            }
                        }
                        work.push(m.data_type.clone());
                    }
                }
            }
            let mask = set.iter().fold(0u64, |m, n| m | (1u64 << (n.len() & 63)));
            self.struct_coll_member_len_mask.set(mask);
            set
        })
    }

    /// The property name `class_prop_receiver` would resolve `e` to.
    pub(super) fn receiver_prop_name(e: &Expression) -> Option<&str> {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access) => { let member = &bx_member_access.member; Some(member.name.as_str()) },
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                h.path.last().map(|s| s.name.name.as_str())
            }
            _ => None,
        }
    }

    /// Could any receiver/property split of the member/index chain `e` name
    /// a struct property? Every candidate property is a member or segment
    /// name of the chain. A part-select (`obj.mem[hi:lo]`) peels like an
    /// index: the property sits below the trailing select.
    pub(super) fn chain_may_name_struct_prop(&self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access1) => {let (expr, member) = (&bx_member_access1.expr, &bx_member_access1.member);
                self.struct_prop_name_possible(&member.name)
                    || self.chain_may_name_struct_prop(expr)
            }
            ExprKind::Index { expr, .. } => {
                self.chain_may_name_struct_prop(expr)
             },
            ExprKind::RangeSelect(bx_range_select) => {let expr = &bx_range_select.expr;
                self.chain_may_name_struct_prop(expr)
             }
            ExprKind::Ident(h) => h
                .path
                .iter()
                .any(|s| self.struct_prop_name_possible(&s.name.name)),
            _ => false,
        }
    }

    /// Whether receiver `e` is a name, or a member or element of one, whose
    /// selects are literals or such names: no shape that calls a
    /// subroutine on the way (a call, a cast or replication of one, a
    /// conditional). A method called without parentheses (`C::mk.v`,
    /// §13.5.5) is spelled as a name and is not recognised here.
    fn receiver_calls_nothing(e: &Expression) -> bool {
        let plain = |x: &Expression| match &x.kind {
            ExprKind::Number(_) => true,
            ExprKind::Ident(_) => Self::receiver_calls_nothing(x),
            _ => false,
        };
        match &e.kind {
            ExprKind::Ident(h) => h.path.iter().all(|s| s.selects.iter().all(plain)),
            ExprKind::Paren(inner) => Self::receiver_calls_nothing(inner),
            ExprKind::MemberAccess(m) => Self::receiver_calls_nothing(&m.expr),
            ExprKind::Index { expr, index } => Self::receiver_calls_nothing(expr) && plain(index),
            _ => false,
        }
    }

    pub(super) fn class_prop_receiver(&mut self, base: &Expression) -> Option<(usize, String)> {
        // §8.4: every answer below is a live object handle: `this`, an
        // evaluated receiver that names a heap object, or a static
        // struct's holder (which `no_class_objects` counts). With no
        // object at all there is none, and a receiver of a plain shape
        // makes none on the way (a width probe asked this of every member
        // and element read).
        if self.no_class_objects() && Self::receiver_calls_nothing(base) {
            return None;
        }
        // §8.14: the declaration a hidden member's reference sees.
        if let Some(seen) = self.shadowed_rewrite(base) {
            return self.class_prop_receiver(&seen);
        }
        if let ExprKind::Ident(hier) = &base.kind
            && hier.path.len() > 2
            && let Some(h) = self.hier_parent_handle(hier)
        {
            return Some((h, hier.path.last()?.name.name.clone()));
        }
        if let Some((obj, prop)) = Self::split_trailing_member(base) {
            // §8.9: `Cls::prop` of a static struct names its shared store.
            if !self.static_struct_names.is_empty()
                && self.static_struct_names.contains(prop.as_str())
                && let ExprKind::Ident(oh) = &obj.kind
                && oh.path.len() == 1
                && oh.path[0].selects.is_empty()
                && self.module.classes.contains_key(&oh.path[0].name.name)
                && !self
                    .signal_name_to_id
                    .contains_key(oh.path[0].name.name.as_str())
                && !self
                    .local_stack
                    .last()
                    .is_some_and(|l| l.contains_key(&oh.path[0].name.name))
            {
                let cls = oh.path[0].name.name.clone();
                return self.static_struct_holder(&cls, &prop).map(|h| (h, prop));
            }
            // §8.25/§8.9: `C#(args)::s` / `alias_t::s` (a typedef of a
            // specialization) names THAT specialization's static struct.
            if !self.static_struct_names.is_empty()
                && self.static_struct_names.contains(prop.as_str())
            {
                let spec = match &obj.kind {
                    ExprKind::Specialization(_bx_specialization) => { self.resolve_call_spec_params(
                        Self::extract_call_spec(&obj),
                        &self.current_spec,
                    ) },
                    ExprKind::Ident(oh)
                        if oh.path.len() == 1
                            && oh.path[0].selects.is_empty()
                            && !self.module.classes.contains_key(&oh.path[0].name.name)
                            && !self
                                .local_stack
                                .last()
                                .is_some_and(|l| l.contains_key(&oh.path[0].name.name))
                            && self
                                .class_member_names()
                                .scope_prefixes
                                .contains(&oh.path[0].name.name) =>
                    {
                        self.scope_prefix_spec(&oh.path[0].name.name)
                    }
                    _ => None,
                };
                if let Some((base, sig)) = spec {
                    let saved = self.current_spec.replace((base.clone(), sig));
                    let h = self.static_struct_holder(&base, &prop);
                    self.current_spec = saved;
                    return h.map(|h| (h, prop));
                }
            }
            // §11.3.2: a receiver call held for this evaluation
            // (`get().s.lo`) is found by its own node, not by a copy.
            let recv = match &base.kind {
                ExprKind::MemberAccess(bx_member_access2) => &*bx_member_access2.expr,
                _ => &obj,
            };
            let h = self.eval_expr(recv).to_u64()? as usize;
            if h == 0 || self.heap.get(h).and_then(|o| o.as_ref()).is_none() {
                return None;
            }
            // §8.9: so does `obj.prop`.
            if !self.static_struct_names.is_empty()
                && self.static_struct_names.contains(prop.as_str())
            {
                let cls = self.heap.get(h)?.as_ref()?.class_name.to_string();
                if let Some(sh) = self.static_struct_holder(&cls, &prop) {
                    return Some((sh, prop));
                }
            }
            return Some((h, prop));
        }
        let ExprKind::Ident(h) = &base.kind else {
            return None;
        };
        if h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        // A local of the same name shadows the property (§8.10), a local
        // queue / dynamic / associative array (kept under its own storage
        // key, not in the frame) included.
        let nm = &h.path[0].name.name;
        if self.local_stack.last().is_some_and(|l| {
            l.contains_key(nm)
                // An unpacked-struct formal keeps only its leaves and a
                // `<name>.` marker in the frame (§13.5.2), and it hides a
                // same-named property just the same (§23.9).
                || (self.any_struct_formal_markers && l.contains_key(&format!("{nm}.")))
        }) || self.dyn_name_lookup(nm).is_some()
        {
            return None;
        }
        let this = self
            .this_stack
            .last()
            .copied()
            .flatten()
            .filter(|&h| h != 0);
        // §8.9: a static struct inside a method (a static one has no `this`).
        if !self.static_struct_names.is_empty() && self.static_struct_names.contains(nm.as_str()) {
            let cls = match this {
                Some(h) => self
                    .heap
                    .get(h)
                    .and_then(|o| o.as_ref())
                    .map(|i| i.class_name.to_string()),
                None => self.class_context_stack.last().cloned().flatten(),
            };
            if let Some(cls) = cls
                && let Some(sh) = self.static_struct_holder(&cls, nm)
            {
                return Some((sh, nm.clone()));
            }
        }
        let handle = this?;
        Some((handle, nm.clone()))
    }

    /// §8.9: the shared store of static property `prop` reached from class
    /// `start_class` when it is an UNPACKED struct (see
    /// `static_struct_holders`), created and seeded with its members' §6.8
    /// defaults on first use. `None` for any other property.
    pub(super) fn static_struct_holder(&mut self, start_class: &str, prop: &str) -> Option<usize> {
        let key = self.static_prop_key(start_class, prop)?;
        if let Some(&h) = self.static_struct_holders.get(&key) {
            // `usize::MAX`: the property is no unpacked struct.
            return (h != usize::MAX).then_some(h);
        }
        let su = (|| {
            let head = key.strip_suffix(prop)?.strip_suffix("::")?;
            let decl = head.split('#').next()?.to_string();
            let cd = self.module.classes.get(&decl)?.clone();
            // A static COLLECTION of structs (`static s_t q[$]`) keeps the
            // collection storage paths.
            if !cd.static_properties.contains(prop)
                || cd.static_collections.iter().any(|(n, ..)| n == prop)
                || cd.static_fixed_arrays.iter().any(|(n, ..)| n == prop)
                || cd.queue_properties.contains_key(prop)
                || cd.assoc_properties.contains_key(prop)
                || cd.array_properties.contains_key(prop)
                || cd.array_nd_properties.contains_key(prop)
            {
                return None;
            }
            let dt = self.class_prop_decl_type(&cd, prop)?.clone();
            match self.resolve_dt(&dt) {
                DataType::Struct(su) if Self::spreads_member_wise(&su) => Some((decl, su)),
                _ => None,
            }
        })();
        let Some((decl, su)) = su else {
            class_metadata!(self.static_struct_holders, insert(key, usize::MAX));
            return None;
        };
        // §8.25: a specialization's holder (`P#int::one`) remembers its
        // specialization, so its type-parameter members resolve.
        let spec = key
            .split_once("::")
            .and_then(|(head, _)| head.split_once('#'))
            .map(|(b, sig)| (b.to_string(), sig.to_string()));
        let mut inst = ClassInstance::shell(decl, String::new());
        inst.set_spec(spec);
        let h = self.heap.push(Some(Box::new(inst)));
        self.seed_class_struct_cells(h, prop, &su);
        class_metadata!(self.static_struct_holders, insert(key, h));
        Some(h)
    }

    /// §7.2, §8.9: run the initializer of the static unpacked struct `prop` of
    /// `class` as an assignment to its members. `false` for another property.
    pub(super) fn initialize_static_struct(
        &mut self,
        class: &str,
        prop: &str,
        init: &Expression,
    ) -> bool {
        if self.static_struct_holder(class, prop).is_none() {
            return false;
        }
        let lhs = super::property_initialization::prop_ident_expr(prop);
        let stmt = Statement::new(
            StatementKind::BlockingAssign {
                lvalue: lhs.clone(),
                rvalue: init.clone(),
            },
            init.span,
        );
        self.class_context_stack.push(Some(class.to_string()));
        self.this_stack.push(None);
        self.exec_stmt_blocking_assign(&stmt, &lhs, init);
        self.this_stack.pop();
        self.class_context_stack.pop();
        true
    }

    /// Create the store of every static unpacked-struct property up front,
    /// so `Cls::prop.m` resolves before any object exists.
    pub(super) fn init_static_struct_holders(&mut self) {
        let props: Vec<(String, String)> = self
            .module
            .classes
            .values()
            .flat_map(|cd| {
                cd.static_properties
                    .iter()
                    .map(|p| (cd.name.clone(), p.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (cls, prop) in props {
            let is_struct = self.module.classes.get(&cls).cloned().is_some_and(|cd| {
                !cd.static_collections.iter().any(|(n, ..)| *n == prop)
                    && !cd.static_fixed_arrays.iter().any(|(n, ..)| *n == prop)
                    && !cd.queue_properties.contains_key(&prop)
                    && !cd.assoc_properties.contains_key(&prop)
                    && !cd.array_properties.contains_key(&prop)
                    && !cd.array_nd_properties.contains_key(&prop)
                    && self.class_prop_decl_type(&cd, &prop).is_some_and(|dt| {
                    matches!(self.resolve_dt(dt), DataType::Struct(su) if Self::spreads_member_wise(&su))
                })
            });
            if !is_struct {
                continue;
            }
            class_metadata!(self.static_struct_names, insert(prop.clone()));
            if !self.class_is_parameterized(&cls) {
                let _ = self.static_struct_holder(&cls, &prop);
            }
        }
    }

    /// §7.4.1/§11.5.1: the declared (left, right) range of the class
    /// property a select's base names (`a`, `this.a`, `obj.a`) when that
    /// range is ascending or does not end at bit 0 (`logic [31:8] a`):
    /// select labels map relative to `right`. Class properties are not in the
    /// signal tables that give a module vector its declared range, so
    /// `a[31:16]` read bits 31..16 of the 24 stored ones.
    pub(super) fn class_prop_select_dim(&mut self, base: &Expression) -> Option<(i64, i64)> {
        if self.no_class_objects() {
            return None;
        }
        let (h, prop) = match self.class_prop_receiver(base) {
            Some(r) => r,
            // Inside a solve the receiver local of `obj.randomize() with
            // { obj.p[…] … }` is out of scope; it names the object being
            // randomized (`this`).
            None => {
                let (recv, prop) = Self::split_trailing_member(base)?;
                let rn = Self::plain_ident_name(&recv)?;
                if self.active_rand_receiver() != Some(rn.as_str()) {
                    return None;
                }
                (self.this_stack.last().copied().flatten()?, prop)
            }
        };
        let class = self.heap.get(h)?.as_ref()?.class_name.to_string();
        let key = (class, prop);
        if let Some(hit) = self.class_prop_dim_cache.borrow().get(&key) {
            return *hit;
        }
        let has_params = self.class_chain_has_value_params(&key.0)
            || self.class_chain_has_type_params(&key.0);
        let mut found: Option<(i64, i64)> = None;
        let mut cur = Some(key.0.clone());
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(cd) = self.module.classes.get(&cn) else {
                break;
            };
            if cd.properties.contains_key(&key.1) {
                if let Some(dt) = self.class_prop_decl_type(cd, &key.1) {
                    let mut owned_dt: Option<DataType> = None;
                    if let DataType::TypeReference {
                        name: tn,
                        dimensions,
                        ..
                    } = dt
                        && dimensions.is_empty()
                        && !tn.has_scope()
                        && cd.type_param_names.contains(&tn.name.name)
                        && let Some(bound) = self.class_prop_type_name(h, &key.1)
                    {
                        let trimmed = bound.trim();
                        if let Some(bt) = self.module.typedef_types.get(trimmed) {
                            owned_dt = Some(bt.clone());
                        } else if let Some((l, r)) =
                            super::class_state::vector_fragment_single_dim(trimmed)
                        {
                            if l < r || r != 0 {
                                found = Some((l, r));
                            }
                            break;
                        }
                    }
                    let dt = owned_dt.as_ref().unwrap_or(dt);
                    let dt =
                        super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
                    if let DataType::IntegerVector { dimensions, .. }
                    | DataType::Implicit { dimensions, .. } = dt
                    {
                        if let [crate::ast::types::PackedDimension::Range { left, right, .. }] =
                            dimensions.as_slice()
                        {
                            let top = self.instance_param_overlay(h);
                            let env = self.instance_param_env(&top);
                            let l = super::elaborate::const_eval_i64_with_params_env(
                                left,
                                Some(&env),
                            );
                            let r = super::elaborate::const_eval_i64_with_params_env(
                                right,
                                Some(&env),
                            );
                            if let (Some(l), Some(r)) = (l, r) {
                                if l < r || r != 0 {
                                    found = Some((l, r));
                                }
                            }
                        }
                    }
                }
                break;
            }
            cur = cd.extends.clone();
        }
        // A value or type parameter can bind differently per specialization:
        // cache only a class-chain answer that does not depend on one.
        if !has_params {
            self.class_prop_dim_cache.borrow_mut().insert(key, found);
        }
        found
    }

    /// Shared declared aggregate type, specialized only by immutable class type
    /// bindings (§8.25). Block-local typedefs invalidate the shared results
    /// through the type-table generation. Value parameters are deliberately
    /// NOT resolved here: dimensions use the accessing instance's values.
    pub(super) fn class_prop_struct(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<Rc<crate::ast::types::StructUnionType>> {
        if !self.struct_prop_name_possible(prop) {
            return None;
        }
        if self.aggregate_type_generation.get() != self.type_tables_gen {
            self.class_prop_struct_cache.borrow_mut().clear();
            self.class_packed_layout_cache.borrow_mut().clear();
            self.class_prop_struct_neg.borrow_mut().clear();
            self.aggregate_type_generation.set(self.type_tables_gen);
        }
        let inst = self.heap.get(handle)?.as_ref()?;
        let cached = |key: &str| {
            let cache = self.class_prop_struct_cache.borrow();
            let (_, props) = cache
                .get(key)?
                .iter()
                .find(|(bindings, _)| bindings == inst.type_bindings())?;
            props.get(prop).cloned()
        };
        if let Some(su) = cached(&inst.class_name) {
            return Some(su);
        }
        let owners = self.prop_owners(&inst.class_name);
        let mut scoped_key = None;
        let mut specialized = None;
        if let Some((_, cd)) = owners.get(prop)
            && Self::property_type_names_specialization(self.class_prop_decl_type(cd, prop))
            && !cd.assoc_properties.contains_key(prop)
            && !cd.queue_properties.contains_key(prop)
            && !cd.static_collections.iter().any(|(name, ..)| name == prop)
            && !cd.static_fixed_arrays.iter().any(|(name, ..)| name == prop)
        {
            scoped_key = inst.spec().map(|(_, sig)| format!("{}#({sig})", inst.class_name));
            if let Some(su) = scoped_key.as_deref().and_then(cached) {
                return Some(su);
            }
            if let Some(DataType::Struct(su)) = self.instance_scoped_property_type(cd, prop, inst) {
                specialized = Some(su);
            }
        }
        let su = Rc::new(match specialized {
            Some(su) => su,
            None => self.class_prop_struct_uncached(handle, prop)?,
        });
        let key = scoped_key.as_deref().unwrap_or(inst.class_name.as_str());
        self.aggregate_type_work[0].set(self.aggregate_type_work[0].get() + 1);
        let mut cache = self.class_prop_struct_cache.borrow_mut();
        let entries = cache.entry(key.to_string()).or_default();
        let index = entries
            .iter()
            .position(|(bindings, _)| bindings == inst.type_bindings())
            .unwrap_or_else(|| {
                entries.push((inst.type_bindings().clone(), HashMap::default()));
                entries.len() - 1
            });
        entries[index].1.insert(prop.to_string(), Rc::clone(&su));
        Some(su)
    }

    /// Resolve once for each concrete class/type-binding specialization.
    fn class_prop_struct_uncached(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<crate::ast::types::StructUnionType> {
        if !self.struct_prop_name_possible(prop) {
            return None;
        }
        // An ANONYMOUS inline struct property (`struct packed {..} s;`) has no
        // typedef name to look up, but its declared type is retained verbatim
        // in `property_types` — use it directly; whole-value access worked
        // while `s.f` read x without this.
        let class_name: &str = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .map(|i| i.class_name.as_str())
            .unwrap_or("");
        // The common answer for a scalar property is "not a struct"; it
        // depends only on the class chain and the name, so it is cached
        // per class. The walk below used to clone the class name per level
        // and allocate a cycle-guard set on every property access.
        //
        // EXCEPTION: a property whose declared type is a class TYPE
        // PARAMETER (`class pairi #(type T=int); T first;`) is NOT a
        // class-chain-only answer — whether it is an unpacked struct depends
        // on the CONCRETE type this instance bound to that parameter
        // (§8.25). All specializations of one class share the same
        // `class_name` (they differ only in `type_bindings`), so a negative
        // cached for one binding (e.g. `T->int`) would poison the other
        // (`T->struct s`) — `pairi#(int).first=5` then made `pairi#(s).first`
        // read x and an equality/`%p` fall apart. Such properties skip the
        // negative cache and re-resolve the concrete binding per instance.
        let is_type_param_prop = if class_name.is_empty() {
            false
        } else {
            let mut cur: Option<&str> = Some(class_name);
            let mut tp = false;
            let mut guard = 0;
            while let Some(cn) = cur {
                guard += 1;
                if guard > 64 {
                    break;
                }
                let Some(cd) = self.module.classes.get(cn) else {
                    break;
                };
                if cd.properties.contains_key(prop) {
                    tp = cd
                        .properties
                        .get(prop)
                        .and_then(|s| s.type_name.as_ref())
                        .is_some_and(|tn| cd.type_param_names.contains(tn));
                    break;
                }
                cur = cd.extends.as_deref();
            }
            tp
        };
        if !is_type_param_prop
            && !class_name.is_empty()
            && self
                .class_prop_struct_neg
                .borrow()
                .get(class_name)
                .is_some_and(|set| set.contains(prop))
        {
            return None;
        }
        if !class_name.is_empty() {
            let mut cur: Option<&str> = Some(class_name);
            let mut hops = 0usize;
            while let Some(cn) = cur {
                hops += 1;
                if hops > 64 {
                    break;
                }
                let cd = self.module.classes.get(cn)?;
                // A COLLECTION property (assoc/queue/array — incl. a STATIC
                // one, which elaboration gates out of the per-instance maps)
                // is NOT a scalar struct: its unpacked dimension indexes
                // first (§7.4.2). Answering the element type here routed
                // `ri_tab[key].scope = v` into the struct-leaf machinery —
                // stored on the instance, invisible to exists()/num()/
                // foreach. UVM's resource pool lost every scope that way, so
                // every uvm_config_db get silently missed (issue #113).
                // ASSOC/QUEUE collections (incl. statics, which store flat
                // globally) index their unpacked dimension through the
                // COLLECTION machinery. FIXED arrays of structs stay here:
                // their `[i]` element leaves are the struct machinery's job.
                if cd.assoc_properties.contains_key(prop)
                    || cd.queue_properties.contains_key(prop)
                    || cd.static_collections.iter().any(|(n, _, _)| n == prop)
                {
                    return None;
                }
                // A fixed-size STATIC array stores globally under its bare
                // name, so its `[i]` element leaves are NOT reachable through
                // the per-instance struct machinery either.
                if cd.static_fixed_arrays.iter().any(|(n, ..)| n == prop) {
                    return None;
                }
                if let Some(DataType::Struct(su)) = cd.property_types.get(prop) {
                    // §8.25: members typed by the class's type parameters
                    // take this object's bindings (`struct packed { T a; }`).
                    if !cd.type_param_names.is_empty()
                        && let Some(DataType::Struct(b)) = self
                            .bind_type_params_in(&DataType::Struct(su.clone()), &|n| {
                                self.obj_type_param(handle, cn, n)
                            })
                    {
                        return Some(b);
                    }
                    return Some(su.clone());
                }
                // §7.4.1: `cand_t [0:2] a` — a typedef'd packed struct with
                // packed dimensions written before the declarator — is a
                // packed array of structs; the dimensions are part of the
                // property's type (`packed_member_select` indexes them).
                // Resolving the typedef NAME alone lost them, so `a[i]` was
                // taken for a bit-select and `a[i].f` read 0 (#928).
                if let Some(dt @ DataType::TypeReference { dimensions, .. }) =
                    cd.property_types.get(prop)
                    && !dimensions.is_empty()
                    && let Some(su) = self.packed_struct_with_dims(dt)
                {
                    return Some(su.into_owned());
                }
                if cd.properties.contains_key(prop) {
                    // §6.18, §8.25: a packed struct typedef of the class (or
                    // an ancestor) is the class's own declaration, its
                    // members naming other typedefs of the class inlined
                    // (`inline_class_member_typedefs`); the design-wide
                    // table under the bare name has them as names, sized
                    // with the class's parameters unbound.
                    if let Some(DataType::Struct(su)) = self.class_prop_decl_type(cd, prop)
                        && su.packed
                    {
                        return Some(su.clone());
                    }
                    break;
                }
                cur = cd.extends.as_deref();
            }
        }
        let verdict = (|| {
            let tn = self.class_prop_type_name(handle, prop)?;
            let Some(dt) = self.module.typedef_types.get(tn.as_str()) else {
                // §8.25.1 (#1844): a type parameter bound to a type named
                // through a class specialization (`box#(5)::item_t`), whose
                // layout follows that specialization's parameters.
                if !(tn.contains('#') && tn.contains("::")) {
                    return None;
                }
                let dt = super::elaborate::specialized_class_scope_type_of_text(&tn, &self.module)?;
                return self.packed_struct_with_dims(&dt).map(|su| su.into_owned());
            };
            // `typedef cand_t [0:2] carr_t; carr_t a;` keeps the alias's
            // dimensions too (§6.20.2).
            self.packed_struct_with_dims(dt).map(|su| su.into_owned())
        })();
        // Don't record a negative for a TYPE-PARAMETER property: the verdict
        // depends on this instance's binding, and caching a `None` under the
        // (shared) class_name would poison sibling specializations that bound
        // the parameter to an actual struct.
        if verdict.is_none() && !class_name.is_empty() && !is_type_param_prop {
            self.class_prop_struct_neg
                .borrow_mut()
                .entry(class_name.to_string())
                .or_default()
                .insert(prop.to_string());
        }
        verdict
    }

    /// §8.25.1 (#1844): a type named through a class specialization in the
    /// object's own class's `extends` clause, written with that class's value
    /// parameters (`class d #(int Q) extends h1 #(box#(Q)::item_t)`), with
    /// this object's values in their place (`box#(7)::item_t`).
    fn own_params_in_scoped_type(
        &self,
        handle: usize,
        leaf: &super::elaborate::ElaboratedClass,
        b: String,
    ) -> String {
        let is_scoped = b.contains('#') && b.contains("::");
        let is_vec = b.contains('[') && b.contains(']');
        if !is_scoped && !is_vec {
            return b;
        }
        if is_scoped && leaf.param_order.is_empty() {
            return b;
        }
        let mut out = b.clone();
        for (name, v) in self.instance_value_params(handle) {
            if v.has_xz() || v.is_real || (is_scoped && !leaf.param_order.contains(&name)) {
                continue;
            }
            let Some(n) = v.to_i64() else {
                continue;
            };
            out = Self::replace_ident_token(&out, &name, &n.to_string());
        }
        if out == b {
            return b;
        }
        if is_scoped {
            self.fold_scoped_type_text(&out, &[]).unwrap_or(out)
        } else {
            self.fold_vector_frag_ranges(&out).unwrap_or(out)
        }
    }

    /// The CONCRETE type name a property's declared type denotes on this
    /// instance.
    ///
    /// For an ordinary property that is just its declared type name. For one
    /// typed by a class TYPE PARAMETER (`class C #(type T); T val;`) the
    /// declared name is the parameter, so resolve it through the bindings the
    /// object was constructed with (§8.25). Without this step a property
    /// declared `STRUCT_T st;` looked up the literal name `STRUCT_T` in the
    /// typedef table, missed, and read back x for every field even though the
    /// raw storage was correct.
    ///
    /// A parameter of an ANCESTOR (`class d extends comp_base #(byte)`, the
    /// property declared in `comp_base`) is bound by the `extends` clause, not
    /// by the object's own bindings, which only name the leaf class's
    /// parameters: carry it down the chain (`carried_type_binding`). Reading
    /// the leaf's bindings alone found nothing, so `T data` kept the width of
    /// `T`'s default type in every derived class (§8.25, §6.20.2).
    pub(super) fn class_prop_type_name(&self, handle: usize, prop: &str) -> Option<String> {
        let inst = self.heap.get(handle)?.as_ref()?;
        let (owner, prop) = prop
            .rsplit_once("::")
            .map_or((None, prop), |(owner, prop)| (Some(owner), prop));
        // The chain walked so far, on the stack: this runs on property
        // stores, and a heap Vec per call showed up in the UVM A/B.
        let first = self.module.classes.get(inst.class_name.as_str())?.as_ref();
        let mut buf: [&super::elaborate::ElaboratedClass; 32] = [first; 32];
        let mut n = 0usize;
        let mut cd = first;
        loop {
            buf[n] = cd;
            n += 1;
            let chain = &buf[..n];
            if owner.is_none_or(|owner| owner == cd.name)
                && let Some(sig) = cd.properties.get(prop)
            {
                let tn = sig.type_name.as_ref()?;
                if cd.type_param_names.iter().any(|t| t == tn) {
                    let k = chain.len() - 1;
                    if k > 0 {
                        if let Some(b) =
                            Self::carried_type_binding(inst.type_bindings(), chain, k, tn)
                        {
                            // A fragment naming a type parameter of the
                            // object's own class that the object leaves
                            // unbound stays unresolved, as before.
                            if inst.type_bindings().get(&b).is_none()
                                && chain[0].type_param_names.iter().any(|t| *t == b)
                            {
                                return None;
                            }
                            return Some(self.own_params_in_scoped_type(handle, chain[0], b));
                        }
                        // `extends comp_base` with the argument left out:
                        // the parameter's declared default (§6.20.2).
                        if let Some(b) = inst.type_bindings().get(tn.as_str()) {
                            return Some(b.clone());
                        }
                        return cd
                            .type_param_defaults
                            .iter()
                            .find(|(n, _)| n == tn)
                            .map(|(_, d)| d.trim().to_string())
                            .filter(|d| !d.is_empty() && !cd.type_param_names.contains(d));
                    }
                    return inst.type_bindings().get(tn.as_str()).cloned();
                }
                return Some(tn.to_string());
            }
            let e = cd.extends.as_deref()?;
            if n == buf.len() || chain.iter().any(|c| c.name == e) {
                return None;
            }
            cd = self.module.classes.get(e)?.as_ref();
        }
    }

    /// Width to clamp a value to when a property's concrete type is `name`.
    ///
    /// `None` means "do not clamp": a `string` is variable-length, a class
    /// handle is not an integral, a real is not bit-truncated, and a type we
    /// cannot resolve must keep the previous unclamped behavior rather than be
    /// truncated to a guess.
    pub(super) fn concrete_type_width(&self, name: &str) -> Option<u32> {
        if name == "string"
            || matches!(name, "real" | "realtime" | "shortreal")
            || self.module.classes.contains_key(name)
        {
            return None;
        }
        // The parser drops the packed range of a type ARGUMENT: `#(logic
        // [63:0])` reaches here as the bare name `logic`, indistinguishable
        // from a 1-bit `#(logic)`. Clamping to 1 would silently destroy 63
        // bits, so the vector keywords stay unclamped (exactly the old
        // behavior) while the self-describing atoms below are clamped.
        if matches!(name, "bit" | "logic" | "reg") {
            return None;
        }
        if let Some(w) = atom_type_keyword_width(name) {
            return Some(w);
        }
        // A vector argument that kept its literal range (`bit[5:0]`, the
        // form `extends C #(bit [5:0])` records).
        if let Some(w) = vector_fragment_width(name) {
            return Some(w);
        }
        if name.contains("#(")
            && name.contains("::")
            && let Some(w) =
                super::elaborate::specialized_class_scope_width_of_text(name, &self.module)
        {
            return Some(w).filter(|w| *w > 0);
        }
        if let Some(dt) = self.module.typedef_types.get(name) {
            let dt = Self::resolve_type_ref(dt, &self.module.typedef_types);
            if matches!(
                dt,
                DataType::Real { .. }
                    | DataType::Simple {
                        kind: crate::ast::types::SimpleType::String,
                        ..
                    }
            ) {
                return None;
            }
        }
        if let Some(&w) = self.module.typedefs.get(name) {
            return Some(w).filter(|w| *w > 0);
        }
        if let Some(dt) = self.module.typedef_types.get(name) {
            let dt = Self::resolve_type_ref(dt, &self.module.typedef_types);
            let w = resolve_type_width(
                &dt,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            );
            return Some(w).filter(|w| *w > 0);
        }
        None
    }

    /// §8.25, §13.4.1: the width of a function result typed by a type
    /// parameter bound to `name`: `concrete_type_width`, and one bit for
    /// `bit`, `logic` and `reg`. A binding with a range is written with it,
    /// as `logic[7:0]` or, where a bound is not a number, `logic[(W-1):0]`,
    /// which has no width here, so the result is not clipped.
    pub(super) fn type_param_result_width(&self, name: &str) -> Option<u32> {
        if matches!(name, "bit" | "logic" | "reg") {
            return Some(1);
        }
        self.concrete_type_width(name)
    }

    /// §8.25: the width of the type that the active object or specialization
    /// binds to the class type parameter `name`.
    pub(super) fn bound_type_name_width(&self, name: &str) -> Option<u32> {
        let bound = self.resolve_type_param_binding(name)?;
        self.concrete_type_width(bound.trim())
    }

    /// §8.25/§7.4.1: the width of a type naming a class TYPE PARAMETER that
    /// the active object or specialization binds (`T`, `T [1:0]`): the bound
    /// type's width times the packed dimensions written after it. `None`
    /// when `dt` is no such type or the binding has no clamp width.
    pub(super) fn bound_type_param_width(&self, dt: &DataType) -> Option<u32> {
        let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            ..
        } = dt
        else {
            return None;
        };
        if name.has_scope() || !type_args.is_empty() {
            return None;
        }
        let b = self.resolve_type_param_binding(&name.name.name)?;
        let base = self.concrete_type_width(b.trim())?;
        if dimensions.is_empty() {
            return Some(base);
        }
        let values: HashMap<String, Value> = match self.this_stack.last().copied().flatten() {
            Some(h) => self.instance_value_params(h).into_iter().collect(),
            None => HashMap::default(),
        };
        let params = self.instance_param_env(&values);
        let mut w = u64::from(base);
        for d in dimensions {
            let crate::ast::types::PackedDimension::Range { left, right, .. } = d else {
                return None;
            };
            let l = crate::elaborate::const_eval_i64_with_params_env(left, Some(&params))?;
            let r = crate::elaborate::const_eval_i64_with_params_env(right, Some(&params))?;
            w = w.checked_mul((l - r).unsigned_abs() + 1)?;
        }
        u32::try_from(w).ok()
    }

    /// Whether property `prop` of `cd` is a packed struct or union, or an
    /// enum, whose members name one of `cd`'s TYPE parameters (§8.25).
    pub(super) fn agg_names_type_param(cd: &super::elaborate::ElaboratedClass, prop: &str) -> bool {
        fn names(dt: &DataType, tps: &[String]) -> bool {
            match dt {
                DataType::TypeReference { name, .. } => {
                    !name.has_scope() && tps.contains(&name.name.name)
                }
                DataType::Struct(su) => su.members.iter().any(|m| names(&m.data_type, tps)),
                DataType::Enum(et) => et.base_type.as_deref().is_some_and(|b| names(b, tps)),
                _ => false,
            }
        }
        !cd.type_param_names.is_empty()
            && match cd.property_types.get(prop) {
                Some(dt @ DataType::Struct(su)) if su.packed => names(dt, &cd.type_param_names),
                Some(dt @ DataType::Enum(_)) => names(dt, &cd.type_param_names),
                _ => false,
            }
    }

    /// The type the object `handle` binds to type parameter `tp` of its
    /// class or of the ancestor `decl` (through the `extends` arguments).
    pub(super) fn obj_type_param(&self, handle: usize, decl: &str, tp: &str) -> Option<String> {
        let inst = self.heap.get(handle)?.as_ref()?;
        let first = self.module.classes.get(inst.class_name.as_str())?.as_ref();
        let mut buf: [&super::elaborate::ElaboratedClass; 32] = [first; 32];
        let mut n = 0usize;
        let mut cd = first;
        loop {
            buf[n] = cd;
            n += 1;
            if cd.name == decl {
                let k = n - 1;
                if k == 0 {
                    return inst.type_bindings().get(tp).cloned();
                }
                return Self::carried_type_binding(inst.type_bindings(), &buf[..n], k, tp)
                    .or_else(|| inst.type_bindings().get(tp).cloned());
            }
            let e = cd.extends.as_deref()?;
            if n == buf.len() {
                return None;
            }
            cd = self.module.classes.get(e)?.as_ref();
        }
    }

    /// §8.25: the data type a class TYPE parameter's binding `b` names: a
    /// built-in atom, a design typedef, or otherwise a vector of the bound
    /// width, signedness and value set. `None` for a binding that is no
    /// integral type this can size (a string, real or class handle).
    /// §8.25, §6.16, §6.12 (#1824): map a non-integral type-parameter binding
    /// (`string`, `real`, `shortreal`, `realtime`, or a typedef resolving to
    /// one) to its `DataType` for compiled-method local/formal lowering,
    /// leaving `bound_type_dt` untouched for callers that expect `None` on
    /// non-integral bindings.
    pub(super) fn bound_non_integral_dt(&self, b: &str) -> Option<DataType> {
        use crate::ast::types::{RealType, SimpleType};
        let t = b.trim();
        let sp = crate::ast::Span::dummy();
        match t {
            "string" => Some(DataType::Simple {
                kind: SimpleType::String,
                span: sp,
            }),
            "real" => Some(DataType::Real {
                kind: RealType::Real,
                span: sp,
            }),
            "shortreal" => Some(DataType::Real {
                kind: RealType::ShortReal,
                span: sp,
            }),
            "realtime" => Some(DataType::Real {
                kind: RealType::RealTime,
                span: sp,
            }),
            _ => {
                let dt = self.module.typedef_types.get(t)?;
                let resolved = Self::resolve_type_ref(dt, &self.module.typedef_types);
                match resolved {
                    DataType::Simple {
                        kind: SimpleType::String,
                        ..
                    }
                    | DataType::Real { .. } => Some(resolved),
                    _ => None,
                }
            }
        }
    }

    pub(super) fn bound_type_dt(&self, b: &str) -> Option<DataType> {
        use crate::ast::types::{IntegerAtomType as A, IntegerVectorType as V, Signing};
        let span = crate::ast::Span::dummy();
        let (base, signing) = if let Some(base) = b.strip_suffix(" unsigned") {
            (base.trim_end(), Some(Signing::Unsigned))
        } else if let Some(base) = b.strip_suffix(" signed") {
            (base.trim_end(), Some(Signing::Signed))
        } else {
            (b, None)
        };
        let atom = match base {
            "byte" => Some(A::Byte),
            "shortint" => Some(A::ShortInt),
            "int" => Some(A::Int),
            "longint" => Some(A::LongInt),
            "integer" => Some(A::Integer),
            "time" => Some(A::Time),
            _ => None,
        };
        if let Some(kind) = atom {
            return Some(DataType::IntegerAtom {
                kind,
                signing,
                span,
            });
        }
        if self.module.typedef_types.contains_key(b) {
            return Some(DataType::TypeReference {
                name: Box::new(crate::ast::types::TypeName {
                    scopes: Vec::new(),
                    name: crate::ast::Identifier {
                        name: b.to_string(),
                        span,
                    },
                    span,
                    bound: Default::default(),
                }),
                dimensions: Vec::new(),
                type_args: Vec::new(),
                span,
            });
        }
        // A flat width loses the stride and direction of each packed dimension.
        if b.matches('[').count() > 1
            && let Some(dt @ DataType::IntegerVector { .. }) = self.resolve_type_binding_dt(b)
        {
            return Some(dt);
        }
        let w = self.concrete_type_width(b)?;
        let num = |v: u32| {
            Box::new(Expression::new(
                ExprKind::Number(Box::new(crate::ast::expr::NumberLiteral::Integer {
                    size: None,
                    signed: false,
                    base: crate::ast::expr::NumberBase::Decimal,
                    value: v.to_string(),
                    cached_val: crate::ast::cache::LiteralCache::new(None),
                })),
                span,
            ))
        };
        Some(DataType::IntegerVector {
            kind: if self.concrete_type_two_state(b) {
                V::Bit
            } else {
                V::Logic
            },
            signing: self
                .concrete_type_signed(b)
                .unwrap_or(false)
                .then_some(Signing::Signed),
            dimensions: vec![crate::ast::types::PackedDimension::Range {
                left: num(w.saturating_sub(1)),
                right: num(0),
                span,
            }],
            span,
        })
    }

    /// §6.20.3/§8.25: the design typedef a class type parameter's binding
    /// `b` names (`p::pkt_t`), as a reference keeping its package scope so
    /// the members' widths read the package's parameters. A declaration
    /// written `T x;` takes its struct layout, member names and packed
    /// dimensions from it; the bare `T` names nothing in the design's type
    /// tables. `None` for a binding that is no design typedef (a built-in
    /// type is sized from the binding directly).
    pub(super) fn bound_typedef_dt(&self, b: &str) -> Option<DataType> {
        let b = b.trim();
        // §6.20.3: a literal multidimensional packed argument supplies
        // the same layout as a typedef naming that array.
        if b.matches('[').count() > 1 {
            return self.bound_type_dt(b);
        }
        if !self.module.typedef_types.contains_key(b) || self.module.classes.contains_key(b) {
            return None;
        }
        let span = crate::ast::Span::dummy();
        let mut parts: Vec<&str> = b.split("::").collect();
        let leaf = parts.pop()?;
        Some(DataType::TypeReference {
            name: Box::new(crate::ast::types::TypeName {
                scopes: parts
                    .into_iter()
                    .map(|s| crate::ast::types::TypeScope {
                        name: crate::ast::Identifier {
                            name: s.to_string(),
                            span,
                        },
                        type_args: Vec::new(),
                    })
                    .collect(),
                name: crate::ast::Identifier {
                    name: leaf.to_string(),
                    span,
                },
                span,
                bound: Default::default(),
            }),
            dimensions: Vec::new(),
            type_args: Vec::new(),
            span,
        })
    }

    /// §8.25/§7.2: a struct type whose members name a class TYPE parameter
    /// the active object or specialization binds, with those members bound
    /// (see `bind_type_params_in`). `None` for any other type, or outside a
    /// parameterized class.
    pub(super) fn struct_with_bound_members(&mut self, dt: &DataType) -> Option<DataType> {
        // Cheap reject first: this runs for every local declaration.
        if !matches!(dt, DataType::Struct(_)) || !self.in_parameterized_class() {
            return None;
        }
        self.bind_type_params_in(dt, &|n| self.resolve_type_param_binding(n))
    }

    /// Whether the executing method's object or specialization is that of a
    /// parameterized class.
    fn in_parameterized_class(&self) -> bool {
        self.current_spec.is_some()
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|h| self.heap.get(h)?.as_ref())
                .is_some_and(|i| !i.type_bindings().is_empty())
    }

    /// §8.25/§7.2: the width of a struct, union or enum type whose members
    /// name a class TYPE parameter the active object or specialization binds
    /// (`struct packed { T a; bit b; }`). `None` for any other type, or
    /// outside a parameterized class.
    pub(super) fn bound_agg_width(&mut self, dt: &DataType) -> Option<u32> {
        if !matches!(dt, DataType::Struct(_) | DataType::Enum(_)) {
            return None;
        }
        let in_param_class = self.current_spec.is_some()
            || self
                .this_stack
                .last()
                .copied()
                .flatten()
                .and_then(|h| self.heap.get(h)?.as_ref())
                .is_some_and(|i| !i.type_bindings().is_empty());
        if !in_param_class {
            return None;
        }
        let b = self.bind_type_params_in(dt, &|n| self.resolve_type_param_binding(n))?;
        let spec = self.class_spec_value_params();
        let params = self.spec_param_env(&spec);
        let w = super::elaborate::resolve_type_width_env(
            &b,
            Some(&params),
            Some(&self.module.typedefs),
        );
        Some(w).filter(|w| *w > 0)
    }

    /// §8.25/§7.2: `dt` — a struct, union or enum whose members name class
    /// TYPE parameters (`struct packed { T a; bit b; }`) — with each such
    /// reference replaced by the type `bind` resolves it to. `None` when
    /// nothing in `dt` was replaced.
    pub(super) fn bind_type_params_in(
        &self,
        dt: &DataType,
        bind: &dyn Fn(&str) -> Option<String>,
    ) -> Option<DataType> {
        match dt {
            DataType::TypeReference {
                name,
                dimensions,
                type_args,
                ..
            } if !name.has_scope() && type_args.is_empty() => {
                let b = bind(&name.name.name)?;
                let mut rep = self.bound_type_dt(b.trim())?;
                if dimensions.is_empty() {
                    return Some(rep);
                }
                // `T [1:0]`: the written dimensions are the outer ones.
                if matches!(rep, DataType::IntegerAtom { .. }) {
                    let b = b.trim();
                    let w = self.concrete_type_width(b)?;
                    rep = self.bound_type_dt(&format!(
                        "{}{}[{}:0]",
                        if self.concrete_type_two_state(b) {
                            "bit"
                        } else {
                            "logic"
                        },
                        if self.concrete_type_signed(b) == Some(true) {
                            " signed"
                        } else {
                            ""
                        },
                        w.saturating_sub(1)
                    ))?;
                }
                match &mut rep {
                    DataType::IntegerVector { dimensions: d, .. }
                    | DataType::TypeReference { dimensions: d, .. } => {
                        let mut outer = dimensions.clone();
                        outer.append(d);
                        *d = outer;
                        Some(rep)
                    }
                    _ => None,
                }
            }
            DataType::Struct(su) => {
                let mut out = su.clone();
                let mut any = false;
                for m in &mut out.members {
                    if let Some(t) = self.bind_type_params_in(&m.data_type, bind) {
                        m.data_type = t;
                        any = true;
                    }
                }
                any.then(|| DataType::Struct(out))
            }
            DataType::Enum(et) => {
                let b = et.base_type.as_deref()?;
                let t = self.bind_type_params_in(b, bind)?;
                let mut out = et.clone();
                out.base_type = Some(Box::new(t));
                Some(DataType::Enum(out))
            }
            _ => None,
        }
    }

    /// Whether the type a class type parameter is bound to (`byte`,
    /// `bit signed [7:0]`, a typedef name) is signed.
    pub(super) fn bound_type_is_signed(&self, b: &str) -> bool {
        matches!(b, "byte" | "shortint" | "int" | "longint" | "integer")
            || b.split_whitespace().nth(1) == Some("signed")
            || self
                .module
                .typedef_types
                .get(b)
                .is_some_and(super::elaborate::is_type_signed)
    }

    /// Declared (post-type-parameter-resolution) return type of a call's
    /// callee, resolving the receiver with the same rules as the result layout.
    /// The declared return type of `name` as the first class in `cls`'s
    /// lexical chain declares it (§8.20: a non-virtual bare call binds to
    /// the first defining class; an override keeps the prototype).
    pub(super) fn class_method_return_type(&self, cls: &str, name: &str) -> Option<DataType> {
        use crate::ast::decl::ClassMethodKind as Kind;
        let mut seen: HashSet<String> = HashSet::default();
        let mut cur = cls.to_string();
        while let Some(cd) = self.module.classes.get(&cur) {
            if !seen.insert(cur.clone()) {
                break;
            }
            if let Some(md) = cd.methods.get(name) {
                return match &md.kind {
                    Kind::Function(f) | Kind::Extern(f) | Kind::PureVirtual(f) => {
                        Some(f.return_type.clone())
                    }
                    Kind::Task(_) => None,
                };
            }
            match &cd.extends {
                Some(b) => cur = b.clone(),
                None => break,
            }
        }
        None
    }

    /// §8.23: the class that `recv`, the prefix of `C::method()`, names. None
    /// when a variable of that name is visible.
    fn class_scope_receiver(&self, recv: &Expression) -> Option<String> {
        let ExprKind::Ident(h) = &recv.kind else {
            return None;
        };
        let [seg] = h.path.as_slice() else {
            return None;
        };
        let name = seg.name.name.as_str();
        if !seg.selects.is_empty()
            || !self.class_member_names().scope_prefixes.contains(name)
            || self.frame_declares(name)
        {
            return None;
        }
        self.resolve_class_scope_prefix(name).map(|(class, _)| class)
    }

    pub(super) fn call_return_type(&mut self, func: &Expression) -> Option<DataType> {
        // Split the callee into (receiver expression, method name). A method
        // call parses as EITHER `MemberAccess(recv, m)` OR a flat hier ident
        // `Ident([c, rd])`, depending on context — handle both. A single
        // bare name is a free function.
        let (recv_expr, method_name): (Option<Expression>, String) = match &func.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => (None, h.path[0].name.name.clone()),
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let mut base = h.clone();
                let last = base.path.pop()?;
                base.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                base.cached_resolved_name = crate::ast::cache::NameCache::new();
                (
                    Some(Expression {
                        kind: ExprKind::Ident(Box::new(*base)),
                        span: func.span,
                        cached_width: crate::ast::cache::WidthCache::new(None),
                    }),
                    last.name.name,
                )
            }
            ExprKind::MemberAccess(bx_member_access3) => {let (recv, member) = (&bx_member_access3.expr, &bx_member_access3.member);
                // Ident/This receivers are re-evaluated (side-effect-free) to
                // find the instance; a CALL receiver is resolved statically
                // from its declared return type below. A Specialization
                // receiver (a static class name like `std::weak_reference#(T)`
                // used for a builtin static method call) is accepted only when
                // it names a builtin container.
                let spec_container = || -> Option<&'static str> {
                    let ExprKind::Specialization(bx_spec) = &recv.kind else {
                        return None;
                    };
                    let tn: String = match &bx_spec.base.kind {
                        ExprKind::Ident(h) => h
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("::"),
                        ExprKind::MemberAccess(bx_ma) => match &bx_ma.expr.kind {
                            ExprKind::Ident(h) if h.path.len() == 1 => format!(
                                "{}::{}",
                                h.path[0].name.name, bx_ma.member.name
                            ),
                            _ => bx_ma.member.name.to_string(),
                        },
                        _ => String::new(),
                    };
                    self.builtin_container_kind(&tn)
                };
                if !matches!(
                    &recv.kind,
                    ExprKind::Ident(_) | ExprKind::This | ExprKind::Call(_)
                ) && !matches!(
                    &recv.kind,
                    ExprKind::Specialization(_) if spec_container().is_some()
                ) {
                    return None;
                }
                (Some((**recv).clone()), member.name.clone())
            }
            _ => return None,
        };
        let ret: DataType = match recv_expr {
            // §8.20/§23.9: a bare call inside a class method binds to the
            // enclosing class chain before any module-scope function of
            // the same name (`index >= size()` in `queue_c` read the return
            // type of an unrelated `size`, turning the compare unsigned).
            None => self
                .class_context_stack
                .last()
                .cloned()
                .flatten()
                .and_then(|cls| self.class_method_return_type(&cls, &method_name))
                .or_else(|| {
                    self.module
                        .functions
                        .get(method_name.as_str())
                        .map(|f| f.return_type.clone())
                })?,
            Some(recv) => {
                let is_process_class_recv = matches!(
                    &recv.kind,
                    ExprKind::Ident(h)
                        if (h.path.len() == 1 && h.path[0].name.name == "process")
                            || (h.path.len() == 2
                                && h.path[0].name.name == "std"
                                && h.path[1].name.name == "process")
                ) || matches!(
                    &recv.kind,
                    ExprKind::MemberAccess(__z)
                        if __z.member.name == "process"
                            && matches!(
                                &__z.expr.kind,
                                ExprKind::Ident(h)
                                    if h.path.len() == 1
                                        && h.path[0].name.name == "std"
                            )
                );
                if is_process_class_recv && method_name == "self" {
                    return Some(Self::class_type_ref("process"));
                }
                if method_name == "status"
                    && let Some((dt, rank)) = self.receiver_decl_type(&recv, 0)
                    && rank.is_element()
                    && matches!(
                        &dt,
                        DataType::TypeReference { name, .. }
                            if name.name.name == "process"
                                && (name.scopes.is_empty()
                                    || (name.scopes.len() == 1 && name.scopes[0].name.name == "std"))
                    )
                {
                    return Some(Self::scoped_type_ref("process::state"));
                }
                // §8.30.5: `weak_reference#(T)::get_id` (also through a
                // typedef alias such as `base_ref::get_id`) is a BUILTIN
                // returning `longint`. Report that declared return type so
                // `$typename(...::get_id(...))` renders "longint" rather
                // than the generic "logic" fallback. Detection mirrors the
                // dispatch at `class_members.rs` (builtin container kind).
                if method_name == "get_id"
                    && let Some(dt) = self.receiver_decl_type(&recv, 0).map(|(d, _)| d)
                {
                    let tn = match &dt {
                        DataType::TypeReference { name, .. } => {
                            let mut tn = name.name.name.clone();
                            for s in name.scopes.iter().rev() {
                                tn = format!("{}::{tn}", s.name.name);
                            }
                            tn
                        }
                        _ => String::new(),
                    };
                    if self.builtin_container_kind(&tn) == Some("weak_reference") {
                        return Some(DataType::IntegerAtom {
                            kind: crate::ast::types::IntegerAtomType::LongInt,
                            signing: Some(crate::ast::types::Signing::Signed),
                            span: recv.span,
                        });
                    }
                }
                // §8.30.5: the receiver may be the class/tag name itself
                // (`std::weak_reference#(T)::get_id(...)`), a typedef alias
                // of it (`base_ref::get_id(...)`) or a `weak_reference`-typed
                // variable — none of which `receiver_decl_type` resolves to
                // the builtin consistently; `receiver_decl_type` is `None`
                // for a bare typedef/type name with no runtime storage, so
                // ALSO test the receiver name directly.
                if method_name == "get_id" {
                    let recv_tn: String = match &recv.kind {
                        ExprKind::Ident(h) => h
                            .path
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("::"),
                        ExprKind::Specialization(bx_spec) => match &bx_spec.base.kind {
                            ExprKind::Ident(h) => h
                                .path
                                .iter()
                                .map(|s| s.name.name.as_str())
                                .collect::<Vec<_>>()
                                .join("::"),
                            ExprKind::MemberAccess(bx_ma) => match &bx_ma.expr.kind {
                                ExprKind::Ident(h) if h.path.len() == 1 => {
                                    format!("{}::{}", h.path[0].name.name, bx_ma.member.name)
                                }
                                _ => bx_ma.member.name.to_string(),
                            },
                            _ => String::new(),
                        },
                        ExprKind::MemberAccess(bx_ma) => match &bx_ma.expr.kind {
                            ExprKind::Ident(h) if h.path.len() == 1 => {
                                format!("{}::{}", h.path[0].name.name, bx_ma.member.name)
                            }
                            _ => bx_ma.member.name.to_string(),
                        },
                        _ => String::new(),
                    };
                    // `builtin_container_kind` follows typedef chains, so a
                    // typedef alias (`base_ref`) resolves here too.
                    if self.builtin_container_kind(&recv_tn) == Some("weak_reference") {
                        return Some(DataType::IntegerAtom {
                            kind: crate::ast::types::IntegerAtomType::LongInt,
                            signing: Some(crate::ast::types::Signing::Signed),
                            span: recv.span,
                        });
                    }
                }
                if let ExprKind::Ident(h) = &recv.kind
                    && h.path.len() == 1
                    && self.module.packages.contains(&h.path[0].name.name)
                {
                    let key = format!("{}::{}", h.path[0].name.name, method_name);
                    let function = self.module.functions.get(&key).or_else(|| {
                        self.module.functions.get(&method_name).filter(|_| {
                            self.module.pkg_subr_owner.get(&method_name)
                                == Some(&h.path[0].name.name)
                        })
                    })?;
                    return Some(function.return_type.clone());
                }
                // A CALL receiver (`o.get().rd()`) cannot be re-evaluated to
                // find its instance without running it twice — resolve the
                // receiver's DECLARED return class statically instead. No
                // instance means no type-parameter bindings, so a type-param
                // return type bails below (handle == 0 guard) rather than
                // guess.
                let (handle, class_name) = if let ExprKind::Call(bx_call) = &recv.kind {let rf = &bx_call.func;
                    let rt = self.call_return_type(rf)?;
                    let DataType::TypeReference { name, .. } = rt else {
                        return None;
                    };
                    let cn = name.name.name.clone();
                    if !self.module.classes.contains_key(&cn) {
                        return None;
                    }
                    (0usize, cn)
                } else if let Some(class) = self.class_scope_receiver(&recv) {
                    (0usize, class)
                } else {
                    let h = self.eval_expr(&recv).to_u64()? as usize;
                    if h == 0 {
                        return None;
                    }
                    (h, self.heap.get(h)?.as_ref()?.class_name.to_string())
                };
                let member = &method_name;
                // Find the method's declaring class along the extends chain.
                let mut cur = Some(class_name);
                let mut seen: HashSet<String> = HashSet::default();
                let mut found: Option<(String, DataType)> = None;
                while let Some(cn) = cur {
                    if !seen.insert(cn.clone()) {
                        break;
                    }
                    let cd = self.module.classes.get(&cn)?;
                    if let Some(m) = cd.methods.get(member.as_str()) {
                        use crate::ast::decl::ClassMethodKind;
                        let f = match &m.kind {
                            ClassMethodKind::Function(f)
                            | ClassMethodKind::PureVirtual(f)
                            | ClassMethodKind::Extern(f) => f,
                            ClassMethodKind::Task(_) => return None,
                        };
                        found = Some((cn.clone(), f.return_type.clone()));
                        break;
                    }
                    cur = cd.extends.clone();
                }
                let (decl_cn, mut ret) = found?;
                if let DataType::TypeReference {
                    name, dimensions, ..
                } = &ret
                {
                    if dimensions.is_empty() {
                        let tn = name.name.name.clone();
                        let cd = self.module.classes.get(&decl_cn)?;
                        if cd.type_param_names.iter().any(|t| t == &tn) {
                            if handle == 0 {
                                // Statically-typed receiver: no instance, no
                                // type-parameter bindings.
                                return None;
                            }
                            let bound = self
                                .heap
                                .get(handle)?
                                .as_ref()?
                                .type_bindings()
                                .get(&tn)?
                                .clone();
                            ret = self.module.typedef_types.get(bound.as_str())?.clone();
                        }
                    }
                }
                ret
            }
        };
        Some(ret)
    }

    /// Resolved PACKED struct type denoted by a member-access chain rooted in
    /// a CALL (`mk().n`, `mk().n.hi`): the call's return struct, descended
    /// through each named member. `None` when the root is not a call or any
    /// step is not a packed struct — callers fall through unchanged.
    /// Cheap screen for an expression that could address a class-property
    /// aggregate: a member access, or an index/ident path that could name a
    /// property (a dotted name, or any name at all under an implicit `this`).
    pub(super) fn chain_maybe_class_agg(e: &Expression, has_this: bool) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(_bx_member_access4) => { true },
            ExprKind::Index { expr, .. } => {
                Self::chain_maybe_class_agg(expr, has_this)
             },
            ExprKind::RangeSelect(bx_range_select1) => {let expr = &bx_range_select1.expr;
                Self::chain_maybe_class_agg(expr, has_this)
             }
            ExprKind::Ident(h) => h.path.len() >= 2 || has_this,
            _ => false,
        }
    }

    /// True when the base of a member/index chain is a CALL — a cheap check
    /// that evaluates nothing, used to gate the projection below.
    pub(super) fn chain_has_call_base(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::MemberAccess(bx_member_access5) => {let expr = &bx_member_access5.expr;
                matches!(expr.kind, ExprKind::Call(_)) || Self::chain_has_call_base(expr)
             },
            ExprKind::Index { expr, .. } => {
                matches!(expr.kind, ExprKind::Call(_)) || Self::chain_has_call_base(expr)
             }
            _ => false,
        }
    }

    /// §13.4.1 / §7.2: project a member out of a call result whose return type
    /// is an UNPACKED struct — `f().i.a`, `f().arr[1]`. Such a result has no
    /// storage to name (the callee's frame is gone by now), so the member is
    /// sliced out of the packed form the return produced, using the very leaf
    /// layout that produced it. The packed-aggregate path cannot serve this:
    /// it declines member-wise structs, so these reads returned 0.
    /// §13.4.1/§7.2: the storage of a dynamic member of a call result —
    /// `f(x).d` or `f(x).s.d` — which the packed return value cannot carry.
    /// Evaluates the call once and names the member it staged
    /// (`stage_ret_struct_colls`). `None` when `e` is not a dynamic member of
    /// a call returning an unpacked struct.
    #[cold]
    #[inline(never)]
    pub(super) fn call_result_coll_name(&mut self, e: &Expression) -> Option<String> {
        let ExprKind::MemberAccess(m) = &e.kind else {
            return None;
        };
        let (base, member) = (&m.expr, &m.member);
        if !self.struct_coll_member_possible(&member.name) {
            return None;
        }
        let mut path = vec![member.name.as_str()];
        let mut cur = &**base;
        let func = loop {
            match &cur.kind {
                ExprKind::MemberAccess(m) => {
                    let (expr, member) = (&m.expr, &m.member);
                    path.push(member.name.as_str());
                    cur = expr;
                }
                ExprKind::Call(c) => break &c.func,
                _ => return None,
            }
        };
        let ret = self.call_return_type(func)?;
        let su = self.unpacked_struct_of(&ret)?;
        path.reverse();
        let sfx = path.join(".");
        if !self
            .struct_coll_members(&su)
            .iter()
            .any(|(s, ..)| *s == sfx)
        {
            return None;
        }
        // A receiver call held for this evaluation (`recv_call_once_eval`)
        // has run already, and staged its members then.
        if self.recv_call_memo.is_empty() || self.recv_call_memo_hit(cur).is_none() {
            self.pending_ret_struct = None;
            self.eval_expr(cur);
        }
        let staged = self.pending_ret_struct.clone()?;
        Some(format!("{}.{}", staged, sfx))
    }

    /// §13.4.1, §7.4.5: `f()[i][j]`, `f()[i].m` of a call that returns an
    /// array or queue, as the same selects on the store its result was
    /// handed over in. The call runs once. `None`, with nothing evaluated,
    /// for any other expression.
    pub(super) fn held_call_select(&mut self, e: &Expression) -> Option<Expression> {
        enum Link<'e> {
            Member(&'e str),
            Index(&'e Expression),
        }
        let mut links = Vec::new();
        let mut call = e;
        let func = loop {
            match &call.kind {
                ExprKind::MemberAccess(m) => {
                    links.push(Link::Member(&m.member.name));
                    call = &m.expr;
                }
                ExprKind::Index { expr, index } => {
                    links.push(Link::Index(index));
                    call = expr;
                }
                ExprKind::Paren(inner) => call = inner,
                ExprKind::Call(c) => break &c.func,
                _ => return None,
            }
        };
        links.reverse();
        let dims = self.call_ret_coll_dims(func)?;
        if matches!(dims.first()?, crate::ast::types::UnpackedDimension::Associative { .. }) {
            return None;
        }
        // The elements of a fixed array come in one row, left to right.
        let fixed = self.declared_fixed_dims(&dims).unwrap_or_default();
        let plain = fixed.is_empty() || matches!(fixed[..], [(0, right)] if right >= 0);
        let elems = fixed.len().max(1);
        if (plain && links.len() == 1)
            || links.len() < elems
            || links[..elems].iter().any(|l| matches!(l, Link::Member(_)))
        {
            return None;
        }
        let store = self.ret_collection_operand(call)?.unwrap_or_default();
        let mut held = Self::bare_ident_expr(store, e.span);
        let mut row = Some(0);
        for (link, &(left, right)) in links.iter().zip(&fixed) {
            let Link::Index(index) = link else {
                return None;
            };
            let value = self.eval_expr(index);
            let at = value.to_i64().map(|i| if left <= right { i - left } else { left - i });
            let size = left.abs_diff(right) as i64 + 1;
            row = row.zip(at.filter(|at| (0..size).contains(at))).map(|(row, at)| row * size + at);
        }
        if !fixed.is_empty() {
            held = Self::index_expr(&held, row.unwrap_or(-1));
        }
        for link in &links[fixed.len()..] {
            held = match link {
                Link::Member(name) => Self::append_member_expr(&held, name),
                Link::Index(index) => Expression::new(
                    ExprKind::Index {
                        expr: Box::new(held),
                        index: Box::new((*index).clone()),
                    },
                    e.span,
                ),
            };
        }
        Some(held)
    }

    /// Whether `e` reads a member or element of a call result that is an
    /// unpacked struct (`f().v`, `q.pop_front().v`), as
    /// `eval_unpacked_call_member` reads it.
    pub(super) fn unpacked_call_member(&mut self, e: &Expression) -> bool {
        let mut cur = e;
        let func = loop {
            match &cur.kind {
                ExprKind::MemberAccess(m) => cur = &m.expr,
                ExprKind::Index { expr, .. } => cur = expr,
                ExprKind::Call(c) => break &c.func,
                _ => return false,
            }
        };
        if std::ptr::eq(cur, e) {
            return false;
        }
        if let Some(ret) = self.call_return_type(func) {
            return self.unpacked_struct_of(&ret).is_some();
        }
        matches!(self.collection_method_of(func),
            Some((obj, m)) if (m == "pop_front" || m == "pop_back") && self.queue_elem_struct(&obj).is_some())
    }

    pub(super) fn eval_unpacked_call_member(&mut self, e: &Expression) -> Option<Value> {
        // §7.5.1: an element of a dynamic member of the result (`f(x).d[i]`).
        if xezim_core::vhdl::enabled()
            && let ExprKind::Index { expr: base, index } = &e.kind
            && let Some(cn) = self.call_result_coll_name(base)
        {
            let i = self.eval_expr(index).to_i64()?;
            return self.get_signal_value_by_name(&format!("{}[{}]", cn, i));
        }
        let mut suffix: Vec<String> = Vec::new();
        let mut cur = e;
        let call = loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access6) => {let (expr, member) = (&bx_member_access6.expr, &bx_member_access6.member);
                    suffix.push(format!(".{}", member.name));
                    cur = expr;
                }
                ExprKind::Index { expr, index } => {
                    let i = self.eval_expr(index).to_i64()?;
                    suffix.push(format!("[{}]", i));
                    cur = expr;
                }
                ExprKind::Call(bx_call1) => { let func = &bx_call1.func; break func },
                _ => return None,
            }
        };
        if suffix.is_empty() {
            return None;
        }
        let ret = self.call_return_type(call)?;
        let su = self.unpacked_struct_of(&ret)?;
        suffix.reverse();
        let want = format!("X{}", suffix.concat());
        let fields = self.struct_leaf_layout("X", &su);
        let at = fields.iter().position(|(k, ..)| *k == want)?;
        let (_, off, w, leaf_is_real) = fields[at].clone();
        let v = self.eval_expr(cur);
        // §6.16: a `string` member longer than its cell, from the tail.
        if let Some((_, t)) = self
            .struct_value_texts(&su, &fields, 1, &v)
            .into_iter()
            .find(|(p, _)| *p == at)
        {
            return Some(Value::from_string(&t.to_sv_string()));
        }
        let mut out = v.range_select((off + w - 1) as usize, off as usize);
        // `struct_leaf_layout` already knows which leaves are `real`; that flag
        // was dropped here, so a real member projected out of a call result
        // came back as the raw f64 BIT PATTERN (1.5 read as
        // 4609434218613702656). This is the read path a §6.6.7 resolution
        // function's struct return goes through — `Tsum('{...}).field1`.
        if leaf_is_real {
            out.is_real = true;
        }
        // §6.16: a string member travels in a fixed-width slot; the member
        // itself is the string it holds, not the slot.
        let mut leaf_dt = Some(ret);
        for part in &suffix {
            if let Some(m) = part.strip_prefix('.') {
                leaf_dt = leaf_dt.and_then(|d| self.member_decl_type(&d, m).map(|(t, _)| t));
            }
        }
        if leaf_dt.is_some_and(|d| Self::is_string_data_type(self.resolve_dt_ref(&d))) {
            out = Value::from_string(&out.to_sv_string());
        }
        Some(out)
    }

    /// The PACKED-struct element type of an array-typed expression —
    /// `o.arr[0]`, `cfg[x][y]`, `this.m[i]` — by stripping the index
    /// selects and resolving the container's declared element typedef.
    /// Handles a bare class-member name (via `this`) and a
    /// `<object>.<member>` receiver. `None` when the container is not a
    /// class array property or its elements are not a packed struct.
    pub(super) fn packed_struct_elem_type(
        &self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        let mut base = e;
        while let ExprKind::Index { expr: b, .. } = &base.kind {
            base = b;
        }
        // The container: a bare class member (`arr[0]` inside a method),
        // an object member (`o.arr[0]` — the parser yields the dotted head as
        // an Ident with a 2-segment path), or a MemberAccess receiver.
        let (member, obj): (String, Option<usize>) = match &base.kind {
            ExprKind::Ident(h) if h.path.len() == 1 => (
                h.path[0].name.name.clone(),
                self.this_stack.last().copied().flatten(),
            ),
            ExprKind::Ident(h) if h.path.len() == 2 => {
                let hh = self
                    .eval_ident_handle(&h.path[0].name.name)
                    .filter(|&x| x != 0);
                (h.path[1].name.name.clone(), hh)
            }
            ExprKind::MemberAccess(bx_member_access7) => {let (ob, member) = (&bx_member_access7.expr, &bx_member_access7.member);
                let h = self.eval_handle_expr(ob).filter(|&h| h != 0)?;
                (member.name.clone(), Some(h))
            }
            _ => return None,
        };
        self.packed_collection_layout(obj?, member)
    }

    pub(super) fn packed_collection_layout(
        &self,
        handle: usize,
        member: String,
    ) -> Option<crate::ast::types::StructUnionType> {
        let inst = self.heap.get(handle)?.as_ref()?;
        // §8.25 (#1840): an object of a class with value parameters lays the
        // element struct out with its specialization's values; that layout
        // depends only on the class, the member and those values, so it is
        // looked up before the declaration is walked and folded again.
        let memo_values = !self.instance_value_param_names(&inst.class_name).is_empty();
        if memo_values {
            let mut memo = self.elem_struct_memo.borrow_mut();
            if memo.0 != self.type_tables_gen {
                *memo = (self.type_tables_gen, HashMap::default());
            }
            if let Some(rows) = memo
                .1
                .get(inst.class_name.as_str())
                .and_then(|m| m.get(&member))
                && let Some((_, su)) = rows
                    .iter()
                    .find(|(values, _)| self.instance_value_params_are(Some(handle), values))
            {
                return Some((**su).clone());
            }
        }
        let mut memo_type_param = false;
        let mut cur = Some(inst.class_name.to_string());
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let cd = self.module.classes.get(&cn)?;
            if cd.array_properties.contains_key(&member)
                || cd.array_nd_properties.contains_key(&member)
                || cd.queue_properties.contains_key(&member)
                || cd.assoc_properties.contains_key(&member)
            {
                // §7.2, §7.4: an element of an anonymous struct type
                // (`struct packed {..} arr [2];`, or a struct named through a
                // class specialization) has no type name; its declared type
                // is the struct.
                let specialized = self.instance_scoped_property_type(cd, &member, inst);
                let dt = if let Some(dt) = specialized.as_ref() {
                    dt
                } else {
                    match cd.properties.get(&member)?.type_name.as_deref() {
                        Some(tn) => {
                            let mut tn = tn.clone();
                            // §8.25: an element typed by a class type parameter
                            // has the type this object bound to it (not a row of
                            // the memo above, which keys value parameters only).
                            if cd.type_param_names.contains(&tn) {
                                memo_type_param = true;
                                tn = self.class_prop_type_name(handle, &member)?;
                                self.module.typedef_types.get(tn.as_str())?
                            } else {
                                // §6.18: a typedef of the class (or an ancestor)
                                // before a design typedef of the same name.
                                match self.class_prop_decl_type(cd, &member) {
                                    Some(dt @ DataType::Struct(_)) => dt,
                                    _ => self.module.typedef_types.get(tn.as_str())?,
                                }
                            }
                        }
                        None => match cd.property_types.get(&member)? {
                            dt @ DataType::Struct(_) => dt,
                            _ => return None,
                        },
                    }
                };
                if let DataType::Struct(su) = Self::resolve_type_ref(dt, &self.module.typedef_types)
                {
                    if !Self::spreads_member_wise(&su) {
                        // §7.2.1, §8.25: laid out with this object's values.
                        let su = if specialized.is_some() {
                            su
                        } else {
                            self.struct_for_object(handle, su)
                        };
                        if memo_values && !memo_type_param {
                            const ELEM_STRUCT_MEMO_WAYS: usize = 16;
                            let values = self.instance_value_params(handle);
                            let class = inst.class_name.to_string();
                            let mut memo = self.elem_struct_memo.borrow_mut();
                            let rows = memo.1.entry(class).or_default().entry(member).or_default();
                            if rows.len() >= ELEM_STRUCT_MEMO_WAYS {
                                rows.remove(0);
                            }
                            rows.push((values, Rc::new(su.clone())));
                        }
                        return Some(su);
                    }
                }
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// Build the leading `count` segments of the flattened Ident chain `e` as
    /// a nested `MemberAccess` expression — `h.frame.lanes` with `count=2`
    /// → `(h).frame`. Used to hand a real Expression shape to
    /// [`Self::struct_field_elem_read`], whose receiver/type probes walk
    /// `MemberAccess` chains (the resolver flattened the same chain to a
    /// bare `Ident`).
    pub(super) fn ident_prefix_member_access(e: &Expression, count: usize) -> Expression {
        let ExprKind::Ident(h) = &e.kind else {
            return e.clone();
        };
        let count = count.min(h.path.len());
        if count == 0 {
            return e.clone();
        }
        let span = e.span;
        let mut acc = Expression::new(
            ExprKind::Ident(Box::new(crate::ast::expr::HierarchicalIdentifier {
                root: h.root.clone(),
                module_scoped: h.module_scoped,
                path: vec![crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: h.path[0].name.name.clone(),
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
        );
        for seg in h.path.iter().take(count).skip(1) {
            acc = Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(acc),
                    member: crate::ast::Identifier {
                        name: seg.name.name.clone(),
                        span,
                    },
                    scoped: false,
                })),
                span,
            );
        }
        acc
    }

    /// The packed dimensions, outermost first, of the member the flattened
    /// chain `e` (`h.frame.lanes`, `frame.lanes` in a method) names when its
    /// receiver is a packed-struct class property; `None` otherwise.
    pub(super) fn struct_member_packed_dims(&mut self, e: &Expression) -> Option<Vec<(i64, i64)>> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        let last = h.path.len().checked_sub(1).filter(|&l| l > 0)?;
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let sb = Self::ident_prefix_member_access(e, last);
        let su = self.chain_base_packed_struct(&sb)?;
        let member = &h.path[last].name.name;
        let m = su
            .members
            .iter()
            .find(|m| m.declarators.iter().any(|d| &d.name.name == member))?;
        self.packed_dim_bounds(&m.data_type, &self.module.parameters)
    }

    /// `sb.member[index]` with `member` a packed-array field (two or more
    /// packed dimensions) of the packed struct `sb` names: the element.
    #[inline(never)]
    pub(super) fn struct_field_elem_read(
        &mut self,
        sb: &Expression,
        member: &crate::ast::Identifier,
        index: &Expression,
    ) -> Option<Value> {
        let su = self.chain_base_packed_struct(sb)?;
        let m = su
            .members
            .iter()
            .find(|m| m.declarators.iter().any(|d| d.name.name == member.name))?;
        let dims = crate::compiler::elaborate::packed_full_dims_chained(
            &m.data_type,
            &self.module.parameters,
            &self.module.typedef_types,
        )?;
        if dims.len() < 2 {
            return None;
        }
        let (l, r) = dims[0];
        let n = (l - r).unsigned_abs() + 1;
        let field = Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(sb.clone()),
                member: member.clone(),
                scoped: false,
            })),
            sb.span,
        );
        let fv = self.eval_expr(&field);
        let fw = u64::from(fv.width);
        if n == 0 || fw % n != 0 {
            return None;
        }
        let ew = (fw / n) as u32;
        let iv = self.eval_expr(index);
        if iv.has_xz() {
            return Some(Value::new(ew));
        }
        let k = iv.to_i64()?;
        let off = if l >= r {
            (r..=l).contains(&k).then(|| k - r)
        } else {
            (l..=r).contains(&k).then(|| r - k)
        };
        Some(match off {
            Some(o) => {
                let lo = o as u32 * ew;
                fv.range_select((lo + ew - 1) as usize, lo as usize)
            }
            None => Value::new(ew),
        })
    }

    /// §7.2: whether `e` is an unpacked-struct formal or local of the current
    /// frame (`r`) or a member of one that is a struct itself (`r.x`), so
    /// that it cannot be a class handle.
    fn names_frame_struct(&self, e: &Expression) -> bool {
        self.frame_struct_type(e).is_some()
    }

    fn frame_struct_type(&self, e: &Expression) -> Option<&crate::ast::types::StructUnionType> {
        let dt = match &e.kind {
            ExprKind::Paren(inner) => return self.frame_struct_type(inner),
            ExprKind::MemberAccess(ma) => Self::struct_member_type(
                self.frame_struct_type(&ma.expr)?,
                &ma.member.name,
            )?,
            ExprKind::Ident(h) => {
                if h.root.is_some() || h.path.iter().any(|s| s.scoped || !s.selects.is_empty()) {
                    return None;
                }
                let (root, members) = h.path.split_first()?;
                let name = &root.name.name;
                // The frame marks each struct it holds with the key `<name>.`.
                let frame = self.local_stack.last()?;
                if frame.contains_key(name) || !frame.contains_key(&format!("{name}.")) {
                    return None;
                }
                let mut dt = self.module.var_decl_types.get(name)?;
                for m in members {
                    let DataType::Struct(su) = self.resolve_dt_ref(dt) else {
                        return None;
                    };
                    dt = Self::struct_member_type(su, &m.name.name)?;
                }
                dt
            }
            _ => return None,
        };
        match self.resolve_dt_ref(dt) {
            DataType::Struct(su) => Some(su),
            _ => None,
        }
    }

    /// The declared type of member `name` of `su`, unless it is an array.
    pub(super) fn struct_member_type<'a>(
        su: &'a crate::ast::types::StructUnionType,
        name: &str,
    ) -> Option<&'a DataType> {
        su.members.iter().find_map(|m| {
            m.declarators
                .iter()
                .any(|d| d.name.name == name && d.dimensions.is_empty())
                .then_some(&m.data_type)
        })
    }

    pub(super) fn chain_base_packed_struct(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        let resolved = match &e.kind {
            ExprKind::Call(bx_call2) => {let func = &bx_call2.func;
                let ret = self.call_return_type(func)?;
                Self::resolve_type_ref(&ret, &self.module.typedef_types)
            }
            ExprKind::Index { .. } => {
                // §7.4.5: selecting every unpacked dimension leaves the
                // declared packed element type. Query it without executing
                // the selectors; the subsequent value read evaluates them.
                let mut base = e;
                let mut rank = 0;
                while let ExprKind::Index { expr, .. } = &base.kind {
                    rank += 1;
                    base = expr;
                }
                let ExprKind::Ident(h) = &base.kind else {
                    return None;
                };
                if h.path.iter().any(|s| !s.selects.is_empty()) {
                    return None;
                }
                let name = self.resolve_hier_name(h).into_owned();
                let Some(dims) = self.foreach_dims(&name) else {
                    // §7.4.1, §8.4: an element of an unpacked-array class
                    // property whose elements are the struct (`arr[i]` in a
                    // method, `o.arr[i]`).
                    return self.packed_struct_elem_type(e);
                };
                if dims.len() != rank {
                    return None;
                }
                let dt = self.p_elem_type(&name)?;
                Self::resolve_type_ref(&dt, &self.module.typedef_types)
            }
            ExprKind::MemberAccess(bx_member_access8) => {let (expr, member) = (&bx_member_access8.expr, &bx_member_access8.member);
                let Some(su) = self.chain_base_packed_struct(expr) else {
                    // §8.4/§7.2.1: a packed-struct property of a class
                    // object (`h.r` in `h.r.hdr.a`, `a[0].r.f`).
                    // No handle is read where no object exists or the
                    // receiver is a struct: its value is all its members,
                    // packed for this alone.
                    if self.no_class_objects() || self.names_frame_struct(expr) {
                        return None;
                    }
                    self.member_receiver_reads += 1;
                    let h = self.eval_expr(expr).to_u64().unwrap_or(0) as usize;
                    if h == 0 || self.heap.get(h).and_then(|o| o.as_ref()).is_none() {
                        return None;
                    }
                    let su = self.class_prop_struct(h, &member.name)?;
                    return (su.packed && !Self::spreads_member_wise(&su)).then(|| (*su).clone());
                };
                let m_dt = su
                    .members
                    .iter()
                    .find(|m| m.declarators.iter().any(|d| d.name.name == member.name))
                    .map(|m| m.data_type.clone())?;
                Self::resolve_type_ref(&m_dt, &self.module.typedef_types)
            }
            ExprKind::Ident(h) => {
                // §7.4.5 implicit-`this` receiver: `frame.lanes[0]` inside a
                // method flattens to `MemberAccess{ Ident[frame], lanes }`,
                // so the struct-side base is the bare property `frame` held
                // by the current `this` object. (A module-scope struct
                // variable receiver, or a bare name with no `this`, is not a
                // class property and falls through to None.)
                if h.path.len() != 1 || !h.path[0].selects.is_empty() {
                    return None;
                }
                let obj = self.this_stack.last().copied().flatten()?;
                let su = self.class_prop_struct(obj, &h.path[0].name.name)?;
                DataType::Struct((*su).clone())
            }
            _ => return None,
        };
        let DataType::Struct(su) = resolved else {
            return None;
        };
        if Self::spreads_member_wise(&su) {
            return None;
        }
        Some(su)
    }

    /// §18.4 / §7.2.1: bit layout of a PACKED aggregate — `(member, offset,
    /// width)` plus the aggregate's total width. A packed STRUCT lays its LAST
    /// member at the LSB; a packed UNION overlays every member at offset 0 and
    /// is as wide as its widest member (§7.3.1).
    pub(super) fn packed_agg_layout(
        &self,
        su: &crate::ast::types::StructUnionType,
    ) -> (Vec<(String, u32, u32)>, u32) {
        self.packed_agg_layout_with(su, &self.module.parameters)
    }

    /// [`packed_agg_layout`] against an explicit parameter scope — pass
    /// [`instance_param_scope`] output so member widths that reference CLASS
    /// parameters (`bit [W-1:0] f;` in an inline-struct property) resolve.
    pub(super) fn packed_agg_layout_with<P: super::elaborate::ParamLookup>(
        &self,
        su: &crate::ast::types::StructUnionType,
        params: &P,
    ) -> (Vec<(String, u32, u32)>, u32) {
        use crate::ast::types::StructUnionKind;
        let is_union = matches!(su.kind, StructUnionKind::Union);
        let mut fields: Vec<(String, u32, u32)> = Vec::new();
        let mut offset: u32 = 0;
        let mut widest: u32 = 0;
        let members: Vec<&crate::ast::types::StructMember> = if is_union {
            su.members.iter().collect()
        } else {
            su.members.iter().rev().collect()
        };
        for m in members {
            let fw = super::elaborate::resolve_type_width_env(
                &m.data_type,
                Some(params),
                Some(&self.module.typedefs),
            )
            .max(1);
            // §7.2.1: reverse declarations within a member group too; the
            // first name in `bit a, b;` is more significant than the second.
            for d in m.declarators.iter().rev() {
                if is_union {
                    fields.push((d.name.name.clone(), 0, fw));
                    widest = widest.max(fw);
                } else {
                    fields.push((d.name.name.clone(), offset, fw));
                    offset += fw;
                }
            }
        }
        (
            fields,
            if is_union {
                widest.max(1)
            } else {
                offset.max(1)
            },
        )
    }

    /// §7.2.1: the bit offset and width, inside the packed struct or union
    /// `su`, of the member the member-access chain `chain` names below its
    /// receiver (`e.vl`, or `e.arch.vl` through a packed struct nested in
    /// `su`), and the width of `su`. Each level adds its member's offset in
    /// its own layout. `None` when a name is not a member, or a member on
    /// the way down is not a packed aggregate without dimensions.
    pub(super) fn packed_member_chain_slice(
        &self,
        su: &crate::ast::types::StructUnionType,
        chain: &Expression,
    ) -> Option<(u32, u32, u32)> {
        let mut names: Vec<&str> = Vec::new();
        let mut cur = chain;
        while let ExprKind::MemberAccess(bx_member_access9) = &cur.kind {let (expr, member) = (&bx_member_access9.expr, &bx_member_access9.member);
            names.push(member.name.as_str());
            cur = expr;
        }
        let mut level = std::borrow::Cow::Borrowed(su);
        let (mut off, mut w, mut total) = (0u32, 0u32, 0u32);
        for (k, name) in names.iter().rev().enumerate() {
            let (fields, level_w) = self.packed_agg_layout(&level);
            if k == 0 {
                total = level_w;
            }
            let &(_, moff, mw) = fields.iter().find(|f| f.0 == *name)?;
            off += moff;
            w = mw;
            if k + 1 < names.len() {
                let (dt, dims) = Self::struct_member_decl_ref(&level, name)?;
                let inner = self.packed_struct_with_dims(dt)?;
                if !dims.is_empty()
                    || !inner.dimensions.is_empty()
                    || Self::spreads_member_wise(&inner)
                {
                    return None;
                }
                let inner = inner.into_owned();
                level = std::borrow::Cow::Owned(inner);
            }
        }
        (total > 0).then_some((off, w, total))
    }
    /// §8.25: the class in `start`'s inheritance chain that declares `name`
    /// as a header VALUE parameter or a class-body `localparam` (`param_order`
    /// / `param_defaults`), or `None`.
    ///
    /// A static PROPERTY (`multi_class::sp`) is deliberately NOT matched:
    /// those already have a working, storage-backed read path, and taking
    /// them over here would add risk without fixing anything.
    fn class_declares_class_param(&self, start: &str, name: &str) -> Option<String> {
        let mut cur: Option<String> = Some(start.to_string());
        let mut guard = 0;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                return None;
            }
            let cd = self.module.classes.get(&cn)?;
            // A TYPE parameter is a type, not a value — never project it.
            if cd.type_param_names.iter().any(|t| t == name) {
                return None;
            }
            if cd.param_order.iter().any(|p| p == name)
                || cd.param_defaults.iter().any(|(n, _)| n == name)
            {
                return Some(cn);
            }
            cur = cd
                .extends
                .as_deref()
                .map(|e| e.split('#').next().unwrap_or(e).to_string());
        }
        None
    }

    /// The type a class-scope value parameter / class `localparam` is
    /// declared with, as registered on the declaring class.
    ///
    /// A header parameter (`class C #(parameter cfg_t Cfg)`) and an unpacked
    /// array localparam both land in `property_types`; a SCALAR class-body
    /// `localparam cfg_t LP = '{...};` does not — the elaborator records it
    /// only as a const `Signal`, whose `type_name` is the declared typedef
    /// name (`get_type_name` keeps it for a `TypeReference`). Fall back to
    /// that so the struct gate sees the declaration.
    pub(super) fn class_param_decl_type(&self, decl_class: &str, name: &str) -> Option<DataType> {
        let cd = self.module.classes.get(decl_class)?;
        if let Some(dt) = cd.param_types.get(name).or_else(|| cd.property_types.get(name)) {
            return Some(dt.clone());
        }
        let tn = cd.properties.get(name).and_then(|s| s.type_name.as_ref())?;
        self.module.typedef_types.get(tn.as_str()).cloned()
    }

    /// True when a class-scope value parameter / `localparam` is declared with
    /// a packed struct or union type — the shape whose members are bit slices
    /// of the whole value.
    pub(super) fn class_param_decl_is_struct(&self, decl_class: &str, name: &str) -> bool {
        self.class_param_decl_type(decl_class, name)
            .is_some_and(|dt| {
                matches!(
                    Self::resolve_type_ref(&dt, &self.module.typedef_types),
                    DataType::Struct(_)
                )
            })
    }

    /// §8.25 / §10.9: project the member chain `chain` (outermost first) out
    /// of the value `whole` held by a struct/union-typed class parameter.
    ///
    /// Each level descends at its member's offset in its own layout — every
    /// member of a packed UNION aliases offset 0 (§7.3.1), and the LAST
    /// member of a struct sits at the LSB (§7.2.1). An UNPACKED struct is
    /// stored the same way here: one integral value, one field per member
    /// (§7.2), which is exactly what the whole-value read already returns.
    fn project_class_param_struct(
        &self,
        whole: &Value,
        su: &crate::ast::types::StructUnionType,
        chain: &[&str],
        value_params: &[(String, Value)],
    ) -> Option<Value> {
        let mut level = std::borrow::Cow::Borrowed(su);
        let mut off = 0u32;
        let mut w = 0u32;
        let mut leaf_dt: Option<DataType> = None;
        let last = chain.len().checked_sub(1)?;
        for (k, name) in chain.iter().enumerate() {
            let layout = if value_params.is_empty() {
                self.packed_agg_layout(&level)
            } else {
                let map: HashMap<String, Value> = value_params.iter().cloned().collect();
                let params = super::elaborate::ParamEnv::Overlay {
                    base: &map,
                    top: &self.module.parameters,
                };
                self.packed_agg_layout_with(&level, &params)
            };
            let &(_, mo, mw) = layout.0.iter().find(|f| f.0 == *name)?;
            off += mo;
            w = mw;
            let (dt, dims) = Self::struct_member_decl_ref(&level, name)?;
            if k == last {
                leaf_dt = Some(dt.clone());
            } else {
                // Only a packed aggregate below the current level stays a
                // bit slice; anything else leaves this fast path.
                if !dims.is_empty() {
                    return None;
                }
                let inner = self.packed_struct_with_dims(dt)?;
                if !inner.dimensions.is_empty() || Self::spreads_member_wise(&inner) {
                    return None;
                }
                level = std::borrow::Cow::Owned(inner.into_owned());
            }
        }
        if off as usize >= whole.width as usize {
            return None;
        }
        // The whole value can be NARROWER than the declared type when the
        // const-evaluator that folded the initial value sized a member
        // differently (a `time` field, whose 64 bits a header-parameter fold
        // truncates to 32). The field's low bits still sit at `off`, so clamp
        // the slice to the value rather than giving up on the projection.
        let hi = (off + w - 1).min(whole.width.saturating_sub(1));
        let mut out = whole.range_select(hi as usize, off as usize);
        let leaf_dt = leaf_dt?;
        let resolved = Self::resolve_type_ref_borrowed(&leaf_dt, &self.module.typedef_types);
        // §7.2 / §7.3: a `real` member holds its IEEE-754 bits, so the slice
        // must be taken back to a real (`$bitstoreal`).
        if matches!(
            resolved,
            DataType::Real { kind, .. }
                if !matches!(kind, crate::ast::types::RealType::ShortReal)
        ) && w == 64
        {
            return Some(Self::union_real_read(out));
        }
        // §7.2.1: slices of the parent are unsigned bit patterns — re-stamp
        // the member's own declared signedness.
        if super::elaborate::is_type_signed_resolved(&leaf_dt, &self.module.typedef_types) {
            out.is_signed = true;
        }
        Some(out)
    }

    /// §8.25 / §10.9: `C::get_cfg().Member` — a member select off the value
    /// returned by a class-scope, no-argument static FUNCTION whose return
    /// type is a packed struct. The call itself already reads correctly; the
    /// projection off its result fell through to the object-handle path, which
    /// interprets the returned packed bits as a heap handle. None unless the
    /// prefix resolves to a class, the name is a parameterless static method,
    /// and its return type is a packed struct or union.
    fn class_static_fn_struct_member(
        &mut self,
        base_cls: &str,
        sig: Option<String>,
        fname: &str,
        chain: &[&str],
    ) -> Option<Value> {
        let origin = self.class_origin(base_cls).to_string();
        if !self.is_static_method(&origin, fname) {
            return None;
        }
        let rt = self
            .module
            .classes
            .get(&origin)
            .and_then(|cd| cd.methods.get(fname))
            .and_then(|m| match &m.kind {
                crate::ast::decl::ClassMethodKind::Function(f) if f.ports.is_empty() => {
                    Some(f.return_type.clone())
                }
                _ => None,
            })?;
        let su = self.packed_struct_with_dims(&rt)?.into_owned();
        if Self::spreads_member_wise(&su) {
            return None;
        }
        let saved_spec = sig.map(|s| {
            self.ensure_spec_statics(&origin, &s);
            let prev = self.current_spec.replace((origin.clone(), s));
            if let Some(outer) = &prev {
                self.spec_scope_stack.push(outer.clone());
            }
            prev
        });
        let whole = self.exec_static_method(&origin, fname, &[]);
        if let Some(prev) = saved_spec {
            if prev.is_some() {
                self.spec_scope_stack.pop();
            }
            self.current_spec = prev;
        }
        let whole = whole?;
        self.project_class_param_struct(&whole, &su, chain, &[])
    }

    /// §8.25 / §10.9: member select off a struct/union-typed class VALUE
    /// PARAMETER or class `localparam` read through class-scope resolution.
    ///
    /// The whole-value read (`C#()::Cfg`) has always been bit-exact; the
    /// projection off it had no arm, so `Cfg.Member` fell through to the
    /// terminal fallback of `eval_expr_member_access`, which evaluates the
    /// base and reads its BITS as a heap handle — `0` when no object lives
    /// at that index, an UNRELATED object's property when one does.
    ///
    /// Every spelling that reaches the interpreter is handled: the qualified
    /// `C#(args)::Cfg.M` / `C::Cfg.M` / `pkg::C::Cfg.M` /
    /// `Outer::Inner::Cfg.M` / `alias_t::Cfg.M` / `Derived::Cfg.M` (declared
    /// in a base) forms, the class-`localparam` forms, the bare `Cfg.M`
    /// inside a static or instance method, and `this` / `super`. A member
    /// chain recurses through nested packed aggregates and aliases packed
    /// union members; an unpacked element select (`Cfg[i].M`) reads the
    /// materialized parameter-array cell first.
    pub(super) fn class_param_struct_member(
        &mut self,
        expr: &Expression,
        member: &crate::ast::Identifier,
    ) -> Option<Value> {
        // Every ordinary member read reaches this arm first; without a class
        // in the design there is no class parameter to project.
        if self.module.classes.is_empty() {
            return None;
        }
        // Outside a class body only a class-scope chain can name a class
        // parameter (`C::Cfg.M`, `pkg::C::LP.M`, `alias_t::Cfg.M`), and its
        // root is a class, a package or a typedef. A plain variable's member
        // (`s[0].i.x`) leaves here, before the name chain is built.
        if !matches!(self.class_context_stack.last(), Some(Some(_))) {
            let mut cur = expr;
            let root = loop {
                match &cur.kind {
                    ExprKind::Paren(e) => { cur = e },
            ExprKind::Specialization(bx_specialization1) => { let e = &bx_specialization1.base; cur = e },
            ExprKind::MemberAccess(bx_member_access10) => { let e = &bx_member_access10.expr; cur = e },
            ExprKind::Index { expr: e, .. } => { cur = e },
            ExprKind::Call(bx_call3) => { let e = &bx_call3.func; cur = e },
                    ExprKind::Ident(h) => break h.path.first().map(|s| s.name.name.as_str()),
                    _ => break None,
                }
            };
            let root = root?;
            if !self.module.classes.contains_key(root)
                && !self.module.packages.contains(root)
                && !self.module.typedef_types.contains_key(root)
            {
                return None;
            }
        }
        // ---- 0. `C::get_cfg().a.b` or `C#(args)::get_cfg().a.b`: a
        // class-scope, no-argument STATIC FUNCTION whose return type is a
        // packed struct/union, followed by one or more nested member selects.
        {
            let mut fn_chain: Vec<&str> = vec![member.name.as_str()];
            let mut cur_e = expr;
            while let ExprKind::MemberAccess(bx_member_access11) = &cur_e.kind {let (inner, m) = (&bx_member_access11.expr, &bx_member_access11.member);
                fn_chain.push(m.name.as_str());
                cur_e = inner;
            }
            if let ExprKind::Call(bx_call4) = &cur_e.kind
                && bx_call4.args.is_empty()
            {let (func, _args) = (&bx_call4.func, &bx_call4.args);
                fn_chain.reverse();
                match &func.kind {
                    ExprKind::Ident(h)
                        if h.path.len() >= 2 && h.path.iter().all(|s| s.selects.is_empty()) =>
                    {
                        let n = h.path.len();
                        let prefix = h.path[..n - 1]
                            .iter()
                            .map(|s| s.name.name.as_str())
                            .collect::<Vec<_>>()
                            .join("::");
                        if let Some((base_cls, sig)) = self.resolve_class_scope_prefix(&prefix)
                            && let Some(v) = self.class_static_fn_struct_member(
                                &base_cls,
                                sig,
                                h.path[n - 1].name.name.as_str(),
                                &fn_chain,
                            )
                        {
                            return Some(v);
                        }
                    }
                    ExprKind::MemberAccess(bx_member_access12) if matches!(bx_member_access12.expr.kind, ExprKind::Specialization(_)) => {let (spec_expr, fname) = (&bx_member_access12.expr, &bx_member_access12.member);
                        if let Some((base_cls, sig)) = self.resolve_call_spec_params(
                            Self::extract_call_spec(spec_expr),
                            &self.current_spec,
                        ) && let Some(v) = self.class_static_fn_struct_member(
                            &base_cls,
                            Some(sig),
                            &fname.name,
                            &fn_chain,
                        ) {
                            return Some(v);
                        }
                    }
                    _ => {}
                }
            }
        }
        // ---- 1. Peel the receiver into a flat name chain, remembering an
        // unpacked element select (`Cfg[i].M`) and a `this` root.
        let mut below: Vec<String> = Vec::new();
        let mut sel: Option<(Expression, Expression)> = None;
        let mut names: Vec<String> = Vec::new();
        let mut root_this = false;
        {
            let mut cur: &Expression = expr;
            let mut depth = 0;
            loop {
                depth += 1;
                if depth > 32 {
                    return None;
                }
                match &cur.kind {
                    ExprKind::Paren(b) => cur = b,
                    // The `#(...)` is recovered from the whole expression
                    // below, exactly as the array-constant arm does.
                    ExprKind::Specialization(bx_specialization2) => { let base = &bx_specialization2.base; cur = base },
                    ExprKind::MemberAccess(bx_member_access13) => {let (e, m) = (&bx_member_access13.expr, &bx_member_access13.member);
                        below.push(m.name.clone());
                        cur = e;
                    }
                    ExprKind::Index { expr: e, index } if sel.is_none() => {
                        // Keep the expression UNDER the select — that is the
                        // one whose last segment is the parameter name, which
                        // is what `class_param_array_element` expects.
                        sel = Some(((**e).clone(), (**index).clone()));
                        cur = e;
                    }
                    ExprKind::This => {
                        root_this = true;
                        break;
                    }
                    ExprKind::Ident(h) => {
                        if h.path.iter().any(|s| !s.selects.is_empty()) {
                            return None;
                        }
                        names = h.path.iter().map(|s| s.name.name.clone()).collect();
                        break;
                    }
                    _ => return None,
                }
            }
        }
        below.reverse();
        let mut chain: Vec<String> = names;
        chain.extend(below);
        if chain.is_empty() && !root_this {
            return None;
        }
        // `super.Cfg.M`: the scope is the base class the enclosing class
        // extends, so spell it that way and let the qualified path resolve it.
        if chain.first().map(|s| s.as_str()) == Some("super") {
            let parent = self
                .class_context_stack
                .last()
                .cloned()
                .flatten()
                .and_then(|c| {
                    self.module
                        .classes
                        .get(&c)
                        .and_then(|cd| cd.extends.clone())
                })
                .map(|e| e.split('#').next().unwrap_or(e.as_str()).to_string())?;
            chain[0] = parent;
        }
        let mut full: Vec<&str> = chain.iter().map(String::as_str).collect();
        full.push(member.name.as_str());
        if full.len() < 2 {
            return None;
        }
        // ---- 2. Locate the parameter: the deepest name the class-scope
        // prefix resolution can reach, longest prefix first (so a nested
        // `Outer::Inner::Cfg` prefers the scoped key while a package-qualified
        // `pkg::Cls::Cfg` falls through to the bare class).
        if Self::expr_has_specialization(expr) {
            let saved = self.current_spec.clone();
            if let Some((b, s)) =
                self.resolve_call_spec_params(Self::extract_call_spec(expr), &saved)
            {
                // Materialize the override's statics first, so the whole-value
                // read below sees the specialization's own cell rather than the
                // shared elaborated default.
                self.ensure_spec_statics(&b, &s);
            }
        }
        let mut hit: Option<(usize, String, String, Option<String>)> = None;
        'split: for p in (1..full.len()).rev() {
            for k in 0..p {
                let prefix = full[k..p].join("::");
                let Some((base_cls, sig)) = self.resolve_class_scope_prefix(&prefix) else {
                    continue;
                };
                // A typedef alias may name a SPECIALIZATION entry
                // (`parameterized_class#(12)`) rather than the declared class;
                // the parameter table lives on the origin.
                let origin = self.class_origin(&base_cls).to_string();
                if let Some(decl) = self.class_declares_class_param(&origin, full[p]) {
                    hit = Some((
                        p,
                        decl,
                        prefix,
                        sig.or_else(|| {
                            if origin != base_cls {
                                base_cls.split_once("#()").map(|(_, s)| s.to_string())
                            } else {
                                None
                            }
                        }),
                    ));
                    break 'split;
                }
            }
        }
        let (p, decl_class, prefix, leaf_sig) = match hit {
            Some(h) => h,
            // ---- 3. Bare spelling: the enclosing class is the scope.
            None => {
                let leaf = full[0];
                // §23.9: a method local or formal shadows the parameter, and
                // so does a live object property — leave those alone.
                if self.local_stack.last().is_some_and(|f| {
                    f.contains_key(leaf) || f.contains_key(&format!("\u{1}array_formal:{leaf}"))
                }) || self.dyn_name_lookup(leaf).is_some()
                {
                    return None;
                }
                let cls = match self.class_context_stack.last().cloned().flatten() {
                    Some(c) => c,
                    None => return None,
                };
                let decl = match self.class_declares_class_param(&cls, leaf) {
                    Some(d) => d,
                    None => return None,
                };
                (0usize, decl, cls, None)
            }
        };
        let leaf = full[p];
        let subchain: Vec<&str> = full[p + 1..].to_vec();
        if subchain.is_empty() {
            return None;
        }

        // ---- 4. The declared struct type gates the whole arm: anything not
        // a struct/union keeps its existing behaviour untouched.
        let decl_dt = match self.class_param_decl_type(&decl_class, leaf) {
            Some(dt) => dt,
            None => return None,
        };
        let su = match Self::resolve_type_ref(&decl_dt, &self.module.typedef_types) {
            DataType::Struct(su) => su,
            _ => return None,
        };

        // ---- 5. The whole value, read with the right specialization active.
        let plain = if p > 0 {
            self.class_scope_member_value(&prefix, leaf)
        } else {
            // Bare spelling inside an instance method: the parameter belongs to
            // the INSTANCE's specialization, exactly what the unqualified read
            // of the same name resolves to.
            match self.this_stack.last().copied().flatten().and_then(|h| {
                self.instance_value_params(h)
                    .into_iter()
                    .find(|(n, _)| n == leaf)
                    .map(|(_, v)| v)
            }) {
                Some(v) => Some(v),
                None => match self.active_spec_param_value(&prefix, leaf) {
                    Some(v) => Some(v),
                    None => self.class_static_get(&prefix, leaf),
                },
            }
        };
        let mut whole = match plain {
            Some(v) => v,
            // Declared in an ANCESTOR the prefix merely extends (`Derived::Cfg`
            // with `Cfg` a parameter of `Base`): the subclass owns no cell, so
            // read through the declaring class with the ANCESTOR's own
            // specialization active — the extends arguments map the leaf's
            // actuals onto it (§8.25), and a non-parameterized leaf takes the
            // declaring class's default specialization.
            None if p > 0 => {
                let base_cls = self
                    .resolve_class_scope_prefix(&prefix)
                    .map(|(b, _)| self.class_origin(&b).to_string())
                    .unwrap_or_else(|| prefix.clone());
                if base_cls == decl_class {
                    return None;
                }
                let asig = leaf_sig
                    .as_deref()
                    .and_then(|s| self.ancestor_spec(&base_cls, s, &decl_class))
                    .unwrap_or_default();
                let saved =
                    std::mem::replace(&mut self.current_spec, Some((decl_class.clone(), asig)));
                self.class_context_stack.push(Some(decl_class.to_string()));
                self.this_stack.push(None);
                let v = self.class_static_get(&decl_class, leaf);
                self.this_stack.pop();
                self.class_context_stack.pop();
                self.current_spec = saved;
                v?
            }
            None => return None,
        };

        // An unpacked element select reads the materialized parameter-array
        // cell first, and the member is projected out of the ELEMENT.
        if let Some((base_expr, index)) = &sel {
            whole = self.class_param_array_element(base_expr, index)?;
        }

        // Inside a method, member widths may be sized by the class's own
        // value parameters — lay the object's binding under the struct.
        let value_params = if p == 0 && !root_this {
            self.this_stack
                .last()
                .copied()
                .flatten()
                .map(|h| self.instance_value_params(h))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.project_class_param_struct(&whole, &su, &subchain, &value_params)
    }

    /// `e` as an owner and the member of it that `e` names.
    fn owner_and_member(e: &Expression) -> Option<(Expression, String)> {
        match &e.kind {
            ExprKind::MemberAccess(m) => Some(((*m.expr).clone(), m.member.name.clone())),
            ExprKind::Ident(h)
                if h.path.len() > 1 && h.path.iter().all(|s| s.selects.is_empty()) =>
            {
                let (last, owner) = h.path.split_last()?;
                Some((Self::hier_ident_expr(owner.to_vec(), e.span), last.name.name.clone()))
            }
            _ => None,
        }
    }

    /// The owner, name and element indices, left to right, of `e` when it is
    /// a fixed array member of an unpacked structure that is a local of the
    /// current subroutine frame or a class property.
    pub(super) fn held_struct_array_member(
        &mut self,
        e: &Expression,
    ) -> Option<(Expression, String, Vec<Vec<i64>>)> {
        let member = match &e.kind {
            ExprKind::MemberAccess(m) => &m.member.name,
            ExprKind::Ident(h) if h.path.len() > 1 => &h.path[h.path.len() - 1].name.name,
            _ => return None,
        };
        if !self.struct_array_member_possible(member) {
            return None;
        }
        let (base, member) = Self::owner_and_member(e)?;
        // The owner is read once for each element.
        if !Self::cond_expr_is_effect_free(&base, false) {
            return None;
        }
        let su = match self.frame_struct_local(&base) {
            Some((_, su)) => su,
            None => self.class_prop_struct_of(&base)?,
        };
        let (dt, dims) = Self::struct_member_decl(&su, &member)?;
        let dims = self.member_dims(&dt, &dims);
        if dims.is_empty() {
            return None;
        }
        let indices = self.member_elem_indices(&dims)?;
        Some((base, member, indices))
    }

    /// §7.2, §7.6: the elements of the fixed array `o.s.f`, a member of a
    /// structure property, as an assignment pattern: the source of a queue
    /// or dynamic array, which has no whole-array store to copy.
    pub(super) fn class_struct_fixed_member(&mut self, e: &Expression) -> Option<Expression> {
        if self.no_class_objects() {
            return None;
        }
        let (base, member) = Self::owner_and_member(e)?;
        if !self.struct_array_member_possible(&member)
            || !Self::cond_expr_is_effect_free(&base, false)
        {
            return None;
        }
        let su = self.class_prop_struct_of(&base)?;
        let (dt, dims) = Self::struct_member_decl(&su, &member)?;
        let dims = self.member_dims(&dt, &dims);
        if dims.len() != 1 {
            return None;
        }
        let items = self
            .member_elem_indices(&dims)?
            .iter()
            .map(|i| AssignmentPatternItem::Ordered(Self::read_elem_path(&base, &member, i)))
            .collect();
        Some(Expression::new(ExprKind::AssignmentPattern(items), e.span))
    }

    /// §18.4: resolve `e` — `<agg_prop>.<member>` on a class object, in either
    /// Append a member segment to an expression: `obj.prop` -> `obj.prop.m`
    /// (pushes a path segment for an `Ident`, wraps in `MemberAccess`
    /// otherwise). Used to decompose a whole-struct assignment into per-field
    /// assignments that reuse the (working) field read/write machinery.
    pub(super) fn append_member_expr(expr: &Expression, member: &str) -> Expression {
        let span = expr.span;
        match &expr.kind {
            ExprKind::Ident(h) => {
                let mut h2 = h.clone();
                h2.path.push(crate::ast::expr::HierPathSegment {
                    name: crate::ast::Identifier {
                        name: member.to_string(),
                        span,
                    },
                    selects: Vec::new(),
                    scoped: false,
                });
                h2.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                h2.cached_resolved_name = crate::ast::cache::NameCache::new();
                Expression::new(ExprKind::Ident(Box::new(*h2)), span)
            }
            _ => Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(expr.clone()),
                    member: crate::ast::Identifier {
                        name: member.to_string(),
                        span,
                    },
                    scoped: false,
                })),
                span,
            ),
        }
    }

    /// Append a literal index select `[i]` to `expr` — the per-element
    /// counterpart of `append_member_expr`, used to decompose an aggregate
    /// member that carries unpacked dimensions into per-element assignments.
    /// Always wraps in `ExprKind::Index` (the parse shape of a TRAILING
    /// `[i]`): an index parked in a path segment's `selects` is the parse
    /// shape of an INTERIOR select and is not resolved by the class-leaf /
    /// frame-leaf paths these assignments rely on.
    /// §7.4.2: a negative index (`n[-1]` of `int n[-1:1]`) is a signed
    /// literal; `index_expr` spells it so.
    pub(super) fn append_index_expr(expr: &Expression, index: i64) -> Expression {
        Self::index_expr(expr, index)
    }

    /// Cartesian expansion of per-dimension index lists, last dimension
    /// varying fastest — the element enumeration order of
    /// `unpacked_struct_leaves` / `member_elem_indices`.
    pub(super) fn cartesian_indices(lists: &[Vec<i64>]) -> Vec<Vec<i64>> {
        let mut tuples: Vec<Vec<i64>> = vec![Vec::new()];
        for list in lists {
            let mut next = Vec::with_capacity(tuples.len() * list.len());
            for t in &tuples {
                for &i in list {
                    let mut t2 = t.clone();
                    t2.push(i);
                    next.push(t2);
                }
            }
            tuples = next;
        }
        tuples
    }

    /// `append_member_expr` followed by one literal `[i]` select per index:
    /// `expr.m[i][j]` for member `m` and indices `[i, j]`.
    /// §7.2.2, §13.5.1 (#1807): build `<expr>.<member>` in `MemberAccess` form
    /// when `expr` is a single-segment identifier (e.g. a subroutine struct
    /// formal, whose frame leaves are keyed on `MemberAccess`/`Index` chains
    /// rooted at a 1-segment ident), else use `append_member_expr`.
    pub(super) fn read_member_expr(expr: &Expression, member: &str) -> Expression {
        if let ExprKind::Ident(h) = &expr.kind
            && h.path.len() == 1
            && h.path[0].selects.is_empty()
        {
            return Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    expr: Box::new(expr.clone()),
                    member: crate::ast::Identifier {
                        name: member.to_string(),
                        span: expr.span,
                    },
                    scoped: false,
                })),
                expr.span,
            );
        }
        Self::append_member_expr(expr, member)
    }

    /// §7.2.2, §13.5.1 (#1807): build `<expr>.<member>[i0][i1]...` for reading
    /// an array member of a struct source (preserving `MemberAccess` for
    /// subroutine formals so `frame_leaf_key_of` resolves their frame leaves).
    pub(super) fn read_elem_path(expr: &Expression, member: &str, indices: &[i64]) -> Expression {
        let mut out = Self::read_member_expr(expr, member);
        for &idx in indices {
            out = Self::index_expr(&out, idx);
        }
        out
    }

    pub(super) fn append_elem_path(expr: &Expression, member: &str, indices: &[i64]) -> Expression {
        let mut out = Self::append_member_expr(expr, member);
        for &i in indices {
            out = Self::append_index_expr(&out, i);
        }
        out
    }

    /// Whole-value read of an UNPACKED-STRUCT class property: assemble the
    /// member cells into one packed integral blob, laid out like
    /// `pack_unpacked_struct`/`struct_leaf_layout` (reverse declaration
    /// order, ascending offsets). The old body walked only the flat
    /// `struct_field_layout`, so a member with unpacked dimensions — whose
    /// cells are per-element (`pkt.mem[0]`, `pkt.mem[1]`, ...) — contributed
    /// nothing: a whole-property copy-out (`t = obj.pkt`) lost every array
    /// element while the by-value RETURN path (which packs through
    /// `pack_class_unpacked`) kept them. (IEEE 1800-2023 §7.2, §18.4)
    pub(super) fn read_whole_struct_class_prop(&self, handle: usize, prop: &str) -> Option<Value> {
        let su = self.class_prop_struct(handle, prop)?;
        if !Self::spreads_member_wise(&su) {
            return None;
        }
        let mut cells: Vec<(String, u32)> = Vec::new();
        self.unpacked_pack_cells(&su, "", &mut cells);
        let inst = self.heap.get(handle)?.as_ref()?;
        let mut total = 0u32;
        for (_, w) in &cells {
            total += *w;
        }
        if total == 0 {
            return None;
        }
        let mut any = false;
        let mut res = Value::zero(total);
        let mut off = 0u32;
        let mut layout: Vec<(String, u32, u32, bool)> = Vec::with_capacity(cells.len());
        let mut overflow: Vec<(usize, Value)> = Vec::new();
        // Reverse declaration order: the LAST leaf sits at the LSB end.
        for (suffix, w) in cells.iter().rev() {
            let key = format!("{}{}", prop, suffix);
            if let Some(fv) = inst.get_unslotted_prop(&key) {
                any = true;
                for b in 0..*w {
                    res.set_bit((off + b) as usize, fv.get_bit(b as usize));
                }
                if *w == super::string_members::STRING_CELL_WIDTH && fv.width > *w && !fv.is_real {
                    overflow.push((layout.len(), fv.clone()));
                }
            }
            layout.push((suffix.clone(), off, *w, false));
            off += *w;
        }
        // §6.16: a longer `string` member rides in the text tail.
        if !overflow.is_empty() {
            let pos = self.struct_string_leaf_positions(&su, &layout, 0);
            res = Self::append_struct_string_tail(res, total, &pos, &overflow);
        }
        any.then_some(res)
    }

    /// §7.2: the LEAF CELLS of an unpacked struct for whole-value assembly,
    /// as `(key suffix, width)` in declaration order — a `&self` mirror of
    /// `struct_leaf_layout`'s traversal (which seeds frame markers and so
    /// needs `&mut`), matching the per-element cells the leaf enumeration
    /// produces for fixed member dimensions.
    pub(super) fn unpacked_pack_cells(
        &self,
        su: &crate::ast::types::StructUnionType,
        prefix: &str,
        out: &mut Vec<(String, u32)>,
    ) {
        for m in &su.members {
            let nested = self.unpacked_struct_of(&m.data_type);
            for md in &m.declarators {
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                let mkey = format!("{}.{}", prefix, md.name.name);
                let mw = resolve_type_width(
                    &m.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1);
                match self.member_elem_indices(&dims) {
                    Some(tups) => {
                        // Element order, last dimension varying fastest —
                        // the enumeration order of `unpacked_struct_leaves`.
                        for tup in tups {
                            let ekey = format!("{}{}", mkey, Self::index_suffix(&tup));
                            match &nested {
                                Some(inner) => self.unpacked_pack_cells(inner, &ekey, out),
                                None => out.push((ekey, mw)),
                            }
                        }
                    }
                    None => match &nested {
                        Some(inner) => self.unpacked_pack_cells(inner, &mkey, out),
                        None => out.push((mkey, mw)),
                    },
                }
            }
        }
    }

    /// Resolve `expr` (an `obj.prop` or implicit-`this` `prop`) to its instance
    /// handle + property name, then assemble the whole unpacked-struct value.
    /// `None` for anything that is not a whole unpacked-struct class property.
    pub(super) fn try_read_whole_struct_class_prop(&mut self, expr: &Expression) -> Option<Value> {
        if self.no_class_objects()
            || !Self::receiver_prop_name(expr).is_some_and(|p| self.struct_prop_name_possible(p))
        {
            return None;
        }
        let (handle, prop_name) = self.class_prop_receiver(expr)?;
        self.read_whole_struct_class_prop(handle, &prop_name)
    }

    /// Decompose a whole-struct assignment whose TARGET is an unpacked-struct
    /// class property (`c.first = rhs`, `first = rhs.first` inside `copy`)
    /// into per-member field assignments `target.m = eval(rhs.m)`. This reuses
    /// the already-correct field read/write paths for BOTH signals and class
    /// properties, so the RHS is read member-by-member (`s0.a`, not the
    /// whole `s0`) and never needs a (broken) whole-struct Value. Returns
    /// `Some(())` if it handled the assignment. (IEEE 1800-2023 §10.6)
    pub(super) fn try_decompose_struct_class_prop_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<()> {
        if !Self::receiver_prop_name(lvalue).is_some_and(|p| self.struct_prop_name_possible(p)) {
            return None;
        }
        let (handle, prop) = self.class_prop_receiver(lvalue)?;
        let su = self.class_prop_struct(handle, &prop)?;
        if !Self::spreads_member_wise(&su) || self.whole_class_array_prop(lvalue, handle, &prop) {
            return None;
        }
        // §10.6/§13.4.1: a CALL source (`last = q.pop_front()`, `p = mk()`)
        // is evaluated once and its value spread over the leaves; the
        // member-wise read below would re-run it per member.
        let mut src = rvalue;
        while let ExprKind::Paren(i) = &src.kind {
            src = i;
        }
        if matches!(src.kind, ExprKind::Call(_)) {
            self.pending_ret_struct = None;
            let v = self.eval_expr(src);
            for (key, mv) in self.split_packed_struct("X", &su, &v) {
                if let Some(lv) = Self::leaf_lvalue_of(lvalue, &key[1..]) {
                    self.assign_value(&lv, &mv);
                }
            }
            if self.pending_ret_struct.is_some() {
                self.copy_ret_struct_colls(&format!("{handle}#{prop}"), &su);
            }
            return Some(());
        }
        // Member-wise assign. Nested struct/array members recurse naturally:
        // `lhs.m = eval(rhs.m)` re-enters this path (for a nested struct
        // class-property target) or the existing signal paths. A member with
        // FIXED unpacked dimensions has no single cell — its elements are
        // the storage — so it is decomposed per element (`lhs.m[i] =
        // eval(rhs.m[i])`); a dynamic/queue/associative member keeps the
        // whole-member copy. (IEEE 1800-2023 §7.2)
        for m in &su.members {
            for md in &m.declarators {
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                let mname = md.name.name.as_str();
                if let Some(tups) = self.member_elem_indices(&dims) {
                    for tup in tups {
                        let lhs_f = Self::append_elem_path(lvalue, mname, &tup);
                        let rhs_f = Self::read_elem_path(rvalue, mname, &tup);
                        self.assign_member_leaves(&lhs_f, &rhs_f, &m.data_type, &[]);
                    }
                    continue;
                }
                let lhs_f = Self::append_member_expr(lvalue, mname);
                let rhs_f = Self::read_member_expr(rvalue, mname);
                self.assign_member_leaves(&lhs_f, &rhs_f, &m.data_type, &dims);
            }
        }
        Some(())
    }

    /// §7.2, §7.4: `e` names a whole unpacked-ARRAY property `prop` of the
    /// object `handle` (its elements are structs), not one struct: the
    /// whole-array copy paths own it. A member-wise decomposition of
    /// `da = fx` wrote members of the array itself and copied nothing.
    pub(super) fn whole_class_array_prop(&self, e: &Expression, handle: usize, prop: &str) -> bool {
        let selected = match &e.kind {
            ExprKind::Ident(h) => h.path.last().is_some_and(|s| !s.selects.is_empty()),
            ExprKind::Index { .. } => true,
            ExprKind::RangeSelect(_bx_range_select2) => true,
            _ => false,
        };
        if selected {
            return false;
        }
        let mut cur = self
            .heap
            .get(handle)
            .and_then(|o| o.as_ref())
            .and_then(|i| self.module.classes.get(i.class_name.as_str()));
        for _ in 0..=self.module.classes.len() {
            let Some(cd) = cur else {
                return false;
            };
            if cd.array_properties.contains_key(prop)
                || cd.array_nd_properties.contains_key(prop)
                || cd.queue_properties.contains_key(prop)
                || cd.queue_property_names.contains(prop)
                || cd.assoc_properties.contains_key(prop)
                || cd.param_sized_props.contains_key(prop)
            {
                return true;
            }
            if let Some(dt) = cd.property_types.get(prop) {
                // A property declared through an unpacked-array typedef.
                return matches!(dt, DataType::TypeReference { name, dimensions, .. }
                    if dimensions.is_empty()
                        && !name.has_scope()
                        && self
                            .class_chain_typedef_dims(handle, &name.name.name)
                            .is_some_and(|d| !d.is_empty()));
            }
            cur = cd
                .extends
                .as_deref()
                .and_then(|b| self.module.classes.get(b));
        }
        false
    }

    /// `lhs = rhs` for one struct member. A nested UNPACKED struct member has
    /// no single value (`eval(rhs.n)` reads 0), so it is copied leaf by leaf
    /// (§7.2).
    fn assign_member_leaves(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        dt: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
    ) {
        if dims.is_empty() {
            if let Some(inner) = self.unpacked_struct_of(dt) {
                for m in &inner.members {
                    for md in &m.declarators {
                        let dims = self.member_dims(&m.data_type, &md.dimensions);
                        let mname = md.name.name.as_str();
                        if let Some(tups) = self.member_elem_indices(&dims) {
                            for tup in tups {
                                let lhs_f = Self::append_elem_path(lhs, mname, &tup);
                                let rhs_f = Self::read_elem_path(rhs, mname, &tup);
                                self.assign_member_leaves(&lhs_f, &rhs_f, &m.data_type, &[]);
                            }
                            continue;
                        }
                        let lhs_f = Self::append_member_expr(lhs, mname);
                        let rhs_f = Self::read_member_expr(rhs, mname);
                        self.assign_member_leaves(&lhs_f, &rhs_f, &m.data_type, &dims);
                    }
                }
                return;
            }
        }
        // A queue or dynamic member is the collection, not one scalar cell.
        if self.copy_struct_coll_member(lhs, rhs, dims) {
            return;
        }
        let v = self.eval_expr(rhs);
        self.assign_value(lhs, &v);
    }

    /// `e` with each member step of a dotted name as a `MemberAccess`.
    fn split_member_steps(e: &Expression) -> Expression {
        match &e.kind {
            ExprKind::Ident(h) if h.path.len() > 1 => Self::hier_select_chain(h, e.span),
            _ => e.clone(),
        }
    }

    /// The type of the unpacked struct `e` reads when it is a struct member
    /// below an object's struct property (`o.s.inner`, `s.inner` in a method).
    pub(super) fn class_nested_struct_read(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        let leaf = Self::receiver_prop_name(e)?;
        if self.no_class_objects()
            || !self.struct_member_name_possible(leaf)
            || !self.chain_may_name_struct_prop(e)
            || !Self::cond_expr_is_effect_free(e, false)
        {
            return None;
        }
        let chain = Self::split_member_steps(e);
        let su = self.class_nested_struct_type(&chain, 0)?;
        Self::spreads_member_wise(&su).then_some(su)
    }

    /// §7.2.1: the storage of the queue, dynamic or associative array that
    /// the struct member `e` names, in an object or in a variable or local
    /// (`v.d`), registered on first use.
    pub(super) fn struct_coll_storage(&mut self, e: &Expression) -> Option<String> {
        if let Some(name) = self.expr_assoc_name(e) {
            return Some(name);
        }
        let name = self.flat_member_name(e)?;
        self.ensure_struct_member_coll(&name).then_some(name)
    }

    /// §7.2.1, §7.6: copy the member `rhs` of dimensions `dims` to `lhs` as a
    /// whole collection. `false`, copying nothing, for any other member.
    fn copy_struct_coll_member(
        &mut self,
        lhs: &Expression,
        rhs: &Expression,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> bool {
        let Some(kind) = Self::coll_kind_of(dims) else {
            return false;
        };
        let (Some(dst), Some(src)) = (self.struct_coll_storage(lhs), self.struct_coll_storage(rhs))
        else {
            return false;
        };
        if dst != src {
            self.clear_coll(&dst, kind);
            self.copy_coll(&dst, &src, kind);
        }
        true
    }

    /// Mirror of `try_decompose_struct_class_prop_assign` for the READ side:
    /// the assignment SOURCE is an unpacked-struct CLASS property (any
    /// target). Sees through parens and a ?: whose arms are both class-prop
    /// structs (`cond ? o.orig : o.ovrd` picks the arm by the evaluated
    /// condition — the UVM factory pair-copy shape). Member-wise
    /// `lhs.m = eval(rhs.m)` reuses the working field paths on both sides.
    /// (IEEE 1800-2023 §10.6)
    pub(super) fn try_decompose_struct_class_prop_read_assign(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> Option<()> {
        match &rvalue.kind {
            ExprKind::Paren(inner) => {
                return self.try_decompose_struct_class_prop_read_assign(lvalue, inner);
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                // Only take over when BOTH arms are class-prop structs, so a
                // mixed ternary keeps its existing evaluation.
                let t_ok = self.class_prop_struct_of(then_expr).is_some();
                let e_ok = self.class_prop_struct_of(else_expr).is_some();
                if t_ok && e_ok {
                    let c = self.eval_expr(condition);
                    let arm = if c.to_u64().unwrap_or(0) != 0 {
                        then_expr
                    } else {
                        else_expr
                    };
                    return self.try_decompose_struct_class_prop_read_assign(lvalue, arm);
                }
                return None;
            }
            _ => {}
        }
        // §7.2: a nested struct of the property (`v = o.s.inner`) is not a
        // property itself.
        if let Some(su) = self.class_nested_struct_read(rvalue) {
            self.assign_struct_memberwise(lvalue, &Self::split_member_steps(rvalue), &su, 0);
            return Some(());
        }
        if !Self::receiver_prop_name(rvalue).is_some_and(|p| self.struct_prop_name_possible(p)) {
            return None;
        }
        let (handle, prop) = self.class_prop_receiver(rvalue)?;
        let su = self.class_prop_struct(handle, &prop)?;
        if !Self::spreads_member_wise(&su) || self.whole_class_array_prop(rvalue, handle, &prop) {
            return None;
        }
        // Same per-element decomposition of members with FIXED unpacked
        // dimensions as the write twin: `t2.mem = eval(o.pkt.mem)` copied a
        // single cell the element reads (`t2.mem[p]`) never consult, so
        // every element of a copied-out array member read back 0.
        for m in &su.members {
            for md in &m.declarators {
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                let mname = md.name.name.as_str();
                // §7.2.1: a dynamic member copies as a whole collection from
                // the property's `<handle>#<prop>.<m>` store.
                let coll_dims = if !md.dimensions.is_empty() {
                    Some(md.dimensions.clone())
                } else if let DataType::TypeReference {
                    name, dimensions, ..
                } = &m.data_type
                    && dimensions.is_empty()
                    && !name.has_scope()
                {
                    self.class_chain_typedef_dims(handle, &name.name.name)
                } else {
                    None
                };
                if let Some(kind) = coll_dims.as_deref().and_then(Self::coll_kind_of) {
                    let lhs_f = Self::append_member_expr(lvalue, mname);
                    let rhs_f = Self::append_member_expr(rvalue, mname);
                    if let (Some(dst), Some(src)) = (
                        self.struct_coll_storage(&lhs_f),
                        self.class_struct_coll_name(&rhs_f),
                    ) {
                        if dst != src {
                            self.clear_coll(&dst, kind);
                            self.copy_coll(&dst, &src, kind);
                        }
                        continue;
                    }
                }
                if let Some(tups) = self.member_elem_indices(&dims) {
                    for tup in tups {
                        let lhs_f = Self::append_elem_path(lvalue, mname, &tup);
                        let rhs_f = Self::read_elem_path(rvalue, mname, &tup);
                        self.assign_member_leaves(&lhs_f, &rhs_f, &m.data_type, &[]);
                    }
                    continue;
                }
                let lhs_f = Self::append_member_expr(lvalue, mname);
                let rhs_f = Self::read_member_expr(rvalue, mname);
                self.assign_member_leaves(&lhs_f, &rhs_f, &m.data_type, &dims);
            }
        }
        Some(())
    }

    /// parse shape — to the storage it aliases. `None` when `e` is not an
    /// aggregate class-property member.
    pub(super) fn class_agg_member(&mut self, e: &Expression) -> Option<ClassAggRef> {
        if self.no_class_objects() || !self.chain_may_name_struct_prop(e) {
            return None;
        }
        // §7.2: a member of an UNPACKED-struct property at ANY depth, and
        // through an index — `o.n.inner.a`, `o.s.arr[1]`, `o.arr[0].a`. The
        // one-level resolution below keys such a reference on the wrong pair,
        // which left every deeper leaf sharing one cell BETWEEN OBJECTS: two
        // instances read each other's `n.inner.a`.
        if let Some(r) = self.class_unpacked_leaf(e) {
            return Some(r);
        }
        // §7.4.1: a member with an index or part-select below it. The whole
        // chain resolves through one walk, so both parse shapes — the
        // flattened ident with segment selects and the method-scope
        // MemberAccess/Index chain — get the element's bits.
        if let Some(r) = self.class_member_select_ref(e) {
            return Some(r);
        }
        // Pass the receiver itself, so `class_prop_receiver` finds a held
        // receiver call (`get().s.lo`, §11.3.2).
        if let ExprKind::MemberAccess(bx_member_access14) = &e.kind {
            let (expr, member) = (&bx_member_access14.expr, &bx_member_access14.member);
            return self.class_agg_member_parts(expr, &member.name);
        }
        let (base, field) = Self::split_trailing_member(e)?;
        self.class_agg_member_parts(&base, &field)
    }

    /// Resolve `<receiver>.<prop><suffix>` where `prop` is an unpacked struct
    /// (or an array of them) and `<suffix>` is any chain of `.member` / `[i]`.
    /// Each leaf gets its own per-instance cell keyed `<prop><suffix>`.
    pub(super) fn class_unpacked_leaf(&mut self, e: &Expression) -> Option<ClassAggRef> {
        // §11.4.2 / §11.3.6: the probe below EVALUATES every index of the
        // chain, and the real read or write evaluates them again. With a side
        // effect in an index (`items[--sp]`, `q[i++].f`) that ran it twice
        // whenever a property name of the chain COULD be a struct — e.g. any
        // `T items[N]` whose type parameter might bind a struct — so a
        // `return items[--sp];` popped two elements. Only probe such a chain
        // when one of its receivers really is an unpacked-struct property.
        if Self::chain_has_impure_index(e) && !self.chain_names_unpacked_struct_prop(e) {
            return None;
        }
        // A dotted reference is an IDENT with a multi-segment path outside a
        // method body and a MemberAccess/Index chain inside one; both shapes
        // reach here, and both used to resolve only one level below the
        // property.
        if let ExprKind::Ident(h) = &e.kind {
            return self.class_unpacked_leaf_ident(h, e.span, "");
        }
        if !matches!(
            e.kind,
            ExprKind::MemberAccess(_) | ExprKind::Index { .. }
        ) {
            return None;
        }
        // Descend to the receiver, recording each candidate base with the
        // suffix that hangs off it.
        let mut chain: Vec<(&Expression, String)> = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access15) => {let (expr, member) = (&bx_member_access15.expr, &bx_member_access15.member);
                    parts.push(format!(".{}", member.name));
                    cur = expr;
                }
                ExprKind::Index { expr, index } => {
                    let i = self.eval_expr(index).to_index()?;
                    parts.push(format!("[{}]", i));
                    cur = expr;
                }
                _ => break,
            }
            let mut p = parts.clone();
            p.reverse();
            chain.push((cur, p.concat()));
        }
        // Innermost receiver first: `obj` alone only names a property under an
        // implicit `this`, and that candidate is rejected when its type is not
        // an unpacked struct.
        for (base, suffix) in chain.into_iter().rev() {
            if let Some(r) = self.class_unpacked_leaf_at(base, &suffix) {
                return Some(r);
            }
            // The chain may bottom out at a DOTTED ident (`c.am.arr` beneath a
            // trailing `[1]`), whose own segments still need splitting into
            // receiver / property / leaf path.
            if let ExprKind::Ident(h) = &base.kind {
                if let Some(r) = self.class_unpacked_leaf_ident(h, base.span, &suffix) {
                    return Some(r);
                }
            }
        }
        None
    }

    /// Whether an index or select of the member/index chain `e` (not of a
    /// receiver's own sub-expressions) has a side effect.
    pub(super) fn chain_has_impure_index(e: &Expression) -> bool {
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access16) => { let expr = &bx_member_access16.expr; cur = expr },
                ExprKind::Index { expr, index } => {
                    if !Self::cond_expr_is_effect_free(index, false) {
                        return true;
                    }
                    cur = expr;
                }
                ExprKind::Ident(h) => {
                    return h.path.iter().any(|s| {
                        s.selects
                            .iter()
                            .any(|x| !Self::cond_expr_is_effect_free(x, false))
                    });
                }
                _ => return false,
            }
        }
    }

    /// Whether some receiver of the chain `e` is an unpacked-struct class
    /// property that spreads member-wise, found WITHOUT evaluating any index
    /// of the chain (see `class_unpacked_leaf`).
    #[inline(never)]
    pub(super) fn chain_names_unpacked_struct_prop(&mut self, e: &Expression) -> bool {
        let mut bases: Vec<Expression> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access17) => {let expr = &bx_member_access17.expr;
                    cur = expr;
                    if !matches!(cur.kind, ExprKind::Ident(_)) {
                        bases.push(cur.clone());
                    }
                 },
            ExprKind::Index { expr, .. } => {
                    cur = expr;
                    if !matches!(cur.kind, ExprKind::Ident(_)) {
                        bases.push(cur.clone());
                    }
                 }
                _ => break,
            }
        }
        if let ExprKind::Ident(h) = &cur.kind {
            for k in 0..h.path.len() {
                let mut base_h = h.clone();
                base_h.path.truncate(k + 1);
                if let Some(seg) = base_h.path.last_mut() {
                    seg.selects.clear();
                }
                base_h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
                base_h.cached_resolved_name = crate::ast::cache::NameCache::new();
                bases.push(Expression::new(ExprKind::Ident(Box::new(*base_h)), cur.span));
            }
        }
        for base in &bases {
            if !Self::receiver_prop_name(base).is_some_and(|p| self.struct_prop_name_possible(p)) {
                continue;
            }
            if Self::chain_has_impure_index(base) {
                // A receiver with its own side effect: keep the old probe.
                return true;
            }
            let Some((handle, prop)) = self.class_prop_receiver(base) else {
                continue;
            };
            if self
                .class_prop_struct(handle, &prop)
                .is_some_and(|su| Self::spreads_member_wise(&su))
            {
                return true;
            }
        }
        false
    }

    /// Candidate splits of a dotted identifier: each segment in turn is taken
    /// as the property, with everything after it (plus `extra`) as the leaf
    /// path. Segment 0 covers an implicit `this`.
    pub(super) fn class_unpacked_leaf_ident(
        &mut self,
        h: &crate::ast::expr::HierarchicalIdentifier,
        span: crate::ast::Span,
        extra: &str,
    ) -> Option<ClassAggRef> {
        for k in 0..h.path.len() {
            if k + 1 == h.path.len() && extra.is_empty() && h.path[k].selects.is_empty() {
                continue; // nothing left to address below the property
            }
            let mut suffix = String::new();
            let mut ok = true;
            for sel in &h.path[k].selects {
                match self.eval_expr(sel).to_index() {
                    Some(i) => suffix.push_str(&format!("[{}]", i)),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            for seg in &h.path[k + 1..] {
                if !ok {
                    break;
                }
                suffix.push_str(&format!(".{}", seg.name.name));
                for sel in &seg.selects {
                    match self.eval_expr(sel).to_index() {
                        Some(i) => suffix.push_str(&format!("[{}]", i)),
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
            }
            if !ok {
                continue;
            }
            suffix.push_str(extra);
            if suffix.is_empty() {
                continue;
            }
            let mut base_h = h.clone();
            base_h.path.truncate(k + 1);
            if let Some(seg) = base_h.path.last_mut() {
                seg.selects.clear();
            }
            base_h.cached_signal_id = crate::ast::cache::SignalCache::new(None);
            base_h.cached_resolved_name = crate::ast::cache::NameCache::new();
            let base = Expression::new(ExprKind::Ident(Box::new(base_h)), span);
            if let Some(r) = self.class_unpacked_leaf_at(&base, &suffix) {
                return Some(r);
            }
        }
        None
    }

    /// The `.member` / `[index]` steps of a leaf suffix such as
    /// `.item[1].key`; `None` for anything else.
    fn member_suffix_steps(suffix: &str) -> Option<Vec<MemberSel>> {
        let mut steps = Vec::new();
        let mut rest = suffix;
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('.') {
                let end = r.find(['.', '[']).unwrap_or(r.len());
                if end == 0 {
                    return None;
                }
                steps.push(MemberSel::Member(r[..end].to_string()));
                rest = &r[end..];
            } else if let Some(r) = rest.strip_prefix('[') {
                let end = r.find(']')?;
                steps.push(MemberSel::Index(r[..end].parse().ok()?));
                rest = &r[end + 1..];
            } else {
                return None;
            }
        }
        Some(steps)
    }

    /// §7.2, §8.4: the class-handle member of an unpacked-struct class
    /// property that `e` names (`r.h`, `o.r.h`, `r.in.h`, `r.hs[1]`): its
    /// cell and the class its declaration names. `None` for any other
    /// expression, a leaf of another type included.
    pub(super) fn struct_handle_leaf(&mut self, e: &Expression) -> Option<(ClassAggRef, String)> {
        if self.no_class_objects() || !self.chain_may_name_struct_prop(e) {
            return None;
        }
        let r = self.class_unpacked_leaf(e)?;
        let ClassAggRef::Unpacked { handle, key, .. } = &r else {
            return None;
        };
        let cls = self.unpacked_leaf_class(*handle, key)?;
        Some((r, cls))
    }

    /// The live object a class-handle member of an unpacked-struct class
    /// property refers to (see `struct_handle_leaf`); `None` for a null
    /// handle.
    pub(super) fn struct_handle_leaf_object(&mut self, e: &Expression) -> Option<usize> {
        let (r, _) = self.struct_handle_leaf(e)?;
        let h = self.read_class_agg(&r).to_u64()? as usize;
        (h != 0 && self.heap.get(h).is_some_and(|o| o.is_some())).then_some(h)
    }

    /// §7.2, §8.4: the value of `<leaf>.<member>` where `<leaf>` is a
    /// class-handle member of an unpacked-struct class property and
    /// `<member>` a property of the object it refers to (`o.r.h.k`).
    pub(super) fn struct_handle_leaf_member(&mut self, e: &Expression) -> Option<Value> {
        if self.no_class_objects() || !self.chain_may_name_struct_prop(e) {
            return None;
        }
        let (recv, member) = Self::split_trailing_member(e)?;
        let h = self.struct_handle_chain_object(&recv)?;
        self.read_member_value(h, &member)
    }

    /// §7.2, §8.4: `segs` names an unpacked-struct property of `handle` and
    /// then members down to a class-handle member (`r.h`, `r.in.h`, no
    /// selects): the object that member refers to and how many segments
    /// name it. `None` when `segs[0]` is no such property, the path ends
    /// before a handle member, or the handle is null.
    pub(super) fn struct_prop_handle_walk(
        &self,
        handle: usize,
        segs: &[&str],
    ) -> Option<(usize, usize)> {
        let prop = *segs.first()?;
        let su = self.class_prop_struct(handle, prop)?;
        if !Self::spreads_member_wise(&su) {
            return None;
        }
        let mut level = (*su).clone();
        let mut key = prop.to_string();
        for (j, seg) in segs.iter().enumerate().skip(1) {
            let (dt, dims) = Self::struct_member_decl(&level, seg)?;
            if !dims.is_empty() {
                return None;
            }
            key.push('.');
            key.push_str(seg);
            if let Some(inner) = self.unpacked_struct_of(&dt) {
                level = inner;
                continue;
            }
            if !Self::dt_is_class_handle(&dt, &self.module) {
                return None;
            }
            let h = self
                .read_class_agg(&ClassAggRef::Unpacked { handle, key, w: 32 })
                .to_u64()? as usize;
            return (h != 0 && self.heap.get(h).is_some_and(|o| o.is_some())).then_some((h, j + 1));
        }
        None
    }

    /// §18.4: the live objects behind the `rand` class-handle members of the
    /// unpacked-struct property `prop` of `handle`, as (`prop.member`,
    /// object). Array members and members of nested structs are not listed.
    pub(super) fn struct_rand_handle_members(
        &self,
        handle: usize,
        prop: &str,
    ) -> Vec<(String, usize)> {
        let Some(su) = self.class_prop_struct(handle, prop) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for m in &su.members {
            if m.rand_qualifier.is_none() || !Self::dt_is_class_handle(&m.data_type, &self.module) {
                continue;
            }
            for d in m.declarators.iter().filter(|d| d.dimensions.is_empty()) {
                let key = format!("{}.{}", prop, d.name.name);
                let cell = ClassAggRef::Unpacked {
                    handle,
                    key: key.clone(),
                    w: 32,
                };
                let h = self.read_class_agg(&cell).to_u64().unwrap_or(0) as usize;
                if h != 0 && h != handle && self.heap.get(h).is_some_and(|o| o.is_some()) {
                    out.push((key, h));
                }
            }
        }
        out
    }

    /// The object the receiver chain `e` refers to when it passes through a
    /// class-handle member of an unpacked-struct class property: the member
    /// itself (`r.h`) or a handle property reached from it (`r.h.lf`,
    /// `o.r.h.lf.next`).
    pub(super) fn struct_handle_chain_object(&mut self, e: &Expression) -> Option<usize> {
        if let Some(h) = self.struct_handle_leaf_object(e) {
            return Some(h);
        }
        let (recv, member) = Self::split_trailing_member(e)?;
        let h = self.struct_handle_chain_object(&recv)?;
        let tn = self.class_prop_type_name(h, &member)?;
        self.resolve_typeref_class_name_str(&tn)?;
        self.member_handle(h, &member)
            .filter(|&n| n != 0 && self.heap.get(n).is_some_and(|o| o.is_some()))
    }

    /// The declared class of the leaf cell `key` (`r.h`, `o.hs[1]`,
    /// `ra[0].in.h`) of an unpacked-struct property of `handle`.
    fn unpacked_leaf_class(&self, handle: usize, key: &str) -> Option<String> {
        let (prop, suffix) = key.split_at(key.find(['.', '['])?);
        let su = self.class_prop_struct(handle, prop)?;
        let mut level = (*su).clone();
        let mut dt: Option<DataType> = None;
        for step in Self::member_suffix_steps(suffix)? {
            match step {
                MemberSel::Member(m) => {
                    if let Some(d) = dt.take() {
                        level = self.unpacked_struct_of(&d)?;
                    }
                    dt = Some(Self::struct_member_decl(&level, &m)?.0);
                }
                MemberSel::Index(_) => {}
                MemberSel::Range { .. } => return None,
            }
        }
        let dt = dt?;
        if !Self::dt_is_class_handle(&dt, &self.module) {
            return None;
        }
        match super::elaborate::resolve_typedef_chain(&dt, &self.module.typedef_types) {
            DataType::TypeReference { name, .. } => Some(name.name.name.clone()),
            _ => None,
        }
    }

    /// The heap-backed value of a fully scoped class-array leaf.
    pub(super) fn class_array_heap_leaf(&self, handle: usize, key: &str) -> Option<Value> {
        let (_, member) = key.split_once('#')?;
        self.heap.get(handle)?.as_ref()?.read_prop(member).cloned()
    }

    fn class_agg_key_shortreal(&self, handle: usize, key: &str) -> bool {
        let suffix_path = key.split_once('#').map_or(key, |(_, rest)| rest);
        let Some((head, rest)) = suffix_path.split_once('.') else {
            return false;
        };
        let prop = head.split('[').next().unwrap_or(head);
        let Some(Some(inst)) = self.heap.get(handle) else {
            return false;
        };
        let mut cur_cls = Some(inst.class_name.as_str());
        let mut prop_dt: Option<&DataType> = None;
        while let Some(cn) = cur_cls {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if let Some(dt) = cd.property_types.get(prop) {
                prop_dt = Some(match dt {
                    DataType::TypeReference { name, .. } => {
                        cd.typedef_targets.get(&name.name.name).unwrap_or(dt)
                    }
                    _ => dt,
                });
                break;
            }
            cur_cls = cd.extends.as_deref();
        }
        let Some(mut cur_dt) = prop_dt.cloned() else {
            return false;
        };
        for seg in rest.split('.') {
            let m = seg.split('[').next().unwrap_or(seg);
            let next = match self.resolve_dt_ref(&cur_dt) {
                DataType::Struct(su) => {
                    Self::struct_member_decl_ref(su, m).map(|(mdt, _)| mdt.clone())
                }
                _ => None,
            };
            let Some(n) = next else {
                return false;
            };
            cur_dt = n;
        }
        super::elaborate::is_type_shortreal_resolved(&cur_dt, &self.module.typedef_types)
    }

    /// §7.2: the width of the storage leaf of `su` that the key suffix
    /// `suffix` (`.m0`, `.a[1].b`) names, one of the keys
    /// `unpacked_struct_leaf_keys` lists (nested unpacked structs and fixed
    /// member dimensions expanded the same way, and the `.` marker first).
    /// `None` when it names none. Walks the members the suffix names only: listing every leaf to
    /// find one cost a member read time in the size of the struct.
    pub(super) fn unpacked_struct_leaf_width(
        &self,
        su: &crate::ast::types::StructUnionType,
        suffix: &str,
        depth: u32,
    ) -> Option<u32> {
        if depth > 8 {
            return None;
        }
        // The `<base>.` marker the leaf list starts with (zero width), which
        // `class_unpacked_elem_is_heap_owned` probes for an element.
        if depth == 0 && suffix == "." {
            return Some(0);
        }
        let rest = suffix.strip_prefix('.')?;
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        let (name, mut rest) = rest.split_at(end);
        let (m, md) = su.members.iter().find_map(|m| {
            m.declarators
                .iter()
                .find(|d| d.name.name == name)
                .map(|d| (m, d))
        })?;
        let dims = self.member_dims(&m.data_type, &md.dimensions);
        if let Some(tups) = self.member_elem_indices(&dims) {
            let mut tup: Vec<i64> = Vec::new();
            while let Some(r) = rest.strip_prefix('[') {
                let close = r.find(']')?;
                tup.push(r[..close].parse().ok()?);
                rest = &r[close + 1..];
            }
            if !tups.contains(&tup) {
                return None;
            }
        }
        match self.resolve_dt_ref(&m.data_type) {
            DataType::Struct(inner) if Self::spreads_member_wise(inner) => {
                self.unpacked_struct_leaf_width(inner, rest, depth + 1)
            }
            _ if rest.is_empty() => Some(super::elaborate::resolve_type_width(
                &m.data_type,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )),
            _ => None,
        }
    }

    /// One candidate split: `base` names the property, `suffix` addresses a
    /// leaf beneath it. `None` when the property is not an unpacked struct or
    /// the suffix names no leaf of it — which is what lets the caller try
    /// successive split points without guessing.
    pub(super) fn class_unpacked_leaf_at(
        &mut self,
        base: &Expression,
        suffix: &str,
    ) -> Option<ClassAggRef> {
        if !Self::receiver_prop_name(base).is_some_and(|p| self.struct_prop_name_possible(p)) {
            return None;
        }
        let (handle, prop) = self.class_prop_receiver(base)?;
        let su = self.class_prop_struct(handle, &prop)?;
        if !Self::spreads_member_wise(&su) {
            return None;
        }
        // §7.4.5: every leading index selects a dimension of the
        // property before the suffix selects a field of the element.
        let index_end = suffix.find('.').unwrap_or(suffix.len());
        let indices = &suffix[..index_end];
        let scoped = if indices.contains("][") {
            let scoped = format!("{handle}#{prop}");
            let (dims, _) = self.unpacked_decl_shape(&scoped)?;
            let mut indices = indices.strip_prefix('[')?.strip_suffix(']')?.split("][");
            for (left, right) in dims {
                let index = indices.next()?.parse::<i64>().ok()?;
                if !(left.min(right)..=left.max(right)).contains(&index) {
                    return None;
                }
            }
            if indices.next().is_some() {
                return None;
            }
            Some(scoped)
        } else {
            None
        };
        let Some(w) = self.unpacked_struct_leaf_width(&su, &suffix[index_end..], 0) else {
            // §7.2.1: not a leaf of its own — a member below a packed
            // struct/union member (`s.e.key`) slices that member's cell.
            if !suffix.starts_with('.') {
                return None;
            }
            let steps = Self::member_suffix_steps(suffix)?;
            return self.unpacked_member_select(handle, &prop, &su, &steps);
        };
        if let Some(scoped) = scoped {
            // Multidimensional property patterns already use flat cells.
            return Some(ClassAggRef::Flat {
                handle,
                key: format!("{scoped}{suffix}"),
                w: w.max(1),
            });
        }
        Some(ClassAggRef::Unpacked {
            handle,
            key: format!("{}{}", prop, suffix),
            w: w.max(1),
        })
    }

    /// §18.4/§7.4.1: resolve an INDEXED or PART-SELECTED member of a class
    /// property's struct — `<obj>.<prop>.<mem>[i]`, `...[i][h:l]`, any member
    /// nesting depth — to the storage it aliases. `class_packed_elem_ref`
    /// resolves only a DIRECTLY-DECLARED packed-array property and
    /// `class_agg_member_parts` only a whole member with no selects, so an
    /// index below the member fell through to a plain BIT-select: the read
    /// came back as one bit and the indexed WRITE was dropped entirely (a
    /// driver class filling a packet struct element-by-element then drove
    /// all-zero data beats). Both parse shapes route here: the method-scope
    /// `MemberAccess`/`Index` chain and the module-scope flattened ident
    /// with segment selects. `None` when the chain names no struct property,
    /// the member is a COLLECTION (the collection machinery owns it), or an
    /// index is out of range or unknown.
    pub(super) fn class_member_select_ref(&mut self, e: &Expression) -> Option<ClassAggRef> {
        if self.no_class_objects() {
            return None;
        }
        // Phase 1 — STRUCTURE ONLY: peel selects and member accesses off the
        // outside WITHOUT evaluating anything; the rooted identifier below
        // contributes its segments and their selects. Nothing is evaluated
        // until a receiver/property boundary is known to resolve, so a chain
        // rooted at a plain signal or a non-struct property never pays for
        // its index expressions.
        let mut peeled: Vec<PendingSel> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    peeled.push(PendingSel::Index(index));
                    cur = expr;
                }
                ExprKind::RangeSelect(bx_range_select3) => {let (expr, kind, left, right) = (&bx_range_select3.expr, &bx_range_select3.kind, &bx_range_select3.left, &bx_range_select3.right);
                    peeled.push(PendingSel::Range {
                        kind: *kind,
                        left,
                        right,
                    });
                    cur = expr;
                }
                ExprKind::MemberAccess(bx_member_access18) => {let (expr, member) = (&bx_member_access18.expr, &bx_member_access18.member);
                    peeled.push(PendingSel::Member(member.name.as_str()));
                    cur = expr;
                }
                _ => break,
            }
        }
        // §8.11: a chain rooted at `this` (`this.a[0].valid` in a method
        // parses as a MemberAccess over `This`): the property is the member
        // just above `this`, the object is the one executing (#928).
        if let ExprKind::This = &cur.kind {
            let Some(PendingSel::Member(prop)) = peeled.last() else {
                return None;
            };
            if peeled.len() < 2 {
                return None; // a whole property: not this walk's case
            }
            let prop = prop.to_string();
            let handle = self
                .this_stack
                .last()
                .copied()
                .flatten()
                .filter(|&h| h != 0)?;
            let su = self.class_prop_struct(handle, &prop)?;
            let below: Vec<PendingSel> = peeled[..peeled.len() - 1].iter().rev().cloned().collect();
            let steps = self.pending_select_steps(&below)?;
            if Self::spreads_member_wise(&su) {
                return self.unpacked_member_select(handle, &prop, &su, &steps);
            }
            return self.packed_member_select(handle, &prop, &su, &steps);
        }
        let ExprKind::Ident(h) = &cur.kind else {
            return None;
        };
        if peeled.is_empty() && h.path.iter().all(|s| s.selects.is_empty()) && h.path.len() < 4 {
            // A whole member with no selects is `class_agg_member_parts`' case
            // (via `split_trailing_member`) — do not pay the walk for it.
            // That handles ONE member below the property (`obj.prop.m`); a
            // module-scope NESTED member (`obj.prop.m.n`, four segments)
            // needs the walk, or its write went to name-keyed storage that
            // every object shared and a method never saw.
            return None;
        }
        // Root-first pending steps: every segment, then that segment's
        // selects.
        let mut pending: Vec<PendingSel> = Vec::with_capacity(h.path.len() + peeled.len());
        for seg in &h.path {
            pending.push(PendingSel::Member(seg.name.name.as_str()));
            for sel in &seg.selects {
                match &sel.kind {
                    ExprKind::RangeSelect(bx_range_select4) => {let (kind, left, right) = (&bx_range_select4.kind, &bx_range_select4.left, &bx_range_select4.right);
                        pending.push(PendingSel::Range {
                            kind: *kind,
                            left,
                            right,
                        });
                    }
                    _ => {
                        pending.push(PendingSel::Index(sel));
                    }
                }
            }
        }
        pending.extend(peeled.into_iter().rev());
        // Phase 2 — RECEIVER FIRST: resolve some boundary of the leading
        // member run to a struct-valued property before any select is
        // evaluated. `class_member_select_split` re-runs this resolution
        // below — ident-handle lookups, cheap next to evaluating the index
        // expressions Phase 3 would otherwise have paid for up front.
        let mut lead = 0usize;
        while lead < pending.len() && matches!(pending[lead], PendingSel::Member(_)) {
            lead += 1;
        }
        let mut rooted = false;
        for k in 0..lead {
            if k + 1 >= pending.len() {
                break; // nothing may hang below the base
            }
            let bh = Self::member_prefix_hier(
                h,
                k,
                |idx| match pending.get(idx) {
                    Some(PendingSel::Member(m)) => Some((*m).to_string()),
                    _ => None,
                },
                cur.span,
            );
            let base = Expression::new(ExprKind::Ident(Box::new(bh)), cur.span);
            let Some((handle, prop)) = self.class_prop_receiver(&base) else {
                continue;
            };
            if self.class_prop_struct(handle, &prop).is_some() {
                rooted = true;
                break;
            }
        }
        if !rooted {
            return None;
        }
        // Phase 3 — evaluate the selects (§11.5.1: an unknown index selects
        // nothing) and walk.
        let steps = self.pending_select_steps(&pending)?;
        self.class_member_select_split(h, cur.span, &steps)
    }

    /// Build a hierarchical prefix identifier up to segment `k` (inclusive),
    /// appending any trailing `MemberAccess` segments that were peeled into
    /// `pending`/`steps` beyond `h.path.len()`.
    fn member_prefix_hier(
        h: &crate::ast::expr::HierarchicalIdentifier,
        k: usize,
        member_name_at: impl Fn(usize) -> Option<String>,
        span: crate::ast::Span,
    ) -> crate::ast::expr::HierarchicalIdentifier {
        let mut bh = h.clone();
        if k < bh.path.len() {
            bh.path.truncate(k + 1);
            if let Some(seg) = bh.path.last_mut() {
                seg.selects.clear();
            }
        } else {
            for idx in bh.path.len()..=k {
                if let Some(name) = member_name_at(idx) {
                    bh.path.push(crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier { name, span },
                        selects: Vec::new(),
                        scoped: false,
                    });
                }
            }
        }
        bh.cached_signal_id = crate::ast::cache::SignalCache::new(None);
        bh.cached_resolved_name = crate::ast::cache::NameCache::new();
        bh
    }

    /// The root-first `pending` steps with every select evaluated (§11.5.1:
    /// an unknown or real index selects nothing — `None`).
    fn pending_select_steps(&mut self, pending: &[PendingSel]) -> Option<Vec<MemberSel>> {
        let mut steps: Vec<MemberSel> = Vec::with_capacity(pending.len());
        for p in pending {
            match p {
                PendingSel::Member(m) => steps.push(MemberSel::Member(m.to_string())),
                PendingSel::Index(ix) => {
                    let iv = self.eval_expr(ix);
                    if iv.is_real || iv.has_xz() {
                        return None;
                    }
                    steps.push(MemberSel::Index(iv.to_i64()?));
                }
                PendingSel::Range { kind, left, right } => {
                    let lv = self.eval_expr(left);
                    let rv = self.eval_expr(right);
                    if lv.is_real || rv.is_real || lv.has_xz() || rv.has_xz() {
                        return None;
                    }
                    steps.push(MemberSel::Range {
                        kind: *kind,
                        l: lv.to_i64()?,
                        r: rv.to_i64()?,
                    });
                }
            }
        }
        Some(steps)
    }

    /// Split the root-first `steps` built by [`class_member_select_ref`] into
    /// a receiver base — a flat ident naming `obj.prop`, or a bare `prop`
    /// under an implicit `this` — and the member path hanging below it, then
    /// resolve that path into aggregate storage. Every boundary inside the
    /// leading run of member names is a candidate: `bd.pkt.mem[i]` roots at
    /// `bd.pkt`, `pkt.mem[i]` at `this.pkt`. Boundaries are tried innermost
    /// first (matching [`class_unpacked_leaf`]'s chain order), so a bare
    /// first segment that is a local variable or a non-struct property is
    /// rejected cheaply before any receiver evaluation happens.
    pub(super) fn class_member_select_split(
        &mut self,
        h: &crate::ast::expr::HierarchicalIdentifier,
        span: crate::ast::Span,
        steps: &[MemberSel],
    ) -> Option<ClassAggRef> {
        // A boundary past the leading `Member` run would leave a select on
        // the base ident, which `class_prop_receiver` never accepts.
        let mut lead = 0usize;
        while lead < steps.len() && matches!(steps[lead], MemberSel::Member(_)) {
            lead += 1;
        }
        for k in 0..lead {
            if k + 1 >= steps.len() {
                break; // nothing may hang below the base
            }
            let bh = Self::member_prefix_hier(
                h,
                k,
                |idx| match steps.get(idx) {
                    Some(MemberSel::Member(m)) => Some(m.clone()),
                    _ => None,
                },
                span,
            );
            let base = Expression::new(ExprKind::Ident(Box::new(bh)), span);
            let Some((handle, prop)) = self.class_prop_receiver(&base) else {
                continue;
            };
            let Some(su) = self.class_prop_struct(handle, &prop) else {
                continue;
            };
            let rest = &steps[k + 1..];
            // §7.4.5: a fixed array of structs indexes the PROPERTY before
            // selecting a member of its element. Peel that element index so
            // the unpacked-struct walker addresses `prop[i].member`, not a
            // dimension of the first member.
            if Self::spreads_member_wise(&su)
                && let Some(MemberSel::Index(idx)) = rest.first()
                && let Some(Some(inst)) = self.heap.get(handle)
                && let Some(owners) = self.prop_owners(&inst.class_name).get(&prop)
                && (owners.1.array_properties.contains_key(&prop)
                    || owners.1.array_nd_properties.contains_key(&prop))
            {
                let elem_prop = format!("{prop}[{idx}]");
                if let Some(r) =
                    self.unpacked_member_select(handle, &elem_prop, &su, &rest[1..])
                {
                    return Some(r);
                }
                continue;
            }
            // §7.2: an unpacked struct — one cell per leaf, walked below.
            if Self::spreads_member_wise(&su) {
                if let Some(r) = self.unpacked_member_select(handle, &prop, &su, rest) {
                    return Some(r);
                }
                continue;
            }
            // §18.4: a packed struct/union — members are bit slices of the
            // property's one integral value.
            if let Some(r) = self.packed_member_select(handle, &prop, &su, rest) {
                return Some(r);
            }
        }
        None
    }

    /// Walk the member path below an UNPACKED-struct class property, where
    /// every leaf is its own per-instance cell keyed `<prop>.<m>...` — the
    /// same keys [`unpacked_struct_leaves`] enumerates. Index steps over a
    /// member's fixed unpacked dimensions step from cell to cell; once those
    /// are consumed (and on a packed-array or vector member, which is ONE
    /// cell, §7.4.1) they address packed-dimension slots inside the cell,
    /// and a part-select ends the walk with a bit slice of it. `None` when
    /// the path leaves that model: a member whose declarator carries a
    /// dynamic/queue/associative dimension (the collection machinery owns
    /// it), a select at struct level (an array-of-structs property — the
    /// suffix resolver owns it), a sub-array reference, or an index out of
    /// range.
    pub(super) fn unpacked_member_select(
        &mut self,
        handle: usize,
        prop: &str,
        su: &crate::ast::types::StructUnionType,
        rest: &[MemberSel],
    ) -> Option<ClassAggRef> {
        let inst_params = self.instance_param_scope(handle);
        let mut key = prop.to_string();
        let mut level = su.clone();
        let mut i = 0usize;
        loop {
            let MemberSel::Member(mname) = rest.get(i)? else {
                return None;
            };
            let mname = mname.as_str();
            let (dt, dims) = Self::struct_member_decl(&level, mname)?;
            if Self::coll_kind_of(&dims).is_some() {
                return None;
            }
            key.push('.');
            key.push_str(mname);
            let nested = self.unpacked_struct_of(&dt);
            // Fixed unpacked dimensions of the member: one Index step per
            // dimension, each stepping to that element's own cell. When the
            // bounds do not const-resolve, the leaf enumeration stores the
            // member as ONE cell — leave the indices to the packed-slot
            // math below instead.
            let mut consumed = 0usize;
            if !dims.is_empty() {
                if let Some(lists) = self.member_dim_indices(&dims) {
                    while consumed < dims.len() {
                        let Some(MemberSel::Index(idx)) = rest.get(i + 1 + consumed) else {
                            break;
                        };
                        if !lists.get(consumed)?.contains(idx) {
                            return None; // out of range
                        }
                        key.push_str(&format!("[{}]", idx));
                        consumed += 1;
                    }
                    if consumed < dims.len() {
                        return None; // a sub-array of the member, not one cell
                    }
                }
            }
            i += 1 + consumed;
            if let Some(inner) = nested {
                level = inner;
                continue;
            }
            // Leaf: the cell width is the member's PACKED width — its
            // declarator dimensions became `[i]` key parts above.
            let mw = resolve_type_width(
                &dt,
                Some(&self.module.parameters),
                Some(&self.module.typedefs),
            )
            .max(1);
            let tail = &rest[i..];
            if tail.is_empty() {
                return Some(ClassAggRef::Unpacked { handle, key, w: mw });
            }
            // §7.2.1/§7.3.1: a member of a PACKED struct or union member (or
            // of an element of a packed array of them) is a bit slice of that
            // member's one cell, as it is of a packed-struct variable; it has
            // no cell of its own.
            if tail.iter().any(|s| matches!(s, MemberSel::Member(_)))
                && let Some(inner) = self.packed_struct_with_dims(&dt).map(|s| s.into_owned())
                && !Self::spreads_member_wise(&inner)
            {
                let (fields, iw) = self.packed_agg_layout_with(&inner, &inst_params);
                let ClassAggRef::Packed { off, w, .. } = self.packed_member_walk(
                    handle,
                    &key,
                    &inner,
                    &inner,
                    &fields,
                    iw.max(1),
                    &inst_params,
                    tail,
                    0,
                    mw,
                )?
                else {
                    return None;
                };
                if off.checked_add(w)? > mw {
                    return None;
                }
                return Some(ClassAggRef::UnpackedSlice {
                    handle,
                    key,
                    off,
                    w,
                    cell_w: mw,
                });
            }
            let (off, w) = self.packed_array_slice(&dt, &inst_params, mw, tail)?;
            return Some(ClassAggRef::UnpackedSlice {
                handle,
                key,
                off,
                w,
                cell_w: mw,
            });
        }
    }

    /// Cache layouts only for shared class declarations. The key includes the
    /// current value parameters, including four-state bits; runtime object
    /// fields, captures and randomization modes are never cached.
    fn class_packed_layout(
        &self,
        su: &Rc<crate::ast::types::StructUnionType>,
        value_params: &[(String, Value)],
    ) -> Rc<PackedAggregateLayout> {
        let key = Rc::as_ptr(su) as usize;
        if let Some(entry) = self.class_packed_layout_cache.borrow().get(&key)
            && let Some((_, layout)) = entry.variants.iter().find(|(p, _)| p == value_params)
        {
            return Rc::clone(layout);
        }
        let vp_map: HashMap<String, Value>;
        let layout = if value_params.is_empty() {
            Rc::new(self.packed_agg_layout_with(su, &self.module.parameters))
        } else {
            vp_map = value_params.iter().cloned().collect();
            let params = super::elaborate::ParamEnv::Overlay {
                base: &vp_map,
                top: &self.module.parameters,
            };
            Rc::new(self.packed_agg_layout_with(su, &params))
        };
        self.aggregate_type_work[1].set(self.aggregate_type_work[1].get() + 1);
        self.class_packed_layout_cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| ClassPackedLayouts {
                _declaration: Rc::clone(su),
                variants: Vec::new(),
            })
            .variants
            .push((value_params.to_vec(), Rc::clone(&layout)));
        layout
    }

    /// Walk the member path below a PACKED-struct/union class property,
    /// whose members are bit slices of the property's one integral value.
    /// Each member step descends at its field offset (every member of a
    /// union aliases offset 0, §7.3.1); index and part-select steps below
    /// the member address packed-dimension slots of its slice. `None` when
    /// the path leaves the layout: an unknown member, an unpacked dimension
    /// on a member (not a packed aggregate), a select at struct level, or a
    /// slot out of range.
    pub(super) fn packed_member_select(
        &mut self,
        handle: usize,
        prop: &str,
        su: &Rc<crate::ast::types::StructUnionType>,
        rest: &[MemberSel],
    ) -> Option<ClassAggRef> {
        let value_params = self.instance_value_params(handle);
        let layout = self.class_packed_layout(su, &value_params);
        let elem_w = layout.1.max(1);
        let vp_map: HashMap<String, Value>;
        let inst_params = if value_params.is_empty() {
            super::elaborate::ParamEnv::Single(&self.module.parameters)
        } else {
            vp_map = value_params.into_iter().collect();
            super::elaborate::ParamEnv::Overlay {
                base: &vp_map,
                top: &self.module.parameters,
            }
        };
        // §7.4.1: a struct type with packed dimensions (`cand_t [0:2] a`) is
        // a packed array of structs; the property holds every element.
        let total = Self::packed_struct_array_width(su, elem_w, &inst_params)?;
        self.packed_member_walk(
            handle,
            prop,
            su,
            su,
            &layout.0,
            elem_w,
            &inst_params,
            rest,
            0,
            total,
        )
    }

    /// Width of the packed struct `su` with its packed `dimensions` (§7.4.1):
    /// `elem_w` — the width of ONE struct — times every dimension's element
    /// count. `None` when a bound does not const-evaluate under `params`.
    pub(super) fn packed_struct_array_width<P: super::elaborate::ParamLookup>(
        su: &crate::ast::types::StructUnionType,
        elem_w: u32,
        params: &P,
    ) -> Option<u32> {
        if su.dimensions.is_empty() {
            return Some(elem_w);
        }
        let dims = Self::packed_range_bounds(&su.dimensions, params)?;
        let count = dims.iter().try_fold(1u64, |n, &(l, r)| {
            n.checked_mul((l - r).unsigned_abs().checked_add(1)?)
        })?;
        u32::try_from(u64::from(elem_w).checked_mul(count)?).ok()
    }

    /// One level of [`packed_member_select`]'s walk: `level` is the packed
    /// struct/union whose fields `layout` lays out (`elem_w` bits for one
    /// struct), `rest` the steps still to resolve, `off` the bit offset of
    /// this level inside the `total`-bit property. The level's own packed
    /// dimensions (`cand_t [0:2]`, a `nest_t [1:0] sub` member) are indexed
    /// first, outermost first, one `Index` step per dimension; an ascending
    /// range puts its left index at the MS end, as `packed_array_slice` does
    /// (§7.4.1). Fewer indices than dimensions leave a whole sub-array (the
    /// run of its elements); a part-select over elements or a member of a
    /// sub-array is not modelled here. `root` decides the mixed 2-state rule
    /// for the leaf.
    #[allow(clippy::too_many_arguments)]
    fn packed_member_walk<P: super::elaborate::ParamLookup>(
        &self,
        handle: usize,
        prop: &str,
        root: &crate::ast::types::StructUnionType,
        level: &crate::ast::types::StructUnionType,
        layout: &[(String, u32, u32)],
        elem_w: u32,
        params: &P,
        rest: &[MemberSel],
        mut off: u32,
        total: u32,
    ) -> Option<ClassAggRef> {
        let packed = |off: u32, w: u32, two_state: bool, signed: bool| {
            Some(ClassAggRef::Packed {
                handle,
                prop: prop.to_string(),
                off,
                w,
                total,
                two_state,
                signed,
            })
        };
        let mut i = 0usize;
        let mut w = elem_w;
        if !level.dimensions.is_empty() {
            let dims = Self::packed_range_bounds(&level.dimensions, params)?;
            w = Self::packed_struct_array_width(level, elem_w, params)?;
            for &(l, r) in &dims {
                match rest.get(i) {
                    Some(MemberSel::Index(idx)) => {
                        if *idx < l.min(r) || *idx > l.max(r) {
                            return None;
                        }
                        let slot = if l >= r { idx - r } else { r - idx };
                        let n = u32::try_from((l - r).unsigned_abs() + 1).ok()?;
                        w = w.checked_div(n)?;
                        off = off.checked_add(u32::try_from(slot).ok()?.checked_mul(w)?)?;
                        i += 1;
                    }
                    None => return packed(off, w, false, false),
                    Some(_) => return None,
                }
            }
        }
        while i < rest.len() {
            let MemberSel::Member(mname) = &rest[i] else {
                return None;
            };
            let (dt, dims) = Self::struct_member_decl_ref(level, mname)?;
            if !dims.is_empty() {
                return None; // an unpacked dimension: not a packed aggregate
            }
            let &(_, moff, mw) = layout.iter().find(|(n, ..)| n == mname)?;
            off += moff;
            w = mw.max(1);
            match self.packed_struct_with_dims(dt) {
                Some(inner) if !Self::spreads_member_wise(&inner) => {
                    let (fields, iw) = self.packed_agg_layout_with(&inner, params);
                    return self.packed_member_walk(
                        handle,
                        prop,
                        root,
                        &inner,
                        &fields,
                        iw.max(1),
                        params,
                        &rest[i + 1..],
                        off,
                        total,
                    );
                }
                _ => {
                    // Leaf: the remaining selects address packed slots / a
                    // bit range of the member's slice.
                    let (o, sw) = self.packed_array_slice(dt, params, w, &rest[i + 1..])?;
                    let two_state = self.class_prop_two_state(handle, prop)
                        || self.mixed_member_two_state(root, dt);
                    // §7.2.1, §11.5.1: the whole member keeps its declared
                    // signedness; a select of it is unsigned.
                    let signed = i + 1 == rest.len()
                        && super::elaborate::is_type_signed_resolved(
                            dt,
                            &self.module.typedef_types,
                        );
                    return packed(off + o, sw, two_state, signed);
                }
            }
        }
        packed(off, w, false, false)
    }

    /// Offset and width — within a `total_w`-bit value whose packed
    /// dimensions come from `dt` — of the element or range the remaining
    /// select steps address: `mem[1]`, `mem[1][7:4]`, `v[3:0]`, `v[2]`.
    /// `rest` may hold `Index` steps followed by at most one `Range`; a
    /// `Member` below a leaf is not a select this resolves. Slot order
    /// matches `class_packed_elem_ref`: a descending `[1:0]` puts index 1
    /// at the MS end, an ascending `[0:1]` puts index 0 there (§7.4.1).
    pub(super) fn packed_array_slice<P: super::elaborate::ParamLookup>(
        &self,
        dt: &DataType,
        params: &P,
        total_w: u32,
        rest: &[MemberSel],
    ) -> Option<(u32, u32)> {
        // Nothing selected below the leaf: the whole member. A member with
        // no packed dimension at all (`logic valid;`) has no bounds to
        // resolve, and used to fail here — so `a[i].valid` (a 1-bit field
        // below an indexed element) resolved to nothing (#928).
        if rest.is_empty() {
            return Some((0, total_w));
        }
        let dims = self.packed_dim_bounds(dt, params)?;
        Self::packed_dims_slice(&dims, total_w, rest)
    }

    /// [`Self::packed_array_slice`] for known dimensions, outermost first.
    pub(super) fn packed_dims_slice(
        dims: &[(i64, i64)],
        total_w: u32,
        rest: &[MemberSel],
    ) -> Option<(u32, u32)> {
        let counts: Vec<u32> = dims
            .iter()
            .map(|&(l, r)| u32::try_from((l - r).unsigned_abs() + 1).ok().unwrap_or(0))
            .collect();
        let mut off = 0u32;
        let mut span = total_w; // width the next step selects within
        let mut d = 0usize;
        let mut i = 0usize;
        while i < rest.len() {
            match &rest[i] {
                MemberSel::Index(idx) => {
                    let &(l, r) = dims.get(d)?;
                    if *idx < l.min(r) || *idx > l.max(r) {
                        return None;
                    }
                    let slot = if l >= r { idx - r } else { r - idx };
                    span = span.checked_div(counts.get(d).copied().unwrap_or(1).max(1))?;
                    off = off.checked_add((slot as u32).checked_mul(span)?)?;
                    d += 1;
                    i += 1;
                }
                MemberSel::Range { kind, l, r } if d < dims.len() => {
                    // §7.4.1, §11.5.1: a part-select of a packed dimension
                    // addresses that dimension's ELEMENTS in its declared
                    // index order — `lanes[1:2]` and `lanes[0 +: 1]` of a
                    // `lane_t [0:3] lanes` member select whole lanes, not
                    // bits. The innermost dimension's elements are bits.
                    let (dl, dr) = dims[d];
                    let ew = span.checked_div(counts[d].max(1))?;
                    let (a, b) = match kind {
                        RangeKind::Constant => (*l, *r),
                        RangeKind::IndexedUp if *r > 0 => (*l, l.checked_add(*r - 1)?),
                        RangeKind::IndexedDown if *r > 0 => (*l, l.checked_sub(*r - 1)?),
                        _ => return None,
                    };
                    let slot = |e: i64| {
                        (dl.min(dr)..=dl.max(dr))
                            .contains(&e)
                            .then(|| if dl >= dr { e - dr } else { dr - e })
                    };
                    let (sa, sb) = (slot(a)?, slot(b)?);
                    let lo = u32::try_from(sa.min(sb)).ok()?.checked_mul(ew)?;
                    let n = u32::try_from(sa.abs_diff(sb) + 1).ok()?;
                    return Some((off.checked_add(lo)?, n.checked_mul(ew)?));
                }
                MemberSel::Range { kind, l, r } => {
                    let (o, w) = Self::range_within(span, *kind, *l, *r)?;
                    return Some((off.checked_add(o)?, w));
                }
                MemberSel::Member(_) => return None,
            }
        }
        Some((off, span))
    }

    /// Const-resolved `(left, right)` of every PACKED dimension of `dt`,
    /// outermost first — `bit [1:0][7:0]` → `[(1, 0), (7, 0)]`. `None` for
    /// a dimension that does not const-evaluate under `params`, an unsized
    /// one, or a type with no packed dimensions (an integer atom
    /// contributes its own width as one range so bit-selects on it still
    /// resolve; a `real` never does).
    pub(super) fn packed_dim_bounds<P: super::elaborate::ParamLookup>(
        &self,
        dt: &DataType,
        params: &P,
    ) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::DataType as DT;
        // Follow a typedef chain, collecting each level's PACKED dimensions
        // outermost-first, so a member typed through a typedef (`lane_t
        // [0:3]` with `typedef logic [7:0] lane_t;`) gets its array shape as
        // well as a bare vector would.
        let mut out: Vec<(i64, i64)> = Vec::new();
        let mut cur = dt;
        for _ in 0..64 {
            let DT::TypeReference {
                name, dimensions, ..
            } = cur
            else {
                break;
            };
            out.extend(Self::packed_range_bounds(dimensions, params)?);
            cur = self.module.typedef_types.get(&name.name.name)?;
        }
        match cur {
            DT::IntegerVector { dimensions, .. } | DT::Implicit { dimensions, .. } => {
                out.extend(Self::packed_range_bounds(dimensions, params)?);
            }
            DT::IntegerAtom { kind, .. } => {
                let w = match kind {
                    crate::ast::types::IntegerAtomType::Byte => 8,
                    crate::ast::types::IntegerAtomType::ShortInt => 16,
                    crate::ast::types::IntegerAtomType::Int
                    | crate::ast::types::IntegerAtomType::Integer => 32,
                    crate::ast::types::IntegerAtomType::LongInt
                    | crate::ast::types::IntegerAtomType::Time => 64,
                };
                out.push((w as i64 - 1, 0));
            }
            DT::Struct(su) if !su.dimensions.is_empty() => {
                out.extend(Self::packed_range_bounds(&su.dimensions, params)?);
            }
            _ => return None,
        }
        (!out.is_empty()).then_some(out)
    }

    /// Every dimension a select of a `width`-bit packed value of type `dt` can
    /// index, outermost first. Unlike [`Self::packed_dim_bounds`] it looks
    /// through an enum to its base type, and gives an element with no declared
    /// range, such as a packed struct, the range `[w-1:0]` (§7.2.1, §7.4.1).
    pub(super) fn packed_select_dims(&self, dt: &DataType, width: u32) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::DataType as DT;
        let params = &self.module.parameters;
        let mut out: Vec<(i64, i64)> = Vec::new();
        let mut cur = dt;
        for _ in 0..64 {
            let (dims, next) = match cur {
                DT::TypeReference {
                    name, dimensions, ..
                } => (
                    dimensions,
                    Some(self.module.typedef_types.get(&name.name.name)?),
                ),
                DT::Enum(e) => (&e.dimensions, e.base_type.as_deref()),
                DT::IntegerVector { dimensions, .. } | DT::Implicit { dimensions, .. } => {
                    (dimensions, None)
                }
                DT::Struct(su) => (&su.dimensions, None),
                DT::IntegerAtom { .. } => break,
                _ => return None,
            };
            out.extend(Self::packed_range_bounds(dims, params)?);
            let Some(next) = next else { break };
            cur = next;
        }
        let count = out.iter().try_fold(1u32, |n, &(l, r)| {
            n.checked_mul(u32::try_from(l.abs_diff(r) + 1).ok()?)
        })?;
        if width % count != 0 {
            return None;
        }
        let elem = width / count;
        if elem > 1 || matches!(cur, DT::Struct(_)) {
            out.push((i64::from(elem) - 1, 0));
        }
        Some(out)
    }

    /// Const-resolved `(left, right)` of each of `dims`, in order; `None` for
    /// an unsized dimension or a bound that does not const-evaluate.
    pub(super) fn packed_range_bounds<P: super::elaborate::ParamLookup>(
        dims: &[crate::ast::types::PackedDimension],
        params: &P,
    ) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::PackedDimension;
        let mut out = Vec::with_capacity(dims.len());
        for d in dims {
            let PackedDimension::Range { left, right, .. } = d else {
                return None;
            };
            let l = super::elaborate::const_eval_i64_with_params_env(left, Some(params))?;
            let r = super::elaborate::const_eval_i64_with_params_env(right, Some(params))?;
            out.push((l, r));
        }
        Some(out)
    }

    /// `(offset, width)` of a part-select — `[l:r]`, `[l +: r]`, `[l -: r]` —
    /// within a `width`-bit value; `None` when it is empty or leaves the
    /// value. Bound semantics match the elaborator's part-select fold.
    pub(super) fn range_within(width: u32, kind: RangeKind, l: i64, r: i64) -> Option<(u32, u32)> {
        let (hi, lo) = match kind {
            RangeKind::Constant => (l.max(r), l.min(r)),
            RangeKind::IndexedUp => (l + r - 1, l),
            RangeKind::IndexedDown => (l, l - r + 1),
        };
        if hi < lo || lo < 0 {
            return None;
        }
        let w = (hi - lo + 1) as u32;
        let lo = lo as u32;
        let end = lo.checked_add(w)?;
        (end <= width).then_some((lo, w))
    }

    /// The declared type and declarator dimensions of member `name` in `su`:
    /// one `StructMember` covers every declarator of `bit a, b;`, so members
    /// are matched by declarator name.
    pub(super) fn struct_member_decl(
        su: &crate::ast::types::StructUnionType,
        name: &str,
    ) -> Option<(DataType, Vec<crate::ast::types::UnpackedDimension>)> {
        Self::struct_member_decl_ref(su, name).map(|(dt, dims)| (dt.clone(), dims.to_vec()))
    }

    pub(super) fn struct_member_decl_ref<'a>(
        su: &'a crate::ast::types::StructUnionType,
        name: &str,
    ) -> Option<(&'a DataType, &'a [crate::ast::types::UnpackedDimension])> {
        for m in &su.members {
            for d in &m.declarators {
                if d.name.name == name {
                    return Some((&m.data_type, &d.dimensions));
                }
            }
        }
        None
    }

    /// The §7.8 collection kind of a member's FIRST declarator dimension:
    /// unsized `[]` (dynamic), `[$]`/`[$:N]` (queue) or `[key]`
    /// (associative). Fixed ranges and expression sizes are NOT collections
    /// — their element cells belong to the struct machinery.
    pub(super) fn coll_kind_of(
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<StructCollKind> {
        use crate::ast::types::UnpackedDimension as UD;
        match dims.first()? {
            UD::Unsized(_) => Some(StructCollKind::Dynamic),
            UD::Queue { .. } => Some(StructCollKind::Queue),
            UD::Associative { .. } => Some(StructCollKind::Assoc),
            _ => None,
        }
    }

    /// The kind of an unpacked member whose dimensions are two or more
    /// queues or dynamic arrays (`int d[][$]`), else `None` (§7.4.5).
    pub(super) fn nested_seq_kind(
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Option<StructCollKind> {
        use crate::ast::types::UnpackedDimension as UD;
        (dims.len() > 1
            && dims
                .iter()
                .all(|d| matches!(d, UD::Unsized(_) | UD::Queue { .. })))
        .then(|| Self::coll_kind_of(dims))
        .flatten()
    }

    /// §7.4.5: record the declared shape of the struct member `name` when it
    /// is a queue or dynamic array of others. Elaboration records it for a
    /// variable's member; one in an object is known only by its run-time name.
    pub(super) fn note_struct_member_shape(&mut self, name: &str) {
        if name.ends_with(']') {
            return;
        }
        if self.module.coll_shapes.contains_key(name) {
            return;
        }
        let Some((_, dims, 0)) = self.struct_member_path_decl(name) else {
            return;
        };
        self.record_member_shape(name, &dims);
    }

    /// The same for the member `sfx` of a fresh local `base` of type `su`. The
    /// name may be another subroutine's local of a different type, so a shape
    /// already there is that one's.
    pub(super) fn note_local_member_shape(
        &mut self,
        base: &str,
        sfx: &str,
        su: &crate::ast::types::StructUnionType,
    ) {
        if self.has_coll_rows {
            class_metadata!(self.module.coll_shapes, remove(&format!("{base}.{sfx}")));
        }
        let mut cur = su.clone();
        let mut segs = sfx.split('.').peekable();
        while let Some(seg) = segs.next() {
            let Some((mdt, dims)) = Self::struct_member_decl(&cur, seg) else {
                return;
            };
            if segs.peek().is_none() {
                let dims = self.member_dims(&mdt, &dims).into_owned();
                self.record_member_shape(&format!("{base}.{sfx}"), &dims);
                return;
            }
            let Some(inner) = self.unpacked_struct_of(&mdt) else {
                return;
            };
            cur = inner;
        }
    }

    fn record_member_shape(
        &mut self,
        name: &str,
        dims: &[crate::ast::types::UnpackedDimension],
    ) {
        if Self::nested_seq_kind(dims).is_none() {
            return;
        }
        let shape = CollShape::of(dims, Some(&self.module.parameters), |_| {
            super::elaborate::KeyKind::Unknown
        });
        if let Some(shape) = shape {
            self.has_coll_rows = true;
            class_metadata!(self.module.coll_shapes, insert(name.to_string(), shape));
        }
    }

    /// Whether a member declarator's unpacked dimensions include a dynamic,
    /// queue or associative one (§7.5/§7.8/§7.10): such a member is a
    /// collection (or a fixed array of them) with element storage of its
    /// own, never a scalar leaf of the struct.
    pub(super) fn has_coll_dim(dims: &[crate::ast::types::UnpackedDimension]) -> bool {
        dims.iter()
            .any(|d| Self::coll_kind_of(std::slice::from_ref(d)).is_some())
    }

    /// Instance-scoped storage name of a COLLECTION member of a struct
    /// class property — `<handle>#<prop>.<member>` — registering the
    /// collection on first sight so the §7.8 machinery (element cells at
    /// `<name>[k]`, the `.size` shadow, queue append-on-write, `new[n]`)
    /// treats it exactly like a directly-declared collection property.
    /// All receiver shapes resolve: `bd.pkt.qmem`, `pkt.qmem` (implicit
    /// `this`) and `this.pkt.qmem`; the trailing `[k]` of an element access
    /// is the caller's to append. `None` when the expression names no
    /// struct member whose declarator carries a dynamic/queue/associative
    /// dimension (a collection mid-path belongs to the nested-collection
    /// machinery, and a packed struct cannot hold one, §7.2.4).
    pub(super) fn class_struct_coll_name(&mut self, e: &Expression) -> Option<String> {
        // Perf gate, BEFORE any allocation: the chain's trailing member name
        // must be one of the (few) names some reachable struct declares as a
        // dynamic/queue/associative member. The boundary walk below evaluates
        // a handle per candidate receiver, and this probe runs on every
        // collection-shaped name resolution.
        let trailing = match &e.kind {
            ExprKind::MemberAccess(bx_member_access19) => { let member = &bx_member_access19.member; member.name.as_str() },
            ExprKind::Ident(h) => h.path.last()?.name.name.as_str(),
            _ => return None,
        };
        if !self.struct_coll_member_possible(trailing) {
            return None;
        }
        if !self.no_class_objects()
            && let Some(n) = self.class_struct_coll_walk(e)
        {
            return Some(n);
        }
        // The same member of a struct held anywhere else: a variable, a
        // nested struct, or an element of an array (`aa[k].q`, `q[i].d`).
        self.struct_member_coll_name(e)
    }

    /// The receiver walk of [`class_struct_coll_name`], past its gate.
    #[inline(never)]
    pub(super) fn class_struct_coll_walk(&mut self, e: &Expression) -> Option<String> {
        // Member names, root-first: `bd.pkt.qmem` → [bd, pkt, qmem];
        // `this.pkt.qmem` and `pkt.qmem` → [pkt, qmem].
        let mut segs: Vec<String> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access20) => {let (expr, member) = (&bx_member_access20.expr, &bx_member_access20.member);
                    segs.push(member.name.clone());
                    cur = expr;
                }
                ExprKind::Ident(h) => {
                    if h.path.iter().any(|s| !s.selects.is_empty()) {
                        return None;
                    }
                    for seg in h.path.iter().rev() {
                        segs.push(seg.name.name.clone());
                    }
                    break;
                }
                ExprKind::This => break,
                _ => return None,
            }
        }
        segs.reverse();
        if segs.len() < 2 {
            return None;
        }
        // Candidate receiver boundaries, innermost first — the same order
        // `class_member_select_split` tries them.
        for k in 0..segs.len() - 1 {
            let bh = crate::ast::expr::HierarchicalIdentifier {
                root: None,
                module_scoped: false,
                path: segs[0..=k]
                    .iter()
                    .map(|n| crate::ast::expr::HierPathSegment {
                        name: crate::ast::Identifier {
                            name: n.clone(),
                            span: e.span,
                        },
                        selects: Vec::new(),
                        scoped: false,
                    })
                    .collect(),
                span: e.span,
                cached_signal_id: crate::ast::cache::SignalCache::new(None),
                cached_resolved_name: crate::ast::cache::NameCache::new(),
                bound: crate::ast::binding::Bound::UNSET,
            };
            let base = Expression::new(ExprKind::Ident(Box::new(bh)), e.span);
            let Some((handle, prop)) = self.class_prop_receiver(&base) else {
                continue;
            };
            let Some(su) = self.class_prop_struct(handle, &prop) else {
                continue;
            };
            if !Self::spreads_member_wise(&su) {
                continue;
            }
            let r = self.class_struct_coll_descend(handle, &prop, &su, &segs[k + 1..]);
            if let Some(n) = r {
                return Some(n);
            }
        }
        None
    }

    /// Member descent for [`class_struct_coll_name`]: intermediates must be
    /// nested unpacked structs, the LAST segment the collection member.
    pub(super) fn class_struct_coll_descend(
        &mut self,
        handle: usize,
        prop: &str,
        su: &crate::ast::types::StructUnionType,
        tail: &[String],
    ) -> Option<String> {
        let mut level = su.clone();
        let mut key = prop.to_string();
        for (j, mname) in tail.iter().enumerate() {
            let (dt, dims) = Self::struct_member_decl(&level, mname)?;
            let dims = self.member_dims(&dt, &dims);
            key.push('.');
            key.push_str(mname);
            let last = j + 1 == tail.len();
            match Self::coll_kind_of(&dims) {
                Some(_) if last => {
                    let name = format!("{handle}#{key}");
                    return self.ensure_struct_member_coll(&name).then_some(name);
                }
                None if !last => level = self.unpacked_struct_of(&dt)?,
                _ => return None,
            }
        }
        None
    }

    /// Put a struct-member collection on the §7.8 collection registries
    /// under its instance-scoped `<handle>#<prop>.<member>` name, mirroring
    /// what a directly-declared collection property gets: element cells at
    /// `<name>[k]`, the size shadow at `<name>.size`, queue append-on-write
    /// for the dynamic/queue kinds, key-stringified reads and default
    /// element widths for associative ones. Idempotent — the repeat access
    /// path is one set lookup.
    pub(super) fn register_struct_coll(
        &mut self,
        handle: usize,
        key: &str,
        kind: StructCollKind,
        elem_w: u32,
        string_key: bool,
    ) {
        let name = format!("{}#{}", handle, key);
        // §7.8.1: a `[string]` member keys its entries by text.
        self.register_coll_name(&name, kind, elem_w, string_key);
    }

    /// §7.2.1/§7.5/§7.8/§7.10: the collection a DYNAMIC member of an unpacked
    /// struct designates — kind, element type and whether an associative
    /// member is string-keyed — for the flattened storage name `flat`
    /// (`s.q`, `s.in.q`, `aa[k].q`, `q[2].d`, `fa[1].m`). A struct member
    /// that is a queue / dynamic / associative array is a collection object
    /// of its own, named by the path to it, wherever the struct lives: in a
    /// variable, a nested struct, or an element of any array. The answer
    /// comes from the declared types alone, so a path composed at run time
    /// (an associative key, a queue index) classifies exactly like a static
    /// one. `None` for anything else, including a collection reached through
    /// a further select (`s.q[1]` is an element, not the collection).
    pub(super) fn struct_member_coll_of(
        &self,
        flat: &str,
    ) -> Option<(StructCollKind, DataType, bool)> {
        let (mdt, dims, nidx) = self.struct_member_path_decl(flat)?;
        // §7.4.5: the member itself (`s.q`), or one ELEMENT of a fixed
        // array of collections (`s.sp[1]` of `T sp[4][$]`): every
        // dimension but the trailing collection one selected.
        if matches!(
            dims.first(),
            Some(crate::ast::types::UnpackedDimension::Unsized(_))
        ) && dims.len() > 1
            && nidx < dims.len()
            && dims[1..]
                .iter()
                .all(|d| matches!(d, crate::ast::types::UnpackedDimension::Associative { .. }))
        {
            if nidx > 0 {
                // Locate the final struct member outside array selects. A
                // selected dynamic row is a collection only while allocated;
                // an OOB write must not register a phantom associative row.
                let mut depth = 0usize;
                let mut member_start = 0usize;
                for (i, byte) in flat.bytes().enumerate() {
                    match byte {
                        b'[' => depth += 1,
                        b']' => depth = depth.saturating_sub(1),
                        b'.' if depth == 0 => member_start = i + 1,
                        _ => {}
                    }
                }
                let open = member_start + flat[member_start..].find('[')?;
                let close = open + 1 + flat[open + 1..].find(']')?;
                let index = flat[open + 1..close].parse::<i64>().ok()?;
                if index < 0 || index as u64 >= self.get_queue_size(&flat[..open]) {
                    return None;
                }
            }
            let kind = Self::coll_kind_of(&dims[nidx..=nidx])?;
            return Some((kind, mdt, self.string_keyed_dim(&dims[nidx])));
        }
        // §7.4.5: a queue or dynamic array of queues or dynamic arrays
        // (`int d[][]`); its rows are kept by its recorded shape.
        if nidx == 0
            && self.unpacked_struct_of(&mdt).is_none()
            && let Some(kind) = Self::nested_seq_kind(&dims)
        {
            return Some((kind, mdt, false));
        }
        let n = dims.len();
        if n == 0 {
            return None;
        }
        // §7.8.1: an associative dimension with more after it (`int
        // m[string][string]`) makes the member (or its element) an
        // associative array of collections, stored under compound keys.
        let k = match dims
            .iter()
            .position(|d| matches!(d, crate::ast::types::UnpackedDimension::Associative { .. }))
        {
            Some(k) if k + 1 < n => k,
            _ => n - 1,
        };
        if nidx != k {
            return None;
        }
        let kind = Self::coll_kind_of(&dims[k..=k])?;
        if dims[..k]
            .iter()
            .any(|d| Self::coll_kind_of(std::slice::from_ref(d)).is_some())
        {
            return None;
        }
        Some((kind, mdt, self.string_keyed_dim(&dims[k])))
    }

    /// The declaration of the struct member the flattened path `flat` ends
    /// at (`s.in.q`, `aa[k].sp[1]`): its element type, its unpacked
    /// dimensions and how many selects the path applies to it. Every
    /// intermediate member must be selected down to one element.
    pub(super) fn struct_member_path_decl(
        &self,
        flat: &str,
    ) -> Option<(DataType, Vec<crate::ast::types::UnpackedDimension>, usize)> {
        let segs = Self::split_flat_path(flat);
        if segs.len() < 2 {
            return None;
        }
        // The root's declared type; for an array root this is already the
        // ELEMENT type, so the root's own selects are consumed.
        let root = segs[0].0.as_str();
        let mut su = match self
            .module
            .var_decl_types
            .get(root)
            .or_else(|| self.class_member_coll_type(root))
        {
            Some(dt) => self.unpacked_struct_of(dt)?,
            None => self.queue_elem_struct(root)?,
        };
        let last = segs.len() - 1;
        for (j, (seg, nidx)) in segs.iter().enumerate().skip(1) {
            let (mdt, dims) = Self::struct_member_decl(&su, seg)?;
            let dims = self.member_dims(&mdt, &dims);
            if j == last {
                return Some((mdt, dims.into_owned(), *nidx));
            }
            if *nidx != dims.len() {
                return None;
            }
            su = self.unpacked_struct_of(&mdt)?;
        }
        None
    }

    /// §12.7.3/§7.4.5: the rows of `foreach (a[i, j])` over a ONE-dimension
    /// fixed array of queues / dynamic arrays — a variable (`int a[3][$]`)
    /// or a struct member (`s.sp[i, j]` of `T sp[4][$]`): the flattened
    /// array name and its first-dimension indices in left-to-right order.
    /// Each row `a[i]` is its own collection with its own size.
    pub(super) fn fixed_rows_of_colls(&mut self, array: &Expression) -> Option<(String, Vec<i64>)> {
        let name = match &array.kind {
            ExprKind::Ident(h) if h.path.iter().any(|s| !s.selects.is_empty()) => {
                let chain = Self::hier_select_chain(h, array.span);
                self.flat_member_name(&chain)?
            }
            ExprKind::Ident(h) if h.path.len() == 1 => self.resolve_hier_name(h).into_owned(),
            _ => self.flat_member_name(array)?,
        };
        if let Some(dims) = self.foreach_dims(&name)
            && dims.len() == 1
        {
            // §12.7.3 / §7.4.5: `foreach (dd[i, j])` over a DYNAMIC outer
            // (`int dd[][];`) iterates its LIVE root size, not a range
            // derived from the fixed 64-slot backing buffer (which can be
            // empty or wrong); a FIXED outer (`int a[3][$]`) iterates its
            // declared `[lo..hi]`, descending when declared so. Either way
            // every row is itself a collection (§7.8.6), so the loop body
            // must run once per `dd[i]` with that row's own length.
            let rows: Vec<i64> = if self.has_dynamic_array(&name) {
                (0..self.get_queue_size(&name) as i64).collect()
            } else {
                let (lo, hi) = dims[0];
                let mut rows: Vec<i64> = (lo..=hi).collect();
                if self.module.descending_arrays.contains(&name) {
                    rows.reverse();
                }
                rows
            };
            if rows.is_empty()
                || !self.has_dynamic_array(&Self::name_with_index(&name, rows[0]))
            {
                return None;
            }
            return Some((name, rows));
        }
        if !self.struct_colls_possible() {
            return None;
        }
        let (_, dims, nidx) = self.struct_member_path_decl(&name)?;
        if nidx != 0 || dims.len() != 2 {
            return None;
        }
        use crate::ast::types::UnpackedDimension as UD;
        if !matches!(dims[1], UD::Unsized(_) | UD::Queue { .. }) {
            return None;
        }
        let rows: Vec<i64> = match &dims[0] {
            UD::Range { left, right, .. } => {
                let l = self.eval_expr(left).to_i64()?;
                let r = self.eval_expr(right).to_i64()?;
                if l <= r {
                    (l..=r).collect()
                } else {
                    (r..=l).rev().collect()
                }
            }
            UD::Expression { expr, .. } => {
                let n = self.eval_expr(expr).to_i64()?;
                (0..n).collect()
            }
            _ => return None,
        };
        for r in &rows {
            let rn = Self::name_with_index(&name, *r);
            if !self.ensure_struct_member_coll(&rn) {
                return None;
            }
        }
        Some((name, rows))
    }

    /// §12.7.3/§7.4.5: the store and fixed outer shape of `foreach (a[i, j,
    /// k])` over an array whose fixed dimensions end in a collection — a
    /// variable (`int a[3][3][$]`) or a class property (`q`, `h.q`). The
    /// variable after the fixed ones walks each element collection.
    pub(super) fn fixed_dims_of_colls(
        &mut self,
        array: &Expression,
    ) -> Option<(String, Vec<(i64, i64)>)> {
        if let Some(r) = self.class_fixed_array_of_coll_base(array) {
            return Some(r);
        }
        let flat;
        let array = if matches!(array.kind, ExprKind::Ident(_)) {
            array
        } else {
            flat = Self::member_chain_as_hier_ident(array)?;
            &flat
        };
        let ExprKind::Ident(h) = &array.kind else {
            return None;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return None;
        }
        let name = self.resolve_hier_name(h).into_owned();
        // This arm requires fixed outer dimensions, not a collection's
        // allocated backing range.
        if self.has_dynamic_array(&name)
            || self.has_assoc_entry(&name)
        {
            return None;
        }
        let shape = self.foreach_dims(&name)?;
        let dims = self
            .module
            .unpacked_decl_dims
            .get(&name)
            .filter(|dims| dims.len() == shape.len())
            .map(|dims| dims.to_vec())
            .unwrap_or(shape);
        let first = dims
            .iter()
            .fold(name.clone(), |n, d| Self::name_with_index(&n, d.0));
        if !self.has_dynamic_array(&first)
            && !self.has_assoc_entry(&first)
        {
            return None;
        }
        Some((name, dims))
    }

    /// Put the struct-member collection `name` on the §7.8 collection
    /// registries (see [`register_coll_name`]) when its declared type says it
    /// is one. Returns whether `name` is a registered collection afterwards.
    pub(super) fn ensure_struct_member_coll(&mut self, name: &str) -> bool {
        if self.has_dynamic_array(name)
            || self.has_assoc_entry(name)
        {
            return true;
        }
        let Some((kind, dt, string_key)) = self.struct_member_coll_of(name) else {
            return false;
        };
        let elem_w = resolve_type_width(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        )
        .max(1);
        // An owned `{h}#...` associative struct member is registered per-object
        // (see `register_coll_name`); its remaining metadata was already
        // captured on the `ExtraCollection`, so skip the global module-
        // metadata tail writes for it below. Scalar 1-D queue/dynamic members
        // share the same per-object `Seq` routing (their queue bound rides the
        // `ExtraCollection`, so the global `queue_max_sizes` tail is skipped).
        let extra_routed = match kind {
            StructCollKind::Assoc => {
                self.is_struct_coll_owned_path(name)
                    || (name.contains('#') && self.parse_class_extra_assoc_row(name))
            }
            StructCollKind::Queue | StructCollKind::Dynamic => {
                self.is_struct_coll_owned_path(name)
                    && (self.extra_seq_scalar_1d(name, kind).is_some()
                        || (kind == StructCollKind::Dynamic
                            && self.extra_dyn_of_assoc(name).is_some()))
            }
            StructCollKind::Fixed | StructCollKind::FixedScalar => false,
        };
        self.register_coll_name(name, kind, elem_w, string_key);
        self.note_struct_member_shape(name);
        if extra_routed {
            // §8.7/§7.8: a `[ClassKey]` member keys entries by class handles;
            // GC must trace those keys so a key referenced only inside a live
            // struct collection is retained.
            if let Some((handle, rel)) = self.parse_owned_class_rel(name)
                && let Some((_, dims, depth)) = self.struct_member_path_decl(name)
                && let Some(crate::ast::types::UnpackedDimension::Associative { data_type, .. }) =
                    dims.get(depth)
                && let Some(kt) = data_type.as_deref()
            {
                let tyname = match kt {
                    crate::ast::types::DataType::TypeReference { name, .. } => {
                        if let Some(s) = name.scopes.last() {
                            Some(s.name.name.as_str())
                        } else {
                            Some(name.name.name.as_str())
                        }
                    }
                    _ => None,
                };
                let is_class = tyname.is_some_and(|t| self.module.classes.contains_key(t));
                if is_class
                    && let Some(inst) = self.heap[handle].as_deref_mut()
                    && let Some(ec) = inst.extra_coll_mut(rel)
                {
                    ec.key_is_class = true;
                }
            }
            return true;
        }
        if let Some((_, dims, depth)) = self.struct_member_path_decl(name) {
            match dims.get(depth) {
                Some(crate::ast::types::UnpackedDimension::Queue {
                    max_size: Some(bound),
                    ..
                }) => {
                    if let Some(capacity) = super::elaborate::const_eval_i64_with_params(
                        bound,
                        Some(&self.module.parameters),
                    )
                    .and_then(Self::bounded_queue_capacity)
                    {
                        class_metadata!(
                            self.module.queue_max_sizes,
                            insert(name.to_string(), capacity)
                        );
                    }
                }
                Some(crate::ast::types::UnpackedDimension::Associative { data_type, .. }) => {
                    let (index, _) = super::elaborate::assoc_key_type_info(
                        data_type.as_deref(),
                        &self.module.parameters,
                        &self.module.typedefs,
                        &self.module.typedef_types,
                    );
                    if let Some(index) = index {
                        class_metadata!(
                            self.module.assoc_index_widths,
                            insert(name.to_string(), index)
                        );
                    }
                }
                _ => {}
            }
        }
        // A packed-struct element type slices `m[j].f` / a locator's
        // `item.f` through the collection's field layout.
        if !self.module.packed_struct_fields.contains_key(name) {
            self.register_packed_leaf_layout(name, &dt);
        }
        if self.owner_is_assoc_elem(name) {
            class_metadata!(self.assoc_elem_colls, insert(name.to_string()));
        }
        true
    }

    /// Whether some select of `name` that is followed by a member (`aa[k].`)
    /// selects an element of an associative array.
    pub(super) fn owner_is_assoc_elem(&self, name: &str) -> bool {
        !self.assoc_elem_owners(name).is_empty()
    }

    /// The associative-array ELEMENTS on the path `name` passes through
    /// (`aa[k]` of `aa[k].q`, outermost first): every top-level select
    /// followed by a member whose container is an associative array.
    pub(super) fn assoc_elem_owners<'n>(&self, name: &'n str) -> Vec<&'n str> {
        let bytes = name.as_bytes();
        let mut out = Vec::new();
        let mut depth = 0usize;
        let mut open = 0usize;
        for (i, &b) in bytes.iter().enumerate() {
            match b {
                b'[' => {
                    if depth == 0 {
                        open = i;
                    }
                    depth += 1;
                }
                b']' if depth > 0 => {
                    depth -= 1;
                    if depth == 0
                        && bytes.get(i + 1) == Some(&b'.')
                        && self.is_associative_array(&name[..open])
                    {
                        out.push(&name[..=i]);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// §7.2.1/§7.8: the storage name of a dynamic member of an unpacked
    /// struct reached through a select or member chain — `aa[k].q`,
    /// `q[i].d`, `s.in.q`, `arr[2].m` — registered on first sight, so the
    /// collection machinery (methods, element cells, `.size`, concatenation
    /// operands, whole assignment) treats it like a declared collection.
    /// The trailing member name gates the work: only names some struct type
    /// declares with a dynamic dimension go further.
    pub(super) fn struct_member_coll_name(&mut self, e: &Expression) -> Option<String> {
        let flat = match &e.kind {
            ExprKind::MemberAccess(bx_member_access21) => {let (base, member) = (&bx_member_access21.expr, &bx_member_access21.member);
                if !self.struct_coll_member_possible(&member.name) {
                    return None;
                }
                // An ELEMENT of a class-property collection of structs
                // (`c.aa[k].q`, `fa[i].q` in a method) is keyed under the
                // instance (`<h>#aa[k]`).
                if !self.no_class_objects()
                    && let Some(row) = self.class_struct_element_path(base)
                {
                    let f = format!("{}.{}", row, member.name);
                    return self.ensure_struct_member_coll(&f).then_some(f);
                }
                if !self.root_may_hold_struct(e) {
                    return None;
                }
                self.flat_member_name(e)?
            }
            // `foreach (aa[k].q[i])` names its array as ONE hierarchical
            // identifier whose segments carry the selects.
            ExprKind::Ident(h)
                if h.path.len() >= 2
                    && h.path.last().is_some_and(|s| s.selects.is_empty())
                    && h.path.iter().any(|s| !s.selects.is_empty()) =>
            {
                let last = &h.path.last()?.name.name;
                if !self.struct_coll_member_possible(last) {
                    return None;
                }
                let chain = Self::hier_select_chain(h, e.span);
                return self.struct_member_coll_name(&chain);
            }
            _ => return None,
        };
        if !self.ensure_struct_member_coll(&flat) {
            return None;
        }
        Some(flat)
    }

    /// §8.9, §7.10.2 (#1790): resolve the signal-table prefix of an element of
    /// a static fixed array of structs (`sarr[1]`, `this.sarr[k]`, `h.sarr[k]`,
    /// `Cls::sarr[k]`) to `<DeclClass>::<prop>[<idx>]`.
    pub(super) fn static_fixed_struct_element_path(&mut self, e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Index { .. } => {
                let (base, indices) = Self::split_row_selects(e);
                if let ExprKind::Ident(h) = &base.kind
                    && h.path.len() == 1
                    && self.method_local_shadows(&h.path[0].name.name)
                {
                    return None;
                }
                let mut key = self
                    .expr_assoc_name(&base)
                    .filter(|k| self.is_static_class_array(k))?;
                for index in &indices {
                    let value = self.eval_expr(index);
                    let idx = value.to_index()?;
                    key.push('[');
                    key.push_str(&idx.to_string());
                    key.push(']');
                }
                Some(key)
            }
            ExprKind::MemberAccess(bx_member_access23) => {let (expr, member) = (&bx_member_access23.expr, &bx_member_access23.member);
                let base = self.static_fixed_struct_element_path(expr)?;
                Some(format!("{base}.{}", member.name))
            }
            _ => None,
        }
    }

    /// §7.2.1, §7.4: the storage `<handle>#s.arr` of the fixed array of unpacked
    /// structs `e` names inside an object's struct (`o.s.arr`, `s.in.arr` in a
    /// method).
    fn class_member_struct_array(&mut self, e: &Expression) -> Option<String> {
        if self.no_class_objects()
            || !self.chain_may_name_struct_prop(e)
            || !Self::cond_expr_is_effect_free(e, false)
        {
            return None;
        }
        let chain = Self::split_member_steps(e);
        let mut tail = String::new();
        let mut cur = &chain;
        while let ExprKind::MemberAccess(m) = &cur.kind {
            tail.insert_str(0, &m.member.name);
            tail.insert(0, '.');
            cur = &m.expr;
            if !Self::receiver_prop_name(cur).is_some_and(|p| self.struct_prop_name_possible(p)) {
                continue;
            }
            let Some((h, prop)) = self.class_prop_receiver(cur) else {
                continue;
            };
            let Some(su) = self.class_prop_struct(h, &prop) else {
                continue;
            };
            if !Self::spreads_member_wise(&su) || self.whole_class_array_prop(cur, h, &prop) {
                continue;
            }
            let name = format!("{h}#{prop}{tail}");
            let (dt, dims, used) = self.struct_member_path_decl(&name)?;
            return (used == 0
                && self.member_elem_indices(&dims).is_some()
                && self.unpacked_struct_of(&dt).is_some())
            .then_some(name);
        }
        None
    }

    /// Whether the scalar members of the struct element `path` are cells of the
    /// object, as in a fixed array. The elements of a queue, dynamic or
    /// associative array are kept by name.
    pub(super) fn elem_kept_in_object(&self, path: &str) -> bool {
        !path.match_indices('[').any(|(i, _)| {
            self.has_dynamic_array(&path[..i]) || self.has_assoc_entry(&path[..i])
        })
    }

    /// The storage and type of the unpacked struct `e` selects in an array
    /// that is a member of an object's struct (`o.s.arr[1]`, `o.s.q[0].in`).
    pub(super) fn class_member_struct_elem(
        &mut self,
        e: &Expression,
    ) -> Option<(String, crate::ast::types::StructUnionType)> {
        if self.no_class_objects()
            || !self.chain_may_name_struct_prop(e)
            || !Self::is_struct_elem_ref(e)
        {
            return None;
        }
        let path = self.class_struct_element_path(e)?;
        let (dt, dims, used) = self.struct_member_path_decl(&path)?;
        if used != dims.len() {
            return None;
        }
        Some((path, self.unpacked_struct_of(&dt)?))
    }

    /// §8.9: the type of the unpacked struct `e` selects in a static queue,
    /// dynamic or associative array of a class (`C::q[0]`, `h.q[0]`, `q[0]` in
    /// a method). It needs no object.
    pub(super) fn static_collection_struct_elem(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        if self.module.classes.is_empty()
            || !self.chain_may_name_struct_prop(e)
            || !Self::cond_expr_is_effect_free(e, false)
        {
            return None;
        }
        let path = self
            .class_struct_element_path(e)
            .or_else(|| self.flat_member_name(e))?;
        let (base, _) = path.split_once('[')?;
        if !self.is_static_collection_store(base) {
            return None;
        }
        let whole_element = self.coll_shape_at(&path).map_or_else(
            || Self::select_count(&path[base.len()..]) == Some(1),
            |(shape, depth)| shape.dims.len() == depth,
        );
        if !whole_element {
            return None;
        }
        self.queue_elem_struct(base).filter(Self::spreads_member_wise)
    }

    /// Resolve the storage of a selected class struct and any nested
    /// members below that element (§7.2.1).
    pub(super) fn class_struct_element_path(&mut self, e: &Expression) -> Option<String> {
        match &e.kind {
            ExprKind::Ident(h) if h.path.iter().any(|seg| !seg.selects.is_empty()) => {
                self.class_struct_element_path(&Self::hier_select_chain(h, e.span))
            }
            ExprKind::Index { .. } => {
                let (base, indices) = Self::split_row_selects(e);
                // §8.9: a static fixed array of structs keeps its elements in
                // the class-qualified store (`C::sarr[k].<m>`), which a bare
                // `sarr[k]` in a method names too.
                let is_struct_collection = |sim: &Self, key: &str| {
                    Self::class_storage_owner(key).is_some()
                        || key.contains("::")
                        || (sim.is_associative_array(key)
                            && sim.queue_elem_struct_cow(key).is_some())
                };
                let mut key = self
                    .expr_assoc_name(&base)
                    .filter(|key| is_struct_collection(self, key))
                    .or_else(|| match &base.kind {
                        ExprKind::Ident(h)
                            if h.path.iter().all(|part| part.selects.is_empty()) =>
                        {
                            self.flat_member_name(&base)
                                .filter(|key| is_struct_collection(self, key))
                        }
                        _ if Self::cond_expr_is_effect_free(&base, false) => {
                            self.class_struct_element_path(&base).filter(|key| {
                                self.struct_member_path_decl(key).is_some()
                                    || is_struct_collection(self, key)
                            })
                        }
                        _ => None,
                    })
                    .or_else(|| self.class_member_struct_array(&base))?;
                for index in &indices {
                    let index = if self.is_associative_array(&key)
                        || self.assoc_struct_key_type(&key).is_some()
                    {
                        // §7.8.4: wide class keys use the same padded digits
                        // as individual field reads. Module arrays use the
                        // associative store's canonical key instead.
                        if Self::class_storage_owner(&key).is_some()
                            && self.assoc_index_width_for(&key).is_some_and(|(w, _)| w > 64)
                        {
                            self.nested_level_key_of(&key, &key, index)?
                        } else {
                            self.eval_assoc_key(&key, index)?.to_canon_string()
                        }
                    } else {
                        let value = if Self::expr_contains_dollar(index) {
                            self.eval_index_of_queue(&key, index)
                        } else {
                            self.eval_expr(index)
                        };
                        let label = value.to_index()?;
                        if key.contains('.')
                            && let Some((_, dims, used)) = self.struct_member_path_decl(&key)
                            && let Some((l, r)) =
                                dims.get(used).and_then(|d| self.fixed_dim_bounds(d))
                            && !(l.min(r)..=l.max(r)).contains(&label)
                        {
                            return None;
                        }
                        label.to_string()
                    };
                    key.push('[');
                    key.push_str(&index);
                    key.push(']');
                }
                Some(key)
            }
            ExprKind::MemberAccess(bx_member_access24) => {let (expr, member) = (&bx_member_access24.expr, &bx_member_access24.member);
                let base = self.class_struct_element_path(expr)?;
                Some(format!("{base}.{}", member.name))
            }
            _ => None,
        }
    }

    /// `s.m.first(k)` / `last` / `next` / `prev` on an associative member of
    /// a struct (§7.9.4-§7.9.7): only for a receiver that IS a registered
    /// associative array, so a class's own `first()` is untouched.
    #[cold]
    #[inline(never)]
    pub(super) fn struct_assoc_member_walk(
        &mut self,
        hier: &crate::ast::expr::HierarchicalIdentifier,
        args: &[Expression],
    ) -> Option<Value> {
        let len = hier.path.len();
        let m = hier.path[len - 1].name.name.as_str();
        if !matches!(m, "first" | "last" | "next" | "prev") {
            return None;
        }
        let base_expr = self.method_receiver_expr(hier, len - 1);
        let ExprKind::Ident(bh) = &base_expr.kind else {
            return None;
        };
        let bn = self.resolve_hier_name(bh).into_owned();
        if !self.has_assoc_entry(&bn) {
            return None;
        }
        let m = m.to_string();
        self.eval_builtin_method(&bn, &m, args)
    }

    /// The value of a collection element cell wherever it lives (the
    /// `signals` map was already consulted by the caller).
    #[cold]
    #[inline(never)]
    pub(super) fn table_elem_value(&self, name: &str) -> Option<Value> {
        self.get_signal_value_by_name(name)
    }

    /// Whether the variable at the root of the select / member chain `e` is
    /// declared with an unpacked-struct (element) type — the only roots whose
    /// flattened paths `struct_member_coll_of` can classify. Answered before
    /// any name is built, so a class-handle receiver (`obj.q`) costs nothing.
    pub(super) fn root_may_hold_struct(&self, e: &Expression) -> bool {
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::MemberAccess(bx_member_access25) => { let expr = &bx_member_access25.expr; cur = expr },
            ExprKind::Index { expr, .. } => { cur = expr },
                ExprKind::Ident(h) => {
                    let skip = usize::from(
                        h.path.len() >= 2 && self.module.packages.contains(&h.path[0].name.name),
                    );
                    let Some(seg) = h.path.get(skip) else {
                        return false;
                    };
                    let bare = seg.name.name.as_str();
                    let root = self.dyn_name_lookup(bare).unwrap_or(bare);
                    let dt = self
                        .module
                        .var_decl_types
                        .get(root)
                        .or_else(|| self.module.var_decl_types.get(bare));
                    return dt.is_some_and(|dt| {
                        matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if Self::spreads_member_wise(su))
                    });
                }
                _ => return false,
            }
        }
    }

    /// The select / member-access chain a hierarchical identifier with
    /// per-segment selects (`a[k].b[i].c`) stands for.
    pub(super) fn hier_select_chain(
        h: &crate::ast::expr::HierarchicalIdentifier,
        span: crate::ast::Span,
    ) -> Expression {
        Self::hier_select_chain_from(h, span, 0)
    }

    /// Preserve the hierarchy through the storage name. Only the remaining
    /// selects and members are operations on the value (§23.6, §7.10).
    pub(super) fn hier_select_chain_from(
        h: &crate::ast::expr::HierarchicalIdentifier,
        span: crate::ast::Span,
        storage: usize,
    ) -> Expression {
        let mut root = h.clone();
        root.path.truncate(storage + 1);
        root.path[storage].selects.clear();
        root.cached_signal_id = crate::ast::cache::SignalCache::new(None);
        root.cached_resolved_name = crate::ast::cache::NameCache::new();
        root.bound = crate::ast::binding::Bound::UNSET;
        let mut e = Expression::new(ExprKind::Ident(Box::new(root)), span);
        for (i, seg) in h.path.iter().enumerate().skip(storage) {
            if i != storage {
                e = Expression::new(
                    ExprKind::MemberAccess(Box::new(MemberAccessData {
                        expr: Box::new(e),
                        member: seg.name.clone(),
                        scoped: false,
                    })),
                    span,
                );
            }
            for sel in &seg.selects {
                e = Expression::new(
                    ExprKind::Index {
                        expr: Box::new(e),
                        index: Box::new(sel.clone()),
                    },
                    span,
                );
            }
        }
        e
    }

    pub(super) fn is_design_qualified_name(
        &self,
        h: &crate::ast::expr::HierarchicalIdentifier,
    ) -> bool {
        let Some(first) = h.path.first() else {
            return false;
        };
        let first_name = first.name.name.as_str();
        crate::sv_parser::strip_unit_scope_name(first_name).is_some()
            || (h.path.len() > 1
                && first.selects.is_empty()
                && (first_name == "$root" || first_name == self.module.name))
    }

    /// §3.12.1, §23.6: keep the qualifier on the storage name and turn only
    /// the last segment's selects into value operations. Scope indices on
    /// earlier segments still name instances and generate scopes.
    pub(super) fn qualified_ident_selects(&self, e: &Expression) -> Option<Expression> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.path.last()?.selects.is_empty() || !self.is_design_qualified_name(h) {
            return None;
        }
        Some(Self::hier_select_chain_from(h, e.span, h.path.len() - 1))
    }

    /// §7.10.1: each `$` belongs to its own selected queue, including when
    /// the parser stores one of the selections inside a qualified name.
    pub(super) fn name_select_chain(&self, e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::Index { expr, .. } => {
                let base = self.qualified_ident_selects(expr)?;
                let mut chain = e.clone();
                if let ExprKind::Index { expr, .. } = &mut chain.kind {
                    **expr = base;
                }
                Some(chain)
            }
            ExprKind::RangeSelect(bx) => {
                let base = self.qualified_ident_selects(&bx.expr)?;
                let mut chain = e.clone();
                if let ExprKind::RangeSelect(bx) = &mut chain.kind {
                    *bx.expr = base;
                }
                Some(chain)
            }
            _ => self.qualified_ident_selects(e),
        }
    }

    /// §7.8.6: a write through a dynamic member of an associative-array
    /// ELEMENT (`aa[k].q.push_back(v)`, `aa[k].q = {...}`) creates that
    /// element. Record the presence marker `aa[k]` (the cell `exists`,
    /// `num` and `foreach` enumerate) for every associative ancestor of
    /// `name`.
    pub(super) fn mark_struct_coll_owner_present(&mut self, name: &str) {
        let owners: Vec<String> = self
            .assoc_elem_owners(name)
            .into_iter()
            .map(str::to_string)
            .collect();
        for elem in owners {
            if let Some((base, rest)) = elem.rsplit_once('[')
                && rest.ends_with(']')
                && self.is_associative_array(base)
                && let Some(ak) = self.assoc_key_from_canon(base, &rest[..rest.len() - 1])
            {
                if let Some(su) = self.queue_elem_struct(base) {
                    self.init_assoc_struct_elem_defaults(base, ak, &elem, &su);
                } else {
                    self.assoc_mark_compound(base, ak, elem.clone());
                }
            }
            if self.get_signal_value_by_name(&elem).is_none() {
                self.set_signal_value_by_name(&elem, Value::zero(1));
            }
        }
    }

    /// Split an owned class-relative collection name `<handle>#<rel>` into
    /// `(handle, rel)` when `handle` is a live class instance. `None` for
    /// module/local/type-scoped names or non-existent handles so the
    /// [`register_coll_name`] Assoc fast path never allocates.
    pub(super) fn parse_owned_class_rel<'a>(&self, name: &'a str) -> Option<(usize, &'a str)> {
        let (h_str, rel) = name.split_once('#')?;
        let handle = h_str.parse::<usize>().ok()?;
        self.heap
            .get(handle)
            .and_then(Option::as_ref)
            .is_some()
            .then_some((handle, rel))
    }

    /// True when `name` is a header-class-owned `{h}#<rel>` path for a
    /// *collection* (not one of its element rows) — i.e. the collection is
    /// eligible for per-object `extra` storage. Element rows (`a[0]`,
    /// `st.a[0]`) end in `]` and stay in the global tables so dynamic
    /// resize/delete can find them.
    fn is_struct_coll_owned_path(&self, name: &str) -> bool {
        self.parse_owned_class_rel(name)
            .is_some_and(|(_, rel)| !rel.ends_with(']'))
    }

    /// Get-or-create the per-object `extra` collection for `(handle, rel)`.
    pub(super) fn extract_extra_coll(&mut self, handle: usize, rel: &str) -> &mut super::class_state::ExtraCollection {
        self.heap[handle]
            .as_deref_mut()
            .expect("live class handle")
            .extra_collection_mut_or_insert(rel)
    }

    /// For a struct-member QUEUE or DYNAMIC collection `name` (an owned
    /// `{h}#<rel>` root, no trailing `]`), is it safe to store its element
    /// cells directly in the per-object `Seq` (scalar 1-D element type)?
    /// Returns `Some((is_signed, max_size))` when eligible. Multi-dim
    /// (element rows are themselves collections, kept global), unpacked-struct
    /// and class elements (spliced leaves / object handles needing GC wiring)
    /// return `None` and stay on the global tables.
    fn extra_seq_scalar_1d(
        &self,
        name: &str,
        kind: StructCollKind,
    ) -> Option<(bool, Option<u32>)> {
        use crate::ast::types::{DataType, UnpackedDimension as UD};
        let (mdt, dims, depth) = self.struct_member_path_decl(name)?;
        // Only a single outer collection dim: the element cell is one packed
        // Value. `dims.len() > depth+1` means an element row is itself a
        // nested collection (`d[][string]`, `d[][4]`) whose rows stay global.
        if dims.len() != depth + 1 {
            return None;
        }
        // §7.10/7.8: the routed outer dim must actually be the Queue/Dynamic
        // collection kind, not a fixed range above a nested collection.
        match (kind, dims.get(depth)) {
            (StructCollKind::Queue, Some(UD::Queue { .. })) | (StructCollKind::Dynamic, Some(UD::Unsized(_))) => {}
            _ => return None,
        }
        // Element type must be a scalar / packed leaf storable as one Value,
        // and not a class handle (whose GC trace would run through the Seq).
        let resolved = self.resolve_dt_ref(&mdt);
        match resolved {
            DataType::Struct(su) if Self::spreads_member_wise(su) => {
                return None;
            }
            // Classes and other non-pack-leaf elements are deferred.
            _ => {}
        }
        if self.is_class_type(resolved) {
            return None;
        }
        let is_signed = Self::decl_is_signed(resolved);
        // Queue bound capacity from the routed dimension.
        let max_size = match (kind, dims.get(depth)) {
            (StructCollKind::Queue, Some(UD::Queue { max_size: Some(bound), .. })) => {
                super::elaborate::const_eval_i64_with_params(bound, Some(&self.module.parameters))
                    .and_then(Self::bounded_queue_capacity)
            }
            _ => None,
        };
        Some((is_signed, max_size))
    }

    /// Whether the resolved element type is a class handle (not a scalar leaf).
    pub(super) fn is_class_type(&self, dt: &crate::ast::types::DataType) -> bool {
        match dt {
            crate::ast::types::DataType::TypeReference { name, .. } => {
                // Unspecialized class handle or a `#(T)`-typed class cannot
                // be a scalar queue element here; the bare name decides.
                self.module.classes.contains_key(name.name.name.as_str())
            }
            _ => false,
        }
    }

    /// Whether the resolved element type is signed (for `signed_class_colls`).
    fn decl_is_signed(dt: &crate::ast::types::DataType) -> bool {
        match dt {
            crate::ast::types::DataType::IntegerVector { signing, .. }
            | crate::ast::types::DataType::IntegerAtom { signing, .. }
            | crate::ast::types::DataType::Implicit { signing, .. } => {
                matches!(signing, Some(crate::ast::types::Signing::Signed))
            }
            crate::ast::types::DataType::Simple { kind, .. } => {
                matches!(kind, crate::ast::types::SimpleType::String)
            }
            crate::ast::types::DataType::Real { .. }
            | crate::ast::types::DataType::Enum(_) => true,
            _ => false,
        }
    }

    /// For a struct-member DYNAMIC collection `name` (`{h}#<rel>`, no trailing
    /// `]`) whose element type is itself an associative array (`int d[][key]`
    /// inside a struct): the dynamic dimension is followed by one or more
    /// associative dims, so each row `d[i]` is its own per-object Assoc
    /// collection. Returns the row's associative key metadata needed to seed
    /// lazy row creation without touching the global metadata tables.
    fn extra_dyn_of_assoc(
        &self,
        name: &str,
    ) -> Option<Vec<(bool, Option<(u32, bool)>, bool)>> {
        use crate::ast::types::UnpackedDimension as UD;
        if !name.as_bytes().contains(&b'#') {
            return None;
        }
        let (_mdt, dims, depth) = self.struct_member_path_decl(name)?;
        // Dynamic outer dim, with at least the element row dim following, all
        // associative: `int d[][key][key2]` (rows are Assoc collections).
        if dims.len() <= depth + 1 || !matches!(dims.get(depth), Some(UD::Unsized(_))) {
            return None;
        }
        self.assoc_tail_key_meta(&dims[depth + 1..])
    }

    /// Put the collection `name` on the §7.8 collection registries, mirroring
    /// what a directly-declared collection gets: element cells at
    /// `<name>[k]`, the size shadow at `<name>.size`, queue append-on-write
    /// for the dynamic/queue kinds, key-stringified reads and default
    /// element widths for associative ones. Idempotent.
    pub(super) fn register_coll_name(
        &mut self,
        name: &str,
        kind: StructCollKind,
        elem_w: u32,
        string_key: bool,
    ) {
        // A struct/aggregate-nested ASSOCIATIVE collection (`{h}#st.a`, a
        // `{h}#`-owned name) is stored per-object in the instance's `extra`
        // map, so its metadata and values die with the object instead of
        // landing an owned `{h}#...` key in the global metadata tables. An
        // element ROW of a dynamic-of-assoc member (`{h}#st.d[0]`, trailing
        // `]`) is stored the same way (in the per-object row `st.d[0]`) so the
        // dynamic resize/clear can find it next to its parent.
        if kind == StructCollKind::Assoc
            && let Some((handle, rel)) = self.parse_owned_class_rel(name)
            && (!rel.ends_with(']') || self.parse_class_extra_assoc_row(name))
        {
            let ec = self.extract_extra_coll(handle, rel);
            ec.kind = Some(StructCollKind::Assoc);
            if ec.elem_width == 0 {
                ec.elem_width = elem_w;
            }
            ec.string_key = string_key;
            self.has_extra_class_colls = true;
            return;
        }
        // A struct-member DYNAMIC collection whose element type is itself an
        // associative array (`{h}#st.d` of `int d[][key]`) is routed per-object
        // as a `rows_external` Dynamic parent: its element rows are the
        // per-object Assoc collections `st.d[0]`, `st.d[1]`, ... in the same
        // `extra` map, so resize deletes exactly the rows it drops and the
        // whole subtree dies with the object. Rides the same admission gate as
        // the scalar-1-D arm below except the element is a nested Assoc.
        if kind == StructCollKind::Dynamic
            && let Some((handle, rel)) = self.parse_owned_class_rel(name)
            && !rel.ends_with(']')
            && let Some(tail_meta) = self.extra_dyn_of_assoc(name)
        {
            let (dyn_string_key, index, key_is_class) = tail_meta[0];
            let is_signed = self
                .struct_member_path_decl(name)
                .map(|(d, _, _)| Self::decl_is_signed(self.resolve_dt_ref(&d)))
                .unwrap_or(false);
            let ec = self.extract_extra_coll(handle, rel);
            ec.kind = Some(StructCollKind::Dynamic);
            ec.rows_external = true;
            ec.rows_assoc = true;
            if ec.elem_width == 0 {
                ec.elem_width = elem_w;
            }
            ec.string_key = dyn_string_key;
            ec.is_signed = is_signed;
            ec.assoc_index_width = index;
            ec.key_is_class = key_is_class;
            ec.assoc_tail_meta = tail_meta[1..].to_vec();
            self.has_extra_class_colls = true;
            return;
        }
        // A scalar 1-D struct-member queue/dynamic collection (`{h}#st.q`,
        // `{h}#st.d`) is likewise stored per-object: its element cells and
        // `.size` live in the instance's `extra` `Seq`, and its queue bound
        // rides the `ExtraCollection` metadata, so none of the owned `{h}#...`
        // metadata-table keys are produced. Multi-dim / struct / class-element
        // collections (whose element rows stay external/global) are deferred.
        if (kind == StructCollKind::Queue || kind == StructCollKind::Dynamic)
            && let Some((handle, rel)) = self.parse_owned_class_rel(name)
            && !rel.ends_with(']')
            && let Some((is_signed, max_size)) = self.extra_seq_scalar_1d(name, kind)
        {
            let ec = self.extract_extra_coll(handle, rel);
            ec.kind = Some(kind);
            if ec.elem_width == 0 {
                ec.elem_width = elem_w;
            }
            ec.is_signed = is_signed;
            ec.max_size = max_size;
            self.has_extra_class_colls = true;
            return;
        }
        if (kind == StructCollKind::Queue || kind == StructCollKind::Dynamic)
            && self.has_extra_class_colls
            && let Some((handle, rel)) = self.parse_class_extra_coll(name)
        {
            let _ = self.extract_extra_coll(handle, rel);
            return;
        }
        let name = name.to_string();
        let known = match kind {
            StructCollKind::Dynamic => self.has_dynamic_array(&name),
            // The return of a call takes its formals' members off
            // `dynamic_arrays` only (`pop_and_restore_queue_frame`).
            StructCollKind::Queue => self.has_queue_var(&name) && self.has_dynamic_array(&name),
            StructCollKind::Assoc => self.has_assoc_entry(&name),
            StructCollKind::Fixed | StructCollKind::FixedScalar => return,
        };
        if known {
            // A reused staging name (`__xz_ret_struct__.d`, the members of
            // every struct return) takes the element type of its new use:
            // kept, the first registration's `byte` elements truncated a
            // later return's `bit [31:0]` ones.
            if xezim_core::vhdl::enabled() && elem_w > 0 && self.module.assoc_elem_widths.get(&name) != Some(&elem_w) {
                if let Some(e) = self.module.arrays.get_mut(&name) {
                    e.2 = elem_w;
                }
                self.module.assoc_elem_widths.insert(name, elem_w);
            }
            return;
        }
        match kind {
            StructCollKind::Dynamic | StructCollKind::Queue => {
                class_metadata!(self.module.arrays, insert(name.clone(), (0, -1, elem_w)));
                class_metadata!(self.module.dynamic_arrays, insert(name.clone()));
                if kind == StructCollKind::Queue {
                    class_metadata!(self.module.queue_vars, insert(name.clone()));
                }
                if elem_w > 0 {
                    class_metadata!(self.module.assoc_elem_widths, insert(name.clone(), elem_w));
                }
                if self
                    .get_signal_value_by_name(&Self::name_with_suffix(&name, ".size"))
                    .is_none()
                {
                    self.set_queue_size(&name, 0);
                }
            }
            StructCollKind::Assoc => {
                class_metadata!(
                    self.module.associative_arrays,
                    insert(name.clone(), string_key)
                );
                if elem_w > 0 {
                    class_metadata!(self.module.assoc_elem_widths, insert(name, elem_w));
                }
            }
            StructCollKind::Fixed | StructCollKind::FixedScalar => {}
        }
    }

    /// `<obj>.<prop>[i]` where `prop` is a MULTI-DIMENSIONAL packed array
    /// (`bit [1:0][7:0] arr;`) — resolve the element to its bit slice of the
    /// property's raw integral value.
    ///
    /// A class property carries no per-element width at run time (the module
    /// scope equivalent comes from `packed_signal_elem_widths`, which only
    /// covers signals), so an index on one fell through to a plain BIT select:
    /// `arr[1]` on `16'hAABB` read back `1` instead of `8'hAA`, and an indexed
    /// WRITE was dropped entirely. The declared type retained in
    /// `ElaboratedClass::property_types` supplies the shape.
    ///
    /// Returns `None` — leaving the previous behavior in place — for anything
    /// not a resolvable multi-dimensional packed range, including an
    /// out-of-bounds index.
    pub(super) fn class_packed_elem_ref(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<ClassAggRef> {
        if self.no_class_objects() {
            return None;
        }
        // Only a packed-vector property can be this select; any other name
        // (an interface or module signal read in an assertion, say) skips
        // the receiver evaluation below.
        let prop = match &base.kind {
            ExprKind::MemberAccess(bx_member_access26) => { let member = &bx_member_access26.member; member.name.as_str() },
            ExprKind::Ident(h) => h.path.last()?.name.name.as_str(),
            _ => return None,
        };
        if !self.class_member_names().packed_vec_props.contains(prop) {
            return None;
        }
        let (handle, prop) = self.class_prop_receiver(base)?;
        let shape = self.class_prop_packed_shape(handle, &prop)?;
        let idx = self.eval_expr(index).to_index()?;
        self.packed_element_at(handle, prop, shape, idx)
    }

    fn packed_element_at(
        &self,
        handle: usize,
        prop: String,
        shape: (u32, u32, i64, i64),
        idx: i64,
    ) -> Option<ClassAggRef> {
        let (elem_w, total, left, right) = shape;
        if idx < left.min(right) || idx > left.max(right) {
            return None;
        }
        // `[1:0]` puts index 1 at the MS end; an ascending `[0:1]` puts index 0
        // there instead (§7.4.1).
        let slot = if left >= right {
            idx - right
        } else {
            right - idx
        };
        let off = (slot as u32).checked_mul(elem_w)?;
        if off.checked_add(elem_w)? > total {
            return None;
        }
        let two_state = self.class_prop_two_state(handle, &prop);
        Some(ClassAggRef::Packed {
            handle,
            prop,
            off,
            w: elem_w,
            total,
            two_state,
            signed: false,
        })
    }

    /// §7.4.1 / §6.18: followed through typedef aliases, does a declaration
    /// name a PACKED VECTOR (a vector, an integral atom, or an enum — a
    /// packed vector of its base type)? Class-local typedefs are searched
    /// before the design-wide table; an unresolvable alias, a struct or a
    /// class handle answers `false` and stays with the aggregate paths.
    ///
    /// Cheap syntactic gate for the `<obj>.<prop>[i]` select paths, which
    /// must not evaluate a receiver for every unrelated member select.
    pub(super) fn decl_is_packed_vector(
        dt: &crate::ast::types::DataType,
        local: Option<&super::elaborate::ElaboratedClass>,
        typedefs: &HashMap<String, crate::ast::types::DataType>,
    ) -> bool {
        use crate::ast::types::DataType;
        // Borrowed, never cloned: this runs once per member select on a
        // property, and a `DataType` clone carries its dimension expressions.
        let mut cur = dt;
        for _ in 0..32 {
            match cur {
                DataType::TypeReference { name, .. } => {
                    let Some(next) = local
                        .and_then(|cd| cd.typedef_targets.get(&name.name.name))
                        .or_else(|| typedefs.get(&name.name.name))
                    else {
                        return false;
                    };
                    cur = next;
                }
                // §6.19.1: an enum with no base type is `int` — still a vector.
                DataType::Enum(e) => match &e.base_type {
                    Some(base) => cur = base.as_ref(),
                    None => return true,
                },
                DataType::IntegerVector { .. }
                | DataType::Implicit { .. }
                | DataType::IntegerAtom { .. } => return true,
                // §7.2.1: a packed structure (or union) can be selected like
                // a vector of its total width.
                DataType::Struct(su) => return su.packed,
                _ => return false,
            }
        }
        false
    }

    /// §7.4.1 / §6.18: the packed dimensions of a declaration as evaluated
    /// `(left, right)` pairs, following typedef aliases and an enum's base
    /// type. The alias's own dimensions come first, then the target's, which
    /// is the order the slot arithmetic in [`Self::class_packed_elem_ref`]
    /// walks. An integral atom or an unbased enum contributes its single
    /// implicit dimension, so `byte b; b[3]` selects a bit of it.
    fn decl_packed_dim_bounds<P: super::elaborate::ParamLookup>(
        dt: &crate::ast::types::DataType,
        local: Option<&super::elaborate::ElaboratedClass>,
        typedefs: &HashMap<String, crate::ast::types::DataType>,
        params: &P,
    ) -> Option<Vec<(i64, i64)>> {
        use crate::ast::types::{DataType, IntegerAtomType};
        let mut out: Vec<(i64, i64)> = Vec::new();
        // Borrowed, never cloned — same reason as `decl_is_packed_vector`.
        let mut cur = dt;
        for _ in 0..32 {
            match cur {
                DataType::TypeReference {
                    name, dimensions, ..
                } => {
                    Self::push_dim_bounds(&mut out, dimensions, params)?;
                    cur = local
                        .and_then(|cd| cd.typedef_targets.get(&name.name.name))
                        .or_else(|| typedefs.get(&name.name.name))?;
                }
                DataType::Enum(e) => {
                    // §7.4.2: dims written after the enum body are a packed
                    // array of the enum; then its base supplies the element.
                    Self::push_dim_bounds(&mut out, &e.dimensions, params)?;
                    match &e.base_type {
                        Some(base) => cur = base.as_ref(),
                        // §6.19.1: an enum with no base type is `int`.
                        None => {
                            out.push((31, 0));
                            return Some(out);
                        }
                    }
                }
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } => {
                    Self::push_dim_bounds(&mut out, dimensions, params)?;
                    return Some(out);
                }
                DataType::IntegerAtom { kind, .. } => {
                    let w = match kind {
                        IntegerAtomType::Byte => 8,
                        IntegerAtomType::ShortInt => 16,
                        IntegerAtomType::Int | IntegerAtomType::Integer => 32,
                        IntegerAtomType::LongInt | IntegerAtomType::Time => 64,
                    };
                    out.push((w - 1, 0));
                    return Some(out);
                }
                // §7.2.1: a packed structure is one vector of its members'
                // total width (a packed union: of its widest member); dims
                // written after the body make a packed array of it.
                DataType::Struct(su) if su.packed => {
                    Self::push_dim_bounds(&mut out, &su.dimensions, params)?;
                    let mut w: i64 = 0;
                    for m in &su.members {
                        let mw =
                            Self::decl_packed_dim_bounds(&m.data_type, local, typedefs, params)?
                                .iter()
                                .map(|&(l, r)| (l - r).abs() + 1)
                                .product::<i64>();
                        let n = m.declarators.len().max(1) as i64;
                        w = match su.kind {
                            crate::ast::types::StructUnionKind::Struct => w + mw * n,
                            crate::ast::types::StructUnionKind::Union => w.max(mw),
                        };
                    }
                    if w == 0 {
                        return None;
                    }
                    out.push((w - 1, 0));
                    return Some(out);
                }
                _ => return None,
            }
        }
        None
    }

    fn push_dim_bounds<P: super::elaborate::ParamLookup>(
        out: &mut Vec<(i64, i64)>,
        dims: &[crate::ast::types::PackedDimension],
        params: &P,
    ) -> Option<()> {
        for d in dims {
            let crate::ast::types::PackedDimension::Range { left, right, .. } = d else {
                return None;
            };
            out.push((
                crate::elaborate::const_eval_i64_with_params_env(left, Some(params))?,
                crate::elaborate::const_eval_i64_with_params_env(right, Some(params))?,
            ));
        }
        Some(())
    }

    /// Shape of a multi-dimensional packed-array class property as
    /// `(element_width, total_width, outer_left, outer_right)`. `None` unless
    /// the declared type is a packed vector with at least two dimensions whose
    /// bounds all resolve.
    pub(super) fn class_prop_packed_shape(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<(u32, u32, i64, i64)> {
        let inst = self.heap.get(handle)?.as_ref()?;
        self.class_prop_packed_shape_inner(&inst.class_name, Some(inst), prop)
    }

    pub(super) fn class_prop_packed_shape_for_class(
        &self,
        class_name: &str,
        prop: &str,
    ) -> Option<(u32, u32, i64, i64)> {
        self.class_prop_packed_shape_inner(class_name, None, prop)
    }

    fn class_prop_packed_shape_inner(
        &self,
        class_name: &str,
        inst: Option<&ClassInstance>,
        prop: &str,
    ) -> Option<(u32, u32, i64, i64)> {
        // Class value parameters are instance properties (§8.25), so they can
        // size the range; fall back to module scope for everything else.
        //
        // Collect only the OVERRIDES here. Cloning `module.parameters` up
        // front cost a full HashMap clone on every call — including on the
        // several early-return paths below, which never look at a parameter
        // at all. On the axi4 UVM AVIP this one clone was the largest named
        // contributor to both the allocator and `memmove`. The map is now
        // materialised only if a packed dimension actually needs
        // const-evaluating, and is BORROWED outright when the class chain
        // contributes no overrides (the common case).
        let mut param_overrides: Vec<(String, Value)> = Vec::new();
        let mut cur = Some(class_name.to_string());
        let mut seen: HashSet<String> = HashSet::default();
        let mut decl: Option<&crate::ast::types::DataType> = None;
        // The declaring class, whose local typedefs an ALIAS-typed property
        // may name (`class c; typedef bit [7:0] loc_t; loc_t m;`).
        let mut declarer: Option<&super::elaborate::ElaboratedClass> = None;
        while let Some(cn) = cur {
            if !seen.insert(cn.clone()) {
                break;
            }
            let cd = self.module.classes.get(&cn)?;
            // A property that ALSO has unpacked dimensions (`bit [1:0][7:0]
            // arr [4];`, a queue, an associative array) indexes its unpacked
            // dimension first (§7.4.2) — that is not this select, so leave
            // those to the collection paths.
            if cd.array_properties.contains_key(prop)
                || cd.array_nd_properties.contains_key(prop)
                || cd.queue_properties.contains_key(prop)
                || cd.assoc_properties.contains_key(prop)
                // Static collections index their unpacked dimension first
                // too (§7.4.2) — route them to the collection paths, not
                // the packed-select machinery.
                || cd.static_collections.iter().any(|(n, _, _)| n == prop)
                // A fixed-size static array indexes its unpacked dimension
                // first as well — it is an array, just a globally-stored one.
                || cd.static_fixed_arrays.iter().any(|(n, ..)| n == prop)
            {
                return None;
            }
            if let Some(inst) = inst {
                for (pname, _) in cd.param_defaults.iter() {
                    if let Some(v) = inst.get_unslotted_prop(pname) {
                        param_overrides.push((pname.clone(), v.clone()));
                    }
                }
            }
            if let Some(dt) = cd.property_types.get(prop) {
                decl = Some(dt);
                declarer = Some(cd.as_ref());
                break;
            }
            cur = cd.extends.clone();
        }
        let decl = decl?;
        // §7.4.1 / §6.18: the declared type may be an ALIAS (`byte_t tx;`,
        // `pair_t [1:0] pair;`) or an ENUM (a packed vector of its base), and
        // `property_types` keeps the alias itself. Matching on the
        // IntegerVector/Implicit arms alone therefore saw no dimensions at
        // all, so `this.tx[3] = 1'b1` fell through every arm and was silently
        // dropped — while the SAME write on a `bit [7:0]` property landed.
        // Reject a non-vector shape before the
        // parameter scope is materialised; the dimensions themselves are
        // resolved below when they are actually needed.
        if !Self::decl_is_packed_vector(decl, declarer, &self.module.typedef_types) {
            return None;
        }
        // Only now is a parameter scope needed.
        let ov_map: HashMap<String, Value>;
        let params = if param_overrides.is_empty() {
            super::elaborate::ParamEnv::Single(&self.module.parameters)
        } else {
            // Leaf class first (§8.25): later (ancestor) entries overwrite
            // earlier ones, matching the sequential insert loop.
            ov_map = param_overrides.into_iter().collect();
            super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top: &ov_map,
            }
        };
        let dims =
            Self::decl_packed_dim_bounds(decl, declarer, &self.module.typedef_types, &params)?;
        // A SINGLE packed dimension is a plain vector, whose element is one
        // bit. Reads of `obj.v[i]` fell through to a generic bit-select and
        // were fine, but the WRITE had no handler at all and was silently
        // dropped — `obj.v[15] = 1'b1` left the property unchanged while the
        // part-select `obj.v[15:8] = ...` beside it worked. Resolving it here
        // gives the write a target, and the slot arithmetic below already
        // honours an ascending declaration.
        let &(left, right) = dims.first()?;
        let mut elem_w: u32 = 1;
        for &(l, r) in &dims[1..] {
            elem_w = elem_w.checked_mul(((l - r).abs() + 1) as u32)?;
        }
        let outer = ((left - right).abs() + 1) as u32;
        Some((elem_w, elem_w.checked_mul(outer)?, left, right))
    }

    /// Module parameters overlaid with the class-parameter values bound on
    /// `handle` (leaf class first, §8.25), for sizing declarations that
    /// reference either scope — e.g. a struct member `bit [W-1:0] f;` inside
    /// an inline-struct property of `box #(W)`.
    pub(super) fn instance_param_scope(&self, handle: usize) -> HashMap<String, Value> {
        let mut params = self.copy_param_table();
        for (n, v) in self.instance_value_params(handle) {
            params.insert(n, v);
        }
        params
    }

    /// Lightweight per-instance parameter overlay (value parameters plus
    /// type-parameter bit-width bindings for `$bits(T)`), empty for
    /// non-parameterized classes so `instance_param_env` borrows
    /// `self.module.parameters` without copying it.
    pub(super) fn instance_param_overlay(&self, handle: usize) -> HashMap<String, Value> {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return HashMap::default();
        };
        let cn = inst.class_name.as_str();
        let has_val = self.class_chain_has_value_params(cn);
        let has_ty = self.class_chain_has_type_params(cn);
        if !has_val && !has_ty {
            return HashMap::default();
        }
        let mut top = HashMap::default();
        if has_val {
            for (n, v) in self.instance_value_params(handle) {
                top.insert(n, v);
            }
        }
        if has_ty {
            for (tp, w) in self.instance_type_param_widths(handle) {
                top.insert(tp, Value::from_u64(u64::from(w), w));
            }
        }
        top
    }

    /// `instance_param_scope` borrowed rather than copied, for a lookup on
    /// every method call (#1276). The object's class parameters take
    /// precedence over names in the enclosing design scope.
    pub(super) fn instance_param_env<'a>(
        &'a self,
        values: &'a HashMap<String, Value>,
    ) -> super::elaborate::ParamEnv<'a> {
        if values.is_empty() {
            super::elaborate::ParamEnv::Single(&self.module.parameters)
        } else {
            super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top: values,
            }
        }
    }

    /// The class value parameters bound on object `handle`, leaf class first
    pub(super) fn instance_value_param_names(&self, class_name: &str) -> Rc<Vec<String>> {
        if let Some(cached) = self
            .class_value_param_names
            .borrow()
            .get(class_name)
            .cloned()
        {
            return cached;
        }
        let mut names = Vec::new();
        let mut cur = Some(class_name);
        let mut seen: HashSet<&str> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn) {
                break;
            }
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            for (name, _) in cd.param_defaults.iter() {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            cur = cd.extends.as_deref();
        }
        let names = Rc::new(names);
        self.class_value_param_names
            .borrow_mut()
            .insert(class_name.to_string(), Rc::clone(&names));
        names
    }

    /// (§8.25): each specialization's own values, as its methods see them.
    pub(super) fn instance_value_params(&self, handle: usize) -> Vec<(String, Value)> {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return Vec::new();
        };
        let names = self.instance_value_param_names(&inst.class_name);
        // Read values every time: only declarations are shared, not object
        // state. Missing parameters retain the previous lookup behavior.
        names
            .iter()
            .filter_map(|name| {
                inst.read_prop(name)
                    .map(|value| (name.clone(), value.clone()))
            })
            .collect()
    }

    /// §8.25: the TYPE parameters visible on `handle`'s class chain, each
    /// bound to a value whose width is the concrete type the specialization
    /// selects — `$bits(TD)` in a range then folds against the binding, the
    /// same overlay `resolve_prop_packed_width` applies. Bindings that name
    /// no integral width (string, real, class handle) are skipped.
    pub(super) fn instance_type_param_widths(&self, handle: usize) -> Vec<(String, u32)> {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return Vec::new();
        };
        let mut out: Vec<(String, u32)> = Vec::new();
        let mut cur: Option<&str> = Some(inst.class_name.as_str());
        let mut guard = 0usize;
        while let Some(cn) = cur {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some(c) = self.module.classes.get(cn) else {
                break;
            };
            for tp in c.type_param_names.iter() {
                if out.iter().any(|(n, _)| n == tp) {
                    continue;
                }
                if let Some(concrete) = self.obj_type_param(handle, cn, tp)
                    && let Some(w) = self.concrete_type_width(&concrete)
                {
                    out.push((tp.clone(), w));
                }
            }
            cur = c.extends.as_deref();
        }
        out
    }

    /// Allocation-free equality check against `instance_value_params(handle)`.
    pub(super) fn instance_value_params_are(
        &self,
        handle: Option<usize>,
        expected: &[(String, Value)],
    ) -> bool {
        let Some(h) = handle else {
            return expected.is_empty();
        };
        let Some(inst) = self.heap.get(h).and_then(|o| o.as_ref()) else {
            return expected.is_empty();
        };
        let names = self.instance_value_param_names(&inst.class_name);
        let mut idx = 0usize;
        for name in names.iter() {
            if let Some(val) = inst.read_prop(name) {
                let Some((en, ev)) = expected.get(idx) else {
                    return false;
                };
                if en != name || ev != val {
                    return false;
                }
                idx += 1;
            }
        }
        idx == expected.len()
    }

    /// `(handle, prop, elem_struct)` when `lvalue` — with any trailing element
    /// select stripped — names a CLASS PROPERTY whose element type is an
    /// unpacked struct. Drives a member-wise decomposition of a whole-element
    /// write into the same cells `class_unpacked_leaf` reads back.
    /// Cheap syntactic pre-check for the class unpacked-struct array
    /// write paths: the lvalue's root identifier must name a class
    /// property declared as an unpacked struct (of any class). Computed
    /// once from `property_types`; a UVM run otherwise paid a receiver
    /// resolution on every blocking assignment (+1.3% instructions on the
    /// axi4 benchmark) for a write shape it never has.
    pub(super) fn lvalue_root_is_unpacked_struct_prop(
        &self,
        lvalue: &Expression,
        allow_bare: bool,
    ) -> bool {
        if self.no_class_objects() {
            return false;
        }
        // The common `x = ..` write: one bare identifier, no select. Only
        // the whole-array pattern site (`A = '{..}`) may pass one through.
        if !allow_bare {
            if let ExprKind::Ident(h) = &lvalue.kind {
                if h.path.len() == 1 && h.path[0].selects.is_empty() {
                    return false;
                }
            }
        }
        let set = self.unpacked_struct_prop_names.get_or_init(|| {
            let mut set: HashSet<String> = HashSet::default();
            for cd in self.module.classes.values() {
                for (name, dt) in cd.property_types.iter() {
                    let dt = Self::resolve_type_ref(dt, &self.module.typedef_types);
                    if let DataType::Struct(su) = &dt {
                        if Self::spreads_member_wise(su) {
                            set.insert(name.clone());
                        }
                    }
                }
            }
            set
        });
        if set.is_empty() {
            return false;
        }
        let mut cur = lvalue;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, .. } => cur = expr.as_ref(),
                ExprKind::Ident(h) => {
                    return h.path.len() <= 2
                        && h.path.iter().any(|seg| set.contains(&seg.name.name));
                }
                ExprKind::MemberAccess(bx_member_access27) => {let (expr, member) = (&bx_member_access27.expr, &bx_member_access27.member);
                    if set.contains(&member.name) {
                        return true;
                    }
                    cur = expr.as_ref();
                }
                _ => return false,
            }
        }
    }

    /// §10.4.2, §8.9 (#1791): if `lvalue` indexes a static fixed array of
    /// unpacked structs (`ssc[1]`, `this.ssc[k]`, `h.ssc[k]`, `Cls::ssc[k]`),
    /// return the element struct definition.
    pub(super) fn static_fixed_array_struct_of(
        &mut self,
        lvalue: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        if self.module.classes.is_empty() {
            return None;
        }
        let base = match &lvalue.kind {
            ExprKind::Index { .. } => Self::split_row_selects(lvalue).0,
            ExprKind::Ident(h) if h.path.last().is_some_and(|s| !s.selects.is_empty()) => {
                let mut bare = h.clone();
                if let Some(last) = bare.path.last_mut() {
                    last.selects.clear();
                }
                Expression::new(ExprKind::Ident(Box::new(*bare)), lvalue.span)
            }
            _ => return None,
        };
        let (cls, prop) = match &base.kind {
            ExprKind::Ident(h) if h.path.len() == 1 && h.path[0].selects.is_empty() => {
                let name = h.path[0].name.name.as_str();
                if self.method_local_shadows(name) {
                    return None;
                }
                let cls = self
                    .this_stack
                    .last()
                    .copied()
                    .flatten()
                    .and_then(|hd| self.heap.get(hd).and_then(|o| o.as_ref()))
                    .map(|i| i.class_name.to_string())
                    .or_else(|| self.class_context_stack.last().cloned().flatten())?;
                (cls, name.to_string())
            }
            ExprKind::MemberAccess(bx_member_access28) => {let (recv, member) = (&bx_member_access28.expr, &bx_member_access28.member);
                let cls = if matches!(recv.kind, ExprKind::This) {
                    self.this_stack
                        .last()
                        .copied()
                        .flatten()
                        .and_then(|hd| self.heap.get(hd).and_then(|o| o.as_ref()))
                        .map(|i| i.class_name.to_string())?
                } else if let Some(hd) = self.eval_handle_expr(recv).filter(|&hd| hd != 0) {
                    self.heap.get(hd)?.as_ref()?.class_name.to_string()
                } else if let ExprKind::Ident(rh) = &recv.kind
                    && rh.path.len() == 1
                    && rh.path[0].selects.is_empty()
                    && self.module.classes.contains_key(&rh.path[0].name.name)
                {
                    rh.path[0].name.name.clone()
                } else {
                    return None;
                };
                (cls, member.name.clone())
            }
            ExprKind::Ident(h)
                if h.path.len() >= 2 && h.path.last().is_some_and(|s| s.selects.is_empty()) =>
            {
                let recv = Self::hier_receiver_expr(h, base.span);
                let prop = h.path.last().unwrap().name.name.clone();
                let cls = if let Some(hd) = self.eval_handle_expr(&recv).filter(|&hd| hd != 0) {
                    self.heap.get(hd)?.as_ref()?.class_name.to_string()
                } else if h.path.len() == 2
                    && h.path[0].selects.is_empty()
                    && self.module.classes.contains_key(&h.path[0].name.name)
                {
                    h.path[0].name.name.clone()
                } else {
                    return None;
                };
                (cls, prop)
            }
            _ => return None,
        };
        let mut cur: Option<&str> = Some(cls.as_str());
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            if cd.static_fixed_arrays.iter().any(|(n, ..)| n == &prop) {
                let dt = cd.property_types.get(&prop)?;
                let su = self.unpacked_struct_of(dt)?;
                return Self::spreads_member_wise(&su).then_some(su);
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    pub(super) fn class_unpacked_array_prop_of(
        &mut self,
        lvalue: &Expression,
    ) -> Option<(usize, String, crate::ast::types::StructUnionType)> {
        if self.no_class_objects() {
            return None;
        }
        let recv = match self.class_prop_receiver(lvalue) {
            Some(r) => Some(r),
            None => match &lvalue.kind {
                ExprKind::Index { expr, .. } => self.class_prop_receiver(expr),
                ExprKind::Ident(h)
                    if h.path.last().is_some_and(|s| !s.selects.is_empty()) =>
                {
                    let mut bare = h.clone();
                    if let Some(last) = bare.path.last_mut() {
                        last.selects.clear();
                    }
                    let e = Expression::new(ExprKind::Ident(Box::new(*bare)), lvalue.span);
                    self.class_prop_receiver(&e)
                }
                _ => None,
            },
        };
        let (handle, prop) = recv?;
        let su = self.class_prop_struct(handle, &prop)?;
        Self::spreads_member_wise(&su).then(|| (handle, prop, (*su).clone()))
    }

    /// True when the READ path (`class_unpacked_leaf`) owns this element's
    /// leaves — i.e. they live in the instance property map as
    /// `<prop>[i].<member>`, not under an instance-scoped SIGNAL name. Used to
    /// keep whole-element / whole-array writes in the same store the reads use.
    pub(super) fn class_unpacked_elem_is_heap_owned(&mut self, lvalue: &Expression) -> bool {
        let Some((handle, prop, su)) = self.class_unpacked_array_prop_of(lvalue) else {
            return false;
        };
        // The whole-array pattern probe adds one index. For an N-D
        // property that only selects a row, whose leaves use the flat store.
        let scoped = format!("{handle}#{prop}");
        if self.module.arrays_2d.contains_key(&scoped) || self.module.arrays_nd.contains_key(&scoped) {
            return false;
        }
        let Some(first_key) = self
            .unpacked_struct_leaf_keys("X", &su)
            .into_iter()
            .next()
            .map(|(k, _, _)| k)
        else {
            return false;
        };
        let Some(suffix) = first_key.strip_prefix("X.") else {
            return false;
        };
        let mut probe = lvalue.clone();
        for seg in suffix.split('.') {
            if let Some(open) = seg.find('[') {
                probe = Self::append_member_expr(&probe, &seg[..open]);
                let mut rest = &seg[open..];
                while let Some(end) = rest.find(']') {
                    let idx_str = &rest[1..end];
                    let Ok(idx) = idx_str.parse::<i64>() else {
                        return false;
                    };
                    probe = Self::index_expr(&probe, idx);
                    rest = &rest[end + 1..];
                }
            } else {
                probe = Self::append_member_expr(&probe, seg);
            }
        }
        matches!(
            self.class_unpacked_leaf(&probe),
            Some(ClassAggRef::Unpacked { .. } | ClassAggRef::UnpackedSlice { .. })
        )
    }

    /// Whether `e` is a plain reference chain (identifier/member/index with no
    /// calls or conditionals) whose members can be read directly via `.m`/`[i]`.
    pub(super) fn plain_struct_reference(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Paren(inner) => Self::plain_struct_reference(inner),
            ExprKind::This => true,
            ExprKind::Ident(h) => h.path.iter().all(|s| {
                s.selects
                    .iter()
                    .all(|sel| !Self::expr_has_call_or_side_effect(sel))
            }),
            ExprKind::MemberAccess(bx_member_access29) => { let expr = &bx_member_access29.expr; Self::plain_struct_reference(expr) },
            ExprKind::Index { expr, index } => {
                Self::plain_struct_reference(expr) && !Self::expr_has_call_or_side_effect(index)
            }
            _ => false,
        }
    }

    pub(super) fn expr_has_call_or_side_effect(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Call(_bx_call5) => true,
            ExprKind::SystemCall(_bx_system_call) => true,
            ExprKind::AssignExpr { .. } => true,
            ExprKind::Paren(inner) | ExprKind::Unary { operand: inner, .. } => {
                Self::expr_has_call_or_side_effect(inner)
            }
            ExprKind::Binary { left, right, .. } => {
                Self::expr_has_call_or_side_effect(left)
                    || Self::expr_has_call_or_side_effect(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::expr_has_call_or_side_effect(condition)
                    || Self::expr_has_call_or_side_effect(then_expr)
                    || Self::expr_has_call_or_side_effect(else_expr)
            }
            ExprKind::Index { expr, index } => {
                Self::expr_has_call_or_side_effect(expr)
                    || Self::expr_has_call_or_side_effect(index)
            }
            ExprKind::MemberAccess(bx_member_access30) => { let expr = &bx_member_access30.expr; Self::expr_has_call_or_side_effect(expr) },
            _ => false,
        }
    }

    /// §7.2.2, §7.6 (#1789, #1791): slice a packed whole-struct `Value` (from
    /// a call or value expression) into `(leaf_path_suffix, Value)` pairs in
    /// `struct_leaf_layout("X", su)` order, restoring `real` and overflow
    /// `string` leaves.
    pub(super) fn cut_packed_struct_leaves(
        &self,
        su: &crate::ast::types::StructUnionType,
        fields: &[(String, u32, u32, bool)],
        v: &Value,
    ) -> Vec<(String, Value)> {
        let mut texts: HashMap<usize, Value> = self
            .struct_value_texts(su, fields, 1, v)
            .into_iter()
            .collect();
        let mut out = Vec::with_capacity(fields.len());
        for (idx, (key, off, w, is_real)) in fields.iter().enumerate() {
            let mv = if let Some(tv) = texts.remove(&idx) {
                tv
            } else {
                let mut mv = v.range_select((*off + *w - 1) as usize, *off as usize);
                if *is_real {
                    mv = Value::from_f64(f64::from_bits(mv.to_u64().unwrap_or(0)));
                }
                mv
            };
            if let Some(suffix) = key.strip_prefix('X') {
                out.push((suffix.to_string(), mv));
            }
        }
        out
    }

    /// Write one unpacked-struct value into a class-property element's leaf
    /// cells, member by member, so each lands via the (working) per-leaf path.
    pub(super) fn assign_class_unpacked_elem(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) {
        self.assign_class_unpacked_elem_with_types(lvalue, rvalue, su, &[]);
    }

    pub(super) fn assign_class_unpacked_elem_with_types(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        su: &crate::ast::types::StructUnionType,
        outer_types: &[(DataType, Expression)],
    ) {
        let items = match &self.unpacked_pattern(rvalue).kind {
            ExprKind::AssignmentPattern(its) => Some(its.clone()),
            _ => None,
        };
        // A call or value expression (`mk()`, ternary) is evaluated ONCE and
        // unpacked across every leaf (including fixed-size array members and
        // nested structs, #1789). Spreading `mk().a` and `mk().b` would re-run
        // it or fail on indexed members.
        if items.is_none()
            && !Self::plain_struct_reference(rvalue)
            && !self.struct_has_collection_member(su)
        {
            let fields = self.struct_leaf_layout("X", su);
            if !fields.is_empty() && fields.iter().all(|(_, _, w, _)| *w > 0) {
                let v = self.eval_expr(rvalue);
                for (suffix, mv) in self.cut_packed_struct_leaves(su, &fields, &v) {
                    self.assign_value(&Self::append_leaf_path(lvalue, &suffix), &mv);
                }
                return;
            }
        }
        let Some(its) = items.as_deref() else {
            // §7.2.2, §7.6 (#1789): copy every member of the struct, including
            // fixed unpacked-array members element by element and nested
            // unpacked structs recursively.
            for m in &su.members {
                for md in &m.declarators {
                    let mn = md.name.name.as_str();
                    let lhs_f = Self::append_member_expr(lvalue, mn);
                    let rhs_f = Self::append_member_expr(rvalue, mn);
                    let dims = self.member_dims(&m.data_type, &md.dimensions);
                    if !dims.is_empty() {
                        if let Some(elem_indices) = self.member_elem_indices(&dims) {
                            let inner = self.unpacked_struct_of(&m.data_type);
                            for idxs in elem_indices {
                                let mut lhs_e = lhs_f.clone();
                                let mut rhs_e = rhs_f.clone();
                                for idx in idxs {
                                    lhs_e = Self::index_expr(&lhs_e, idx);
                                    rhs_e = Self::index_expr(&rhs_e, idx);
                                }
                                if let Some(ref inner_su) = inner {
                                    self.assign_class_unpacked_elem(&lhs_e, &rhs_e, inner_su);
                                } else {
                                    let v = self.eval_pattern_leaf_value(&m.data_type, &rhs_e, None);
                                    self.assign_value(&lhs_e, &v);
                                }
                            }
                        } else if Self::coll_kind_of(&dims).is_some() {
                            self.assign_struct_member_coll(&lhs_f, &rhs_f);
                        }
                    } else if let Some(inner) = self.unpacked_struct_of(&m.data_type) {
                        self.assign_class_unpacked_elem(&lhs_f, &rhs_f, &inner);
                    } else {
                        let v = self.eval_pattern_leaf_value(&m.data_type, &rhs_f, None);
                        self.assign_value(&lhs_f, &v);
                    }
                }
            }
            return;
        };
        let is_struct_member = |name: &str| {
            su.members
                .iter()
                .any(|m| m.declarators.iter().any(|md| md.name.name == name))
        };
        let mut combined_types: Vec<(DataType, Expression)> = its
            .iter()
            .filter_map(|item| {
                if let AssignmentPatternItem::Named(id, _) = item
                    && is_struct_member(&id.name)
                {
                    return None;
                }
                self.array_pattern_type_key(item)
                    .map(|(dt, e)| (dt, e.clone()))
            })
            .collect();
        combined_types.extend(outer_types.iter().cloned());

        let bound: Vec<_> = self
            .bind_struct_pattern_items(su, its)
            .into_iter()
            .map(|(mn, mdt, dims, e, explicit)| (mn, mdt, dims, e.cloned(), explicit))
            .collect();
        for (mn, mdt, dims, e, explicit) in bound {
            let lhs_f = Self::append_member_expr(lvalue, &mn);
            let matched_outer = if !outer_types.is_empty() && dims.is_empty() {
                outer_types
                    .iter()
                    .rev()
                    .find(|(kt, _)| self.pattern_type_matches(&mdt, kt))
                    .map(|(_, v)| v.clone())
            } else {
                None
            };
            let (rhs_f, rhs_outer, rhs_explicit) = if let Some(ov) = matched_outer {
                (ov, outer_types, true)
            } else if let Some(e) = e {
                (e, if explicit { outer_types } else { combined_types.as_slice() }, explicit)
            } else if !combined_types.is_empty()
                && (!dims.is_empty()
                    || self.unpacked_struct_of(&mdt).is_some()
                    || crate::compiler::packed_assignment_pattern_plan::is_packed_aggregate(
                        &mdt, self,
                    ))
            {
                (
                    Expression::new(ExprKind::AssignmentPattern(Vec::new()), rvalue.span),
                    combined_types.as_slice(),
                    false,
                )
            } else {
                continue;
            };

            if !dims.is_empty() {
                if let Some(lists) = self.member_dim_indices(&dims) {
                    self.assign_class_unpacked_array_member(
                        &lhs_f,
                        &mdt,
                        &lists,
                        Some(&rhs_f),
                        rhs_outer,
                    );
                } else if rhs_explicit && Self::coll_kind_of(&dims).is_some() {
                    self.assign_struct_member_coll(&lhs_f, &rhs_f);
                }
                continue;
            }
            if let Some(inner) = self.unpacked_struct_of(&mdt) {
                self.assign_class_unpacked_elem_with_types(&lhs_f, &rhs_f, &inner, rhs_outer);
            } else if !rhs_explicit && !rhs_outer.is_empty() {
                if let Some(v) = self.eval_packed_with_outer_types(
                    &rhs_f,
                    &mdt,
                    rhs_outer.iter().map(|(kt, v)| (kt, v)),
                ) {
                    self.assign_value(&lhs_f, &v);
                } else {
                    let v = self.eval_pattern_leaf_value(&mdt, &rhs_f, None);
                    self.assign_value(&lhs_f, &v);
                }
            } else {
                let v = self.eval_pattern_leaf_value(&mdt, &rhs_f, None);
                self.assign_value(&lhs_f, &v);
            }
        }
    }

    fn assign_class_unpacked_array_member(
        &mut self,
        lhs: &Expression,
        elem_dt: &DataType,
        lists: &[Vec<i64>],
        rhs: Option<&Expression>,
        outer_types: &[(DataType, Expression)],
    ) {
        let Some((indices, rest)) = lists.split_first() else {
            let matched = outer_types
                .iter()
                .rev()
                .find(|(kt, _)| self.pattern_type_matches(elem_dt, kt))
                .map(|(_, v)| v);
            let Some(val) = matched.or(rhs) else {
                return;
            };
            if let Some(inner) = self.unpacked_struct_of(elem_dt) {
                self.assign_class_unpacked_elem_with_types(lhs, val, &inner, outer_types);
            } else if !outer_types.is_empty()
                && let Some(v) = self.eval_packed_with_outer_types(
                    val,
                    elem_dt,
                    outer_types.iter().map(|(kt, v)| (kt, v)),
                )
            {
                self.assign_value(lhs, &v);
            } else {
                let v = self.eval_pattern_leaf_value(elem_dt, val, None);
                self.assign_value(lhs, &v);
            }
            return;
        };
        if let Some(r) = rhs
            && let ExprKind::AssignmentPattern(items) = &self.unpacked_pattern(r).kind
        {
            if rest.is_empty() {
                let elems: Vec<Option<Expression>> = self
                    .pattern_elems_for_type(items, indices, elem_dt)
                    .into_iter()
                    .map(|o| o.cloned())
                    .collect();
                let mut combined: Vec<(DataType, Expression)> = items
                    .iter()
                    .filter_map(|it| {
                        self.array_pattern_type_key(it)
                            .map(|(dt, e)| (dt, e.clone()))
                    })
                    .collect();
                combined.extend(outer_types.iter().cloned());
                let matched_outer = outer_types
                    .iter()
                    .rev()
                    .find(|(kt, _)| self.pattern_type_matches(elem_dt, kt))
                    .map(|(_, v)| v);
                for (k, &idx) in indices.iter().enumerate() {
                    let elem_lhs = Self::index_expr(lhs, idx);
                    let cell_rhs = matched_outer
                        .cloned()
                        .or_else(|| elems.get(k).and_then(|o| o.clone()));
                    if let Some(cr) = cell_rhs {
                        let cell_outer = if matched_outer.is_some() {
                            outer_types
                        } else {
                            combined.as_slice()
                        };
                        self.assign_class_unpacked_array_member(
                            &elem_lhs,
                            elem_dt,
                            &[],
                            Some(&cr),
                            cell_outer,
                        );
                    }
                }
                return;
            }
            let mut combined: Vec<(DataType, Expression)> = items
                .iter()
                .filter_map(|it| {
                    self.array_pattern_type_key(it)
                        .map(|(dt, e)| (dt, e.clone()))
                })
                .collect();
            combined.extend(outer_types.iter().cloned());
            let items_owned = items.clone();
            let elems: Vec<Option<Expression>> = self
                .pattern_elems(&items_owned, indices)
                .into_iter()
                .map(|o| o.cloned())
                .collect();
            for (k, &idx) in indices.iter().enumerate() {
                let elem_lhs = Self::index_expr(lhs, idx);
                let sub = elems.get(k).and_then(|o| o.clone()).unwrap_or_else(|| {
                    Expression::new(ExprKind::AssignmentPattern(Vec::new()), r.span)
                });
                self.assign_class_unpacked_array_member(
                    &elem_lhs,
                    elem_dt,
                    rest,
                    Some(&sub),
                    &combined,
                );
            }
            return;
        }
        for &idx in indices {
            let elem_lhs = Self::index_expr(lhs, idx);
            self.assign_class_unpacked_array_member(&elem_lhs, elem_dt, rest, rhs, outer_types);
        }
    }

    /// §7.2: `rvalue` names an unpacked-struct ELEMENT (`q[i]`, `o.q[i]`,
    /// `q[i].inner`) through selects, members and side-effect-free indices
    /// only, so each of its members can be read as `rvalue.<m>` without
    /// re-running anything.
    pub(super) fn is_struct_elem_ref(e: &Expression) -> bool {
        fn pure(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Number(_)
                | ExprKind::StringLiteral(_)
                | ExprKind::This
                | ExprKind::Dollar => true,
                ExprKind::Ident(h) => h.path.iter().all(|s| s.selects.iter().all(pure)),
                ExprKind::Index { expr, index } => pure(expr) && pure(index),
                ExprKind::MemberAccess(bx_member_access31) => { let expr = &bx_member_access31.expr; pure(expr) },
            ExprKind::Paren(expr) => { pure(expr) },
                ExprKind::Unary { op, operand } => {
                    !matches!(
                        op,
                        UnaryOp::PreIncr | UnaryOp::PreDecr | UnaryOp::PostIncr | UnaryOp::PostDecr
                    ) && pure(operand)
                }
                ExprKind::Binary { left, right, .. } => pure(left) && pure(right),
                // §7.4.5: a structure element may have a computed index.
                // Decompose only when each member can repeat the selection.
                ExprKind::RangeSelect(r) => pure(&r.expr) && pure(&r.left) && pure(&r.right),
                ExprKind::Concatenation(items) => items.iter().all(pure),
                ExprKind::Replication(r) => pure(&r.count) && r.exprs.iter().all(pure),
                ExprKind::Conditional { condition, then_expr, else_expr } => {
                    pure(condition) && pure(then_expr) && pure(else_expr)
                }
                _ => false,
            }
        }
        let mut cur = e;
        let mut indexed = false;
        loop {
            match &cur.kind {
                ExprKind::Index { expr, index } => {
                    if !pure(index) {
                        return false;
                    }
                    indexed = true;
                    cur = expr;
                }
                ExprKind::MemberAccess(bx_member_access32) => { let expr = &bx_member_access32.expr; cur = expr },
                ExprKind::Ident(h) => {
                    return (indexed || h.path.iter().any(|s| !s.selects.is_empty()))
                        && h.path.iter().all(|s| s.selects.iter().all(pure));
                }
                ExprKind::This => return indexed,
                _ => return false,
            }
        }
    }

    /// §7.2: copy an unpacked struct member by member, `lvalue.<m> =
    /// rvalue.<m>`, through the per-member read and write paths. Used when the
    /// source is a collection element whose leaves have no flat name — an
    /// element of a class-property queue/array lives under the instance
    /// (`<h>#q[i].<m>` or the object's property map), so the name-to-name copy
    /// found nothing and the packed fallback stored zeros. Nested unpacked
    /// structs and fixed member arrays recurse to their leaves.
    pub(super) fn assign_struct_memberwise(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
    ) {
        if depth > 8 {
            return;
        }
        let index_expr = |base: &Expression, i: i64| {
            Expression::new(
                ExprKind::Index {
                    expr: Box::new(base.clone()),
                    index: Box::new(Expression::new(
                        ExprKind::Number(Box::new(NumberLiteral::Integer {
                            size: None,
                            signed: true,
                            base: NumberBase::Decimal,
                            value: i.to_string(),
                            cached_val: crate::ast::cache::LiteralCache::new(None),
                        })),
                        base.span,
                    )),
                },
                base.span,
            )
        };
        for m in &su.members {
            let nested = self.unpacked_struct_of(&m.data_type);
            for md in &m.declarators {
                let dims = self.member_dims(&m.data_type, &md.dimensions);
                let mn = md.name.name.as_str();
                let lhs_f = Self::append_member_expr(lvalue, mn);
                let rhs_f = Self::append_member_expr(rvalue, mn);
                let pairs: Vec<(Expression, Expression)> = if dims.is_empty() {
                    vec![(lhs_f, rhs_f)]
                } else {
                    match self.member_elem_indices(&dims) {
                        Some(tups) => tups
                            .iter()
                            .map(|t| {
                                (
                                    t.iter().fold(lhs_f.clone(), |e, &i| index_expr(&e, i)),
                                    t.iter().fold(rhs_f.clone(), |e, &i| index_expr(&e, i)),
                                )
                            })
                            .collect(),
                        // Dynamic member: whole-member copy.
                        None => {
                            if self.copy_struct_coll_member(&lhs_f, &rhs_f, &dims) {
                                continue;
                            }
                            let v = self.eval_expr(&rhs_f);
                            self.assign_value(&lhs_f, &v);
                            continue;
                        }
                    }
                };
                for (l, r) in pairs {
                    match &nested {
                        Some(inner) => self.assign_struct_memberwise(&l, &r, inner, depth + 1),
                        None => {
                            let v = self.eval_expr(&r);
                            self.assign_value(&l, &v);
                        }
                    }
                }
            }
        }
    }

    /// §7.2.2, §10.9.2, §13.4.1: an assignment pattern or a call assigned to
    /// a nested unpacked-struct member held by a class object
    /// (`arr[0].inner = '{a: 5, b: 6}`, `q[1].inner = mk(7)`,
    /// `one.inner = '{1, 2}`). Its leaves live in the object, so the source
    /// is evaluated once into leaf values and each leaf is stored through
    /// its own member path. A struct variable, element or property
    /// (`one.inner = p`) is copied member by member (§7.2). Returns whether
    /// the assignment was done.
    pub(super) fn assign_class_nested_struct_value(
        &mut self,
        lvalue: &Expression,
        rvalue: &Expression,
    ) -> bool {
        let (hier, leaf) = match &lvalue.kind {
            ExprKind::MemberAccess(bx_member_access33) => { let member = &bx_member_access33.member; (None, member.name.as_str()) },
            ExprKind::Ident(h) if h.path.len() >= 2 => {
                (Some(h), h.path[h.path.len() - 1].name.name.as_str())
            }
            _ => return false,
        };
        // Only a member some struct declares with an unpacked-struct type can
        // be such a target; the name set is built once.
        if self.no_class_objects()
            || !self.struct_member_name_possible(leaf)
            || !self.chain_may_name_struct_prop(lvalue)
        {
            return false;
        }
        let mut call = rvalue;
        while let ExprKind::Paren(inner) = &call.kind {
            call = inner;
        }
        // §11.4.11: a conditional is the arm its predicate selects.
        let computed = matches!(call.kind, ExprKind::Conditional { .. });
        let named = matches!(
            call.kind,
            ExprKind::Ident(_) | ExprKind::MemberAccess(_) | ExprKind::Index { .. }
        ) && Self::cond_expr_is_effect_free(call, false);
        let pattern = !matches!(call.kind, ExprKind::Call(_));
        if pattern
            && !named
            && !computed
            && !matches!(
                self.unpacked_pattern(rvalue).kind,
                ExprKind::AssignmentPattern(_)
            )
        {
            return false;
        }
        // `h.one.inner` through a handle arrives as one hierarchical name.
        let chain;
        let lvalue = match hier {
            Some(h) => {
                chain = Self::hier_select_chain(h, lvalue.span);
                &chain
            }
            None => lvalue,
        };
        let Some(su) = self.class_nested_struct_type(lvalue, 0) else {
            return false;
        };
        if named {
            self.assign_struct_memberwise(lvalue, &Self::split_member_steps(call), &su, 0);
            return true;
        }
        // §7.2.1: the leaf values below leave out queue, dynamic and
        // associative members.
        if computed || (self.struct_colls_possible() && !self.struct_coll_members(&su).is_empty()) {
            let held = self.hold_struct_value(call, &su);
            self.assign_struct_memberwise(lvalue, &held, &su, 0);
            return true;
        }
        let layout = self.struct_leaf_layout("X", &su);
        let leaves: Vec<(String, Value)> = if pattern {
            let keys: Vec<(String, u32, bool)> = layout
                .iter()
                .map(|(k, _, w, real)| (k.clone(), *w, *real))
                .collect();
            let Some(vals) = self.struct_pattern_leaf_values("X", &su, rvalue, &keys) else {
                return false;
            };
            keys.into_iter().map(|(k, ..)| k).zip(vals).collect()
        } else {
            let v = self.eval_expr(call);
            self.split_packed_struct("X", &su, &v)
        };
        for (key, v) in leaves {
            if let Some(lv) = Self::leaf_lvalue_of(lvalue, &key[1..]) {
                self.assign_value(&lv, &v);
            }
        }
        true
    }

    /// The unpacked-struct type of `e` when it is a struct MEMBER below an
    /// object's storage: a member of a collection element (`arr[0].inner`,
    /// see `struct_elem_type`) or of a struct property (`one.inner`,
    /// `dp[1].mid.inner`). `None` for the property or element itself, which
    /// the whole-structure paths own.
    pub(super) fn class_nested_struct_type(
        &mut self,
        e: &Expression,
        depth: u32,
    ) -> Option<crate::ast::types::StructUnionType> {
        let ExprKind::MemberAccess(bx_member_access34) = &e.kind else {
            return None;
        };let (base, member) = (&bx_member_access34.expr, &bx_member_access34.member);
        if depth > 8 {
            return None;
        }
        if let Some(su) = self.struct_elem_type(e) {
            return Some(su);
        }
        let parent = match self.class_prop_struct_of(base) {
            Some(su) => su,
            None => self.class_nested_struct_type(base, depth + 1)?,
        };
        let dt = parent.members.iter().find_map(|m| {
            m.declarators
                .iter()
                .any(|d| d.name.name == member.name && d.dimensions.is_empty())
                .then(|| m.data_type.clone())
        })?;
        self.unpacked_struct_of(&dt)
    }

    /// The unpacked-struct type of an element reference (`q[i]`, `o.q[i]`,
    /// `fa[i]`, `q[i].inner`) whose leaves live under a class instance rather
    /// than under the flat name. `None` for anything else, including an
    /// element whose flat leaves exist (the name-based paths own those).
    pub(super) fn struct_elem_type(
        &mut self,
        e: &Expression,
    ) -> Option<crate::ast::types::StructUnionType> {
        if self.no_class_objects()
            || !Self::is_struct_elem_ref(e)
            || !self.lvalue_root_is_unpacked_struct_prop(e, false)
        {
            return None;
        }
        // A fixed-array property: leaves in the object's property map.
        if let Some((_, _, su)) = self.class_unpacked_array_prop_of(e) {
            if self.class_unpacked_elem_is_heap_owned(e) {
                return Some(su);
            }
        }
        // A queue/dynamic/associative property: leaves at `<h>#q[i].<m>`.
        let flat = self.flat_member_name(e)?;
        let cut = flat.find('[')?;
        let storage = match &e.kind {
            ExprKind::Index { expr: idx_base, .. } => self.expr_assoc_name(idx_base),
            _ => None,
        }
        .unwrap_or_else(|| self.resolve_locator_storage(&flat[..cut]));
        // A name another class or a variable has too resolves to the store of
        // its own class already (`own_clashing_coll`); any other name that is
        // its own store is no property.
        if storage == flat[..cut]
            && Self::class_storage_owner(&storage).is_none()
            && !storage.contains("::")
        {
            return None;
        }
        let mut su = self.queue_elem_struct(&storage)?;
        // Walk any members below the element (`q[i].inner`).
        let rest = &flat[cut..];
        let mut after = rest.find(']').map(|p| &rest[p + 1..])?;
        while let Some(tail) = after.strip_prefix('.') {
            let name_end = tail.find(['.', '[']).unwrap_or(tail.len());
            let (mname, more) = tail.split_at(name_end);
            if more.starts_with('[') {
                return None;
            }
            let dt = su.members.iter().find_map(|m| {
                m.declarators
                    .iter()
                    .any(|d| d.name.name == mname && d.dimensions.is_empty())
                    .then(|| m.data_type.clone())
            })?;
            su = self.unpacked_struct_of(&dt)?;
            after = more;
        }
        after.is_empty().then_some(su)
    }

    /// `(name, type)` when `e` is a bare unpacked-struct LOCAL of the current
    /// frame. Its leaves live in the frame, but reading the bare name as a
    /// value consults the module first: an `initial`-block struct of the same
    /// name answered `return r;` with its own (x) container.
    pub(super) fn frame_struct_local(
        &self,
        e: &Expression,
    ) -> Option<(String, crate::ast::types::StructUnionType)> {
        let ExprKind::Ident(h) = &e.kind else {
            return None;
        };
        if h.path.len() != 1 || !h.path[0].selects.is_empty() {
            return None;
        }
        let name = &h.path[0].name.name;
        let frame = self.local_stack.last()?;
        if frame.contains_key(name) {
            return None;
        }
        let su = self.unpacked_struct_of(self.module.var_decl_types.get(name)?)?;
        let first = self.struct_leaf_suffixes(&su).into_iter().next()?;
        frame
            .contains_key(&format!("{}.{}", name, first))
            .then(|| (name.clone(), su))
    }

    /// `<h>#q[k].arr[i]` for the flattened member-array base `q[k].arr` when
    /// `q` is a class-property collection of unpacked structs; `None`
    /// otherwise.
    pub(super) fn class_coll_elem_leaf(&self, base: &str, i: i64) -> Option<String> {
        if self.no_class_objects() {
            return None;
        }
        let cut = base.find('[')?;
        let storage = self.resolve_locator_storage(&base[..cut]);
        if storage == base[..cut] || self.queue_elem_struct(&storage).is_none() {
            return None;
        }
        Some(format!("{}{}[{}]", storage, &base[cut..], i))
    }

    /// The packed value of an unpacked-struct element reference, assembled
    /// from its leaves read one by one (laid out like `pack_unpacked_struct`).
    /// A struct travels as a packed value across a function return.
    pub(super) fn pack_struct_elem_ref(
        &mut self,
        e: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) -> Value {
        let mut leaves = Vec::new();
        self.unpacked_struct_leaves("X", e, su, 0, &mut leaves);
        let total: u32 = leaves.iter().map(|l| l.2).sum();
        let mut out = Value::new(total.max(1));
        let mut off = 0u32;
        for (_, le, w, _) in leaves.into_iter().rev() {
            let v = self.eval_expr(&le);
            for i in 0..w {
                out.set_bit((off + i) as usize, v.get_bit(i as usize));
            }
            off += w;
        }
        out
    }

    /// §13.4.1: assemble the value of an unpacked struct returned from
    /// a class property or array element. Its members live in separate
    /// cells, so reading the container alone loses the scalar fields.
    pub(super) fn ret_struct_elem_value(&mut self, e: &Expression) -> Option<Value> {
        let e = Self::peel_parens(e);
        if !matches!(
            e.kind,
            ExprKind::Index { .. } | ExprKind::MemberAccess(_) | ExprKind::Ident(_)
        ) {
            return None;
        }
        let aggregate =
            |dt: &DataType| matches!(dt, DataType::TypeReference { .. } | DataType::Struct(_));
        let may = match self.fn_ret_frames.last()? {
            ReturnPatternType::NotPacked | ReturnPatternType::Event => false,
            ReturnPatternType::Func(dt) => aggregate(dt),
            ReturnPatternType::Method(m) => match &m.kind {
                crate::ast::decl::ClassMethodKind::Function(f) => aggregate(&f.return_type),
                _ => false,
            },
        };
        if !may {
            return None;
        }
        // §7.2, §13.4.1: an object property has per-instance leaves,
        // not a scalar container. Its collection members are staged separately.
        if !self.no_class_objects()
            && Self::receiver_prop_name(e).is_some_and(|p| self.struct_prop_name_possible(p))
            && Self::cond_expr_is_effect_free(e, false)
            && let Some((handle, prop)) = self.class_prop_receiver(e)
            && let Some(su) = self.class_prop_struct(handle, &prop)
            && Self::spreads_member_wise(&su)
            && !self.whole_class_array_prop(e, handle, &prop)
            && self.unpacked_struct_of(&self.return_frame_type()?).is_some()
        {
            return self.pack_class_unpacked(handle, &prop, &su);
        }
        if matches!(e.kind, ExprKind::Ident(_)) {
            return None;
        }
        if Self::is_struct_elem_ref(e) {
            let su = self.unpacked_struct_of(&self.return_frame_type()?)?;
            return Some(self.pack_struct_elem_ref(e, &su));
        }
        // An index that is not a plain expression (`d[$]`, `d[d.size() - 1]`,
        // `d[i++]`) is evaluated once and held, so every leaf reads the same
        // element.
        if !Self::has_index_select(e) {
            return None;
        }
        let su = self.unpacked_struct_of(&self.return_frame_type()?)?;
        let held = self.hold_elem_ref_indices(e)?;
        Self::is_struct_elem_ref(&held).then(|| self.pack_struct_elem_ref(&held, &su))
    }

    /// §13.4.1: `f = rvalue;` where `f` is the running function's return
    /// variable of an unpacked-struct type and `rvalue` is a whole struct
    /// element. Returns whether it wrote the leaves.
    pub(super) fn ret_var_struct_assign(&mut self, ret_name: &str, rvalue: &Expression) -> bool {
        // The return variable's `<name>.` marker: one lookup rejects every
        // function that does not return an unpacked struct.
        if !self.any_struct_formal_markers {
            return false;
        }
        let mut marker = std::mem::take(&mut self.marker_key_scratch);
        marker.clear();
        marker.push_str(ret_name);
        marker.push('.');
        let has = self
            .local_stack
            .last()
            .is_some_and(|l| l.contains_key(marker.as_str()));
        self.marker_key_scratch = marker;
        if !has {
            return false;
        }
        let Some(su) = self
            .return_frame_type()
            .and_then(|dt| self.unpacked_struct_of(&dt))
        else {
            return false;
        };
        let v = match &rvalue.kind {
            ExprKind::Ident(_) => self.whole_struct_ident_value(rvalue, &su),
            _ => self.ret_struct_elem_value(rvalue),
        };
        v.is_some_and(|v| self.spread_into_unpacked_struct(ret_name, &su, &v))
    }

    /// §13.4.1, §7.2: the packed value of the whole unpacked struct `e`
    /// names, a local, a formal or a static or design variable of type `su`,
    /// assembled from its leaves as `return e;` assembles it. None when `e`
    /// names no such struct.
    fn whole_struct_ident_value(
        &mut self,
        e: &Expression,
        su: &crate::ast::types::StructUnionType,
    ) -> Option<Value> {
        if let Some((name, own)) = self.frame_struct_local(e) {
            return self.pack_unpacked_struct(&name, &own);
        }
        let flat = self.flat_member_name(e)?;
        if !self.struct_storage_exists(&flat, su) {
            return None;
        }
        self.pack_unpacked_struct(&flat, su)
    }

    /// §11.4.14.1: the storage name and type of the whole unpacked struct
    /// that streaming operand `e` names (a local, a formal or a design
    /// variable). An unpacked struct streams member by member; its leaves
    /// hold the data, not a container signal.
    pub(super) fn stream_struct_operand(
        &mut self,
        e: &Expression,
    ) -> Option<(String, crate::ast::types::StructUnionType)> {
        let mut e = e;
        while let ExprKind::Paren(i) = &e.kind {
            e = i;
        }
        if !matches!(e.kind, ExprKind::Ident(_) | ExprKind::MemberAccess { .. }) {
            return None;
        }
        // A whole array or collection is not a single-struct variable: it must
        // stream element by element through `struct_stream_packed`. Treating a
        // whole `st_t sa [int]` as one `st_t` would pack its (absent) direct
        // members as zeros instead of iterating the rows.
        if let Some(flat) = self.flat_member_name(e) {
            if self.has_array_entry(&flat)
                || self.has_assoc_entry(&flat)
                || self.has_dynamic_array(&flat)
                || self.has_queue_var(&flat)
            {
                return None;
            }
        }
        if let Some(local) = self.frame_struct_local(e) {
            return Some(local);
        }
        let su = self.unpacked_struct_type_of(e)?;
        let flat = self.flat_member_name(e)?;
        self.struct_storage_exists(&flat, &su).then_some((flat, su))
    }

    /// §11.4.14.1: the bits unpacked struct `name` streams, first member
    /// leftmost, and their count.
    pub(super) fn stream_struct_bits(
        &mut self,
        name: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Value {
        let w: u32 = self.struct_leaf_layout(name, su).iter().map(|(_, _, w, _)| *w).sum();
        match self.pack_unpacked_struct(name, su) {
            Some(v) if v.width == w => v,
            Some(v) => v.resize(w),
            None => Value::zero(w),
        }
    }

    /// Whether the select chain of `e` holds an element select.
    fn has_index_select(e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Index { .. } => true,
            ExprKind::MemberAccess(bx_member_access35) => {let expr = &bx_member_access35.expr;
                Self::has_index_select(expr)
             },
            ExprKind::Paren(expr) => {
                Self::has_index_select(expr)
             }
            _ => false,
        }
    }

    /// `e` (a chain of element and member selects on a plain name) with each
    /// index replaced by the value it has now (§11.4.1: evaluated once).
    /// `None`, with nothing evaluated, for any other root.
    fn hold_elem_ref_indices(&mut self, e: &Expression) -> Option<Expression> {
        match &e.kind {
            ExprKind::Index { expr, index } => {
                let base = self.hold_elem_ref_indices(expr)?;
                let index = match index.kind {
                    ExprKind::Number(_) | ExprKind::StringLiteral(_) => (**index).clone(),
                    _ => self.capture_index_literal(index, &base),
                };
                Some(Expression::new(
                    ExprKind::Index {
                        expr: Box::new(base),
                        index: Box::new(index),
                    },
                    e.span,
                ))
            }
            ExprKind::MemberAccess(bx_member_access36) => { let (expr, member) = (&bx_member_access36.expr, &bx_member_access36.member); Some(Expression::new(
                ExprKind::MemberAccess(Box::new(MemberAccessData {
                    scoped: bx_member_access36.scoped,
                    expr: Box::new(self.hold_elem_ref_indices(expr)?),
                    member: member.clone(),
                })),
                e.span,
            )) },
            ExprKind::Paren(x) => self.hold_elem_ref_indices(x),
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => Some(e.clone()),
            _ => None,
        }
    }

    /// `class_agg_member` for an already-split `<base>.<field>`.
    pub(super) fn class_agg_member_parts(
        &mut self,
        base: &Expression,
        field: &str,
    ) -> Option<ClassAggRef> {
        if self.no_class_objects()
            || !Self::receiver_prop_name(base).is_some_and(|p| self.struct_prop_name_possible(p))
        {
            return None;
        }
        let (handle, prop) = self.class_prop_receiver(base)?;
        let su = self.class_prop_struct(handle, &prop)?;
        if Self::spreads_member_wise(&su) {
            // §18.4: unpacked struct — one cell per member, keyed
            // `<prop>.<member>` in the instance's property map.
            let w = su
                .members
                .iter()
                .find(|m| m.declarators.iter().any(|d| d.name.name == field))
                .map(|m| {
                    resolve_type_width(
                        &m.data_type,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    )
                    .max(1)
                })?;
            return Some(ClassAggRef::Unpacked {
                handle,
                key: format!("{}.{}", prop, field),
                w,
            });
        }
        let value_params = self.instance_value_params(handle);
        let layout = self.class_packed_layout(&su, &value_params);
        let total = layout.1;
        let &(_, off, w) = layout.0.iter().find(|(n, _, _)| *n == field)?;
        let member = su
            .members
            .iter()
            .find(|m| m.declarators.iter().any(|d| d.name.name == field));
        let two_state = self.class_prop_two_state(handle, &prop)
            || member.is_some_and(|m| self.mixed_member_two_state(&su, &m.data_type));
        let signed = member.is_some_and(|m| {
            super::elaborate::is_type_signed_resolved(&m.data_type, &self.module.typedef_types)
        });
        Some(ClassAggRef::Packed {
            handle,
            prop,
            off,
            w,
            total,
            two_state,
            signed,
        })
    }

    /// Read the value an aggregate class-property member aliases.
    pub(super) fn read_class_agg(&self, r: &ClassAggRef) -> Value {
        match r {
            ClassAggRef::Packed {
                handle,
                prop,
                off,
                w,
                total,
                two_state,
                signed,
            } => {
                // Read the member's bits out of the stored value: a copy of
                // the whole property for every member read cost a full
                // vector copy per element of a wide packed array.
                let absent;
                let whole = match self
                    .heap
                    .get(*handle)
                    .and_then(|o| o.as_ref())
                    .and_then(|i| i.read_prop(prop))
                {
                    Some(v) => v,
                    None => {
                        absent = Value::zero(*total);
                        &absent
                    }
                };
                let mut out = Value::zero((*w).max(1));
                for i in 0..*w {
                    out.set_bit(i as usize, whole.get_bit((off + i) as usize));
                }
                if *two_state && out.has_xz() {
                    out = out.to_two_state();
                }
                out.is_signed = *signed;
                out
            }
            ClassAggRef::Flat { handle, key, w } => self
                .get_signal_value_by_name(key)
                .or_else(|| self.class_array_heap_leaf(*handle, key))
                .unwrap_or_else(|| Value::zero(*w)),
            ClassAggRef::Unpacked { handle, key, w } => self
                .heap
                .get(*handle)
                .and_then(|o| o.as_ref())
                .and_then(|i| i.get_unslotted_prop(key))
                .cloned()
                .unwrap_or_else(|| Value::zero((*w).max(1))),
            ClassAggRef::UnpackedSlice {
                handle,
                key,
                off,
                w,
                cell_w,
            } => {
                let absent;
                let cell = match self
                    .heap
                    .get(*handle)
                    .and_then(|o| o.as_ref())
                    .and_then(|i| i.get_unslotted_prop(key))
                {
                    Some(v) => v,
                    None => {
                        absent = Value::zero((*cell_w).max(1));
                        &absent
                    }
                };
                let mut out = Value::zero((*w).max(1));
                for i in 0..*w {
                    out.set_bit(i as usize, cell.get_bit((off + i) as usize));
                }
                out
            }
        }
    }

    /// Write through an aggregate class-property member. For a PACKED aggregate
    /// this splices the member's bits into the property's raw integral value —
    /// which is what makes a union's members alias each other (§7.3.1) and a
    /// packed struct's whole/field views stay consistent (§18.4).
    /// Returns whether the stored value changed.
    pub(super) fn write_class_agg(&mut self, r: &ClassAggRef, val: &Value) -> bool {
        match r {
            ClassAggRef::Packed {
                handle,
                prop,
                off,
                w,
                total,
                two_state,
                ..
            } => {
                let fitted = val.resize_for_assign(*w);
                let val = &if *two_state && fitted.has_xz() {
                    fitted.to_two_state()
                } else {
                    fitted
                };
                // A property stored at its full width takes the member's
                // bits in place (§7.4.1): reading the whole value out,
                // setting them and storing it back copied and compared the
                // whole vector for each member written.
                if val.width >= *w
                    && let Some(Some(inst)) = self.heap.get_mut(*handle)
                    && let Some(cur) = inst.read_prop(prop).cloned()
                    && cur.width == *total
                {
                    let mut next = cur;
                    let changed = next.copy_bits_from(*off as usize, val, 0, *w as usize);
                    if changed {
                        inst.write_prop(prop, next);
                    }
                    return changed;
                }
                let mut whole = self
                    .heap
                    .get(*handle)
                    .and_then(|o| o.as_ref())
                    .and_then(|i| i.read_prop(prop))
                    .cloned()
                    .unwrap_or_else(|| Value::zero(*total));
                if whole.width != *total {
                    whole = whole.resize(*total);
                }
                self.select_store_copies += u64::from(*total > 64);
                let before = whole.clone();
                for i in 0..*w {
                    whole.set_bit((off + i) as usize, val.get_bit(i as usize));
                }
                let changed = whole != before;
                if let Some(Some(inst)) = self.heap.get_mut(*handle) {
                    inst.write_prop(prop, whole);
                }
                changed
            }
            ClassAggRef::Flat { handle, key, w } => {
                let before = self.get_signal_value_by_name(key);
                let prior = before.clone().or_else(|| self.class_array_heap_leaf(*handle, key));
                let is_sr = self.class_agg_key_shortreal(*handle, key);
                let fitted = match prior {
                    Some(p) if p.is_real => {
                        if is_sr {
                            Value::from_f64(val.to_f64() as f32 as f64)
                        } else {
                            Value::from_f64(val.to_f64())
                        }
                    }
                    Some(p) if val.is_real => Self::real_into_slot(&p, val.to_f64()),
                    Some(p) => {
                        let mut v = self.fit_member_cell(key, *w, val);
                        v.is_signed = p.is_signed;
                        v
                    }
                    None if is_sr => Value::from_f64(val.to_f64() as f32 as f64),
                    None => self.fit_member_cell(key, *w, val),
                };
                self.write_leaf_by_name(key, fitted);
                self.get_signal_value_by_name(key) != before
            }
            ClassAggRef::Unpacked { handle, key, w } => {
                if self.leaf_outside_fixed_array(*handle, key) {
                    return false;
                }
                // §6.16: a `string` member keeps a longer text whole.
                // §6.11.1, §10.7 (#1812): preserve the member cell's declared
                // signedness (and realness / shortreal f32 rounding) when
                // overwriting an existing cell.
                let is_shortreal = self.class_agg_key_shortreal(*handle, key);
                let mut nv = if is_shortreal {
                    Value::from_f64(val.to_f64() as f32 as f64)
                } else {
                    self.fit_member_cell(key, (*w).max(1), val)
                };
                if let Some(Some(inst)) = self.heap.get_mut(*handle) {
                    if let Some(prior) = inst.get_unslotted_prop(key) {
                        if prior.is_real {
                            nv = if is_shortreal {
                                Value::from_f64(val.to_f64() as f32 as f64)
                            } else {
                                Value::from_f64(val.to_f64())
                            };
                        } else if val.is_real {
                            nv = Self::real_into_slot(prior, val.to_f64());
                        } else {
                            nv.is_signed = prior.is_signed;
                        }
                    }
                    let changed = inst.get_unslotted_prop(key) != Some(&nv);
                    inst.insert_unslotted_prop(key.clone(), nv);
                    return changed;
                }
                false
            }
            ClassAggRef::UnpackedSlice {
                handle,
                key,
                off,
                w,
                cell_w,
            } => {
                if self.leaf_outside_fixed_array(*handle, key) {
                    return false;
                }
                let fitted;
                let val = if val.width != *w || val.is_fill {
                    fitted = val.resize_for_assign(*w);
                    &fitted
                } else {
                    val
                };
                // Read-modify-write the one cell: the packed-array member (or
                // the part-selected element) is a bit field of it. A cell
                // already at its width is edited in place.
                if val.width >= *w
                    && let Some(Some(inst)) = self.heap.get_mut(*handle)
                    && inst.get_unslotted_prop(key).is_some_and(|c| c.width >= *cell_w)
                    && let Some(cur) = inst.get_unslotted_prop_mut(key)
                {
                    return cur.copy_bits_from(*off as usize, val, 0, *w as usize);
                }
                let mut cell = self
                    .heap
                    .get(*handle)
                    .and_then(|o| o.as_ref())
                    .and_then(|i| i.get_unslotted_prop(key))
                    .cloned()
                    .unwrap_or_else(|| Value::zero((*cell_w).max(1)));
                if cell.width < *cell_w {
                    cell = cell.resize(*cell_w);
                }
                self.select_store_copies += u64::from(*cell_w > 64);
                let before = cell.clone();
                for i in 0..*w {
                    cell.set_bit((off + i) as usize, val.get_bit(i as usize));
                }
                let changed = cell != before;
                if let Some(Some(inst)) = self.heap.get_mut(*handle) {
                    inst.insert_unslotted_prop(key.clone(), cell);
                }
                changed
            }
        }
    }

    /// §7.4.6: whether the member cell `key` (`sa[3].f`) of object `handle`
    /// belongs to an element outside its array's declared range. Every
    /// element in range has its cells from construction on.
    fn leaf_outside_fixed_array(&self, handle: usize, key: &str) -> bool {
        key.contains('[')
            && self
                .heap
                .get(handle)
                .and_then(|o| o.as_ref())
                .is_some_and(|i| i.get_unslotted_prop(key).is_none())
            && self.outside_fixed_array(&format!("{handle}#{key}"))
    }

    /// A struct-typed element of a class collection. `elem` is a fully-indexed
    /// element (`m[5]`, `m[k1][k2][k3]`) whose base is an associative-array
    /// class member storing UNPACKED-struct elements. Resolves both the flat
    /// compound storage key (`<handle>#<prop>[K1]...[Kn]`, the same key the
    /// multidim/single-index element write uses) and the element struct type, so
    /// member-cell reads/writes (<key>.<member> signals, the established model
    /// for 1-D assoc-of-struct from the `assoc[key].field` path) can be used for
    /// any index arity. Returns `None` when the base isn't an assoc array whose
    /// element is an unpacked struct.
    pub(super) fn coll_assoc_struct_elem(
        &mut self,
        element: &Expression,
    ) -> Option<(String, crate::ast::types::StructUnionType)> {
        // A struct element can itself be a selected member of an outer
        // associative element, including a fixed array of unpacked structs.
        if let ExprKind::Index { expr: base, .. } = &element.kind
            && (matches!(base.kind, ExprKind::MemberAccess(_))
                || matches!(&base.kind, ExprKind::Ident(h)
                    if h.path.iter().any(|part| !part.selects.is_empty())))
            && Self::cond_expr_is_effect_free(element, false)
            && let Some(key) = self.class_struct_element_path(element)
            && let Some((dt, dims, used)) = self.struct_member_path_decl(&key)
            && dims.len() == used
            && let Some(su) = self.unpacked_struct_of(&dt)
        {
            return Some((key, su));
        }
        // compound key `base[K1][K2]...[Kn]` (assoc key-stringified).
        let key = self.nested_index_name(element)?;
        let scoped = key.split('[').next().unwrap_or("");
        let Some((hstr, prop)) = scoped.split_once('#') else {
            if self.is_associative_array(scoped) {
                return self.queue_elem_struct(scoped).map(|su| (key, su));
            }
            return None;
        };
        let handle: usize = hstr.parse().ok()?;
        // `class_prop_struct` deliberately refuses COLLECTION (assoc/queue)
        // properties (issue #113: their element leaves go through the
        // collection machinery). Here the element IS the collection's struct
        // value, so resolve its declared DataType directly from the
        // instance's class-chain `property_decl_types` and require it to be
        // an unpacked struct (spread member-wise).
        let su = self.collection_elem_struct(handle, prop)?;
        if !Self::spreads_member_wise(&su) {
            return None;
        }
        Some((key, su))
    }

    /// The store of an associative-array class member reached through a
    /// handle (`h.m`, `obj.m`), for a multidimensional element.
    #[cold]
    #[inline(never)]
    pub(super) fn handle_assoc_storage_name(&mut self, e: &Expression) -> Option<String> {
        let n = self.expr_assoc_name(e)?;
        self.is_associative_array(&n).then_some(n)
    }

    /// §7.10.1: evaluate an index that names `$`, the last element of the
    /// queue or dynamic array `base`.
    #[cold]
    #[inline(never)]
    pub(super) fn eval_index_of_queue(&mut self, base: &str, index: &Expression) -> Value {
        self.dollar_bound.push(self.get_queue_size(base) as i64 - 1);
        let iv = self.eval_expr(index);
        self.dollar_bound.pop();
        iv
    }

    /// §7.10.1: evaluate `index`, which selects from the collection `store`.
    /// `$` in it is that collection's last index.
    pub(super) fn eval_coll_index(&mut self, store: &str, index: &Expression) -> Value {
        if Self::expr_contains_dollar(index) && self.has_dynamic_array(store) {
            self.eval_index_of_queue(store, index)
        } else {
            self.eval_expr(index)
        }
    }

    /// §7.10.1: use the already evaluated index, so a side effect in the
    /// select runs only once even when a retired cell is still present.
    pub(super) fn missing_leaf_default(&mut self, member: &str, base_flat: &str) -> Option<Value> {
        let (base, _) = base_flat.rsplit_once('[')?;
        if !(self.has_dynamic_array(base) || self.has_queue_var(base))
            || !self.member_of_missing_elem(base_flat)
        {
            return None;
        }
        let su = self.queue_elem_struct(base)?;
        let mut defaults = Vec::new();
        self.struct_leaf_plain_defaults("", &su, 0, &mut defaults);
        defaults.into_iter().find(|(n, _)| n.strip_prefix('.') == Some(member)).map(|(_, v)| v)
    }

    /// §7.8.6 / §7.10.1: `coll[i].member` where `coll` is an associative
    /// array, queue or dynamic array of UNPACKED structs (a module or local
    /// variable, or a class member) and element `i` does not exist reads the
    /// member type's default — x for a 4-state member, 0 for a 2-state one —
    /// without creating the element. `None` when the element exists or the
    /// shape is anything else (the regular paths read it).
    #[inline(never)]
    pub(super) fn missing_struct_elem_member(
        &mut self,
        expr: &Expression,
        member: &str,
    ) -> Option<Value> {
        let ExprKind::Index { expr: base, index } = &expr.kind else {
            return None;
        };
        // Only a name some struct collection may carry gets the lookups.
        let leaf = match &base.kind {
            ExprKind::Ident(h) => h.path.last().map(|s| s.name.name.as_str()),
            ExprKind::MemberAccess(bx_member_access37) => { let member = &bx_member_access37.member; Some(member.name.as_str()) },
            _ => None,
        }?;
        // (a struct-capable property or variable name; a subroutine-local
        // collection is known by its declared type only).
        if !self.struct_prop_name_possible(leaf)
            && !self.struct_root_possible(leaf)
            && !self.module.var_decl_types.get(leaf).is_some_and(|dt| {
                matches!(self.resolve_dt_ref(dt), DataType::Struct(su) if Self::spreads_member_wise(su))
            })
        {
            return None;
        }
        let an = match self.expr_assoc_name(base) {
            Some(n) => n,
            None => {
                let ExprKind::Ident(h) = &base.kind else {
                    return None;
                };
                let n = self.resolve_hier_name(h).into_owned();
                self.instance_assoc_member(&n).unwrap_or(n)
            }
        };
        let is_assoc = self.is_associative_array(&an);
        if !is_assoc && !self.has_dynamic_array(&an) {
            return None;
        }
        let su = self.queue_elem_struct(&an)?;
        let exists = if is_assoc {
            let kv = self.eval_expr(index);
            if kv.has_xz() && !kv.is_real {
                return None;
            }
            let key = self.assoc_key_str(&an, &kv);
            let elem = Self::name_with_key(&an, &key);
            self.sig_contains_key(&elem)
                || self.signal_name_to_id.contains_key(elem.as_str())
                || self.sig_any_key_with_prefix(&Self::name_with_suffix(&elem, "."))
        } else {
            let size = self.get_queue_size(&an);
            self.dollar_bound.push(size as i64 - 1);
            let iv = self.eval_expr(index);
            self.dollar_bound.pop();
            match iv.to_i64() {
                Some(i) if !iv.has_xz() => i >= 0 && (i as u64) < size,
                _ => false,
            }
        };
        if exists {
            return None;
        }
        let mut defaults = Vec::new();
        self.struct_leaf_plain_defaults("", &su, 0, &mut defaults);
        let want = format!(".{member}");
        defaults
            .into_iter()
            .find(|(n, _)| *n == want)
            .map(|(_, v)| v)
    }

    /// §13.4.1 / §6.8: the initial leaves of a function's unpacked-struct
    /// return variable `ret_name` — each member starts at its type's default,
    /// x for a 4-state member and 0 for a 2-state one, or at its declared
    /// default (§7.2.2), as for any variable of the type.
    pub(super) fn struct_return_leaf_seeds(
        &mut self,
        ret_name: &str,
        su: &crate::ast::types::StructUnionType,
    ) -> Vec<(String, Value)> {
        let mut defaults = Vec::new();
        self.struct_leaf_plain_defaults(ret_name, su, 0, &mut defaults);
        let defaults: HashMap<String, Value> = defaults.into_iter().collect();
        let mut inits = Vec::new();
        self.struct_member_defaults(ret_name, su, 0, &mut inits);
        let mut declared: HashMap<String, Value> = HashMap::default();
        let mut typed_all: HashMap<String, Value> = HashMap::default();
        if !inits.is_empty() {
            let mut leaves = Vec::new();
            self.unpacked_struct_leaf_defaults(ret_name, su, 0, &mut leaves);
            let keys: HashSet<&str> = inits.iter().map(|(k, _, _)| k.as_str()).collect();
            for (k, v, _) in leaves {
                if keys.contains(k.as_str()) {
                    declared.insert(k, v);
                } else {
                    typed_all.insert(k, v);
                }
            }
        }
        let leaf_keys = self.unpacked_struct_leaf_keys(ret_name, su);
        // §6.8, §6.11.3, §13.4.1 (#1821): a member whose unpacked dimension
        // comes from a typedef is missed by `struct_leaf_plain_defaults`; fall
        // back to `unpacked_struct_leaf_defaults` only when a leaf is missing.
        let need_typed = typed_all.is_empty()
            && leaf_keys.iter().any(|(k, w, is_real)| {
                !*is_real
                    && !declared.contains_key(k)
                    && !defaults.get(k).is_some_and(|d| d.width == *w)
            });
        if need_typed {
            let mut leaves = Vec::new();
            self.unpacked_struct_leaf_defaults(ret_name, su, 0, &mut leaves);
            typed_all = leaves.into_iter().map(|(k, v, _)| (k, v)).collect();
        }
        leaf_keys
            .into_iter()
            .map(|(k, w, is_real)| {
                if let Some(v) = declared.remove(&k) {
                    return (k, v);
                }
                let seed = if is_real {
                    Value::from_f64(0.0)
                } else {
                    match defaults.get(&k) {
                        Some(d) if d.width == w => d.clone(),
                        _ => match typed_all.remove(&k) {
                            Some(d) if !d.is_real && d.width == w => d,
                            _ => Value::new(w),
                        },
                    }
                };
                (k, seed)
            })
            .collect()
    }

    /// Unpacked-struct TYPE of a collection property's element. Resolves the
    /// property's declared (element) DataType over the instance's inheritance
    /// chain, then reduces typedef aliases to its `Struct` if it is one.
    pub(super) fn collection_elem_struct(
        &self,
        handle: usize,
        prop: &str,
    ) -> Option<crate::ast::types::StructUnionType> {
        use crate::ast::types::DataType;
        let inst = self.heap.get(handle)?.as_ref()?;
        let mut cur = Some(inst.class_name.to_string());
        let mut seen: HashSet<String> = HashSet::default();
        while let Some(cn) = cur {
            if !seen.insert(cn.clone()) {
                break;
            }
            let cd = self.module.classes.get(&cn)?;
            if let Some(dt) = cd.property_types.get(prop).cloned() {
                if let Some(DataType::Struct(su)) = self.instance_scoped_property_type(cd, prop, inst) {
                    return Some(su);
                }
                if let DataType::Struct(su) = self.resolve_dt(&dt) {
                    return Some(su.clone());
                }
                return None;
            }
            cur = cd.extends.clone();
        }
        None
    }

    /// `element` : resolved as above for a struct element in a class collection,
    /// return the unpacked struct's member width of `field`, if any.
    pub(super) fn coll_field_width(
        &self,
        su: &crate::ast::types::StructUnionType,
        field: &str,
    ) -> Option<u32> {
        su.members
            .iter()
            .find(|m| m.declarators.iter().any(|d| d.name.name == field))
            .map(|m| {
                resolve_type_width(
                    &m.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1)
            })
    }

    /// Spread an assignment pattern across the members of a struct-typed ELEMENT
    /// of a class collection (`m[k1][k2] = '{a,b}`), plus write a presence
    /// marker at the element key so `exists()/num()/...` see the slot. Returns
    /// whether it took care of the write.
    pub(super) fn assign_coll_struct_pattern(
        &mut self,
        lvalue: &Expression,
        items: &[AssignmentPatternItem],
    ) -> bool {
        let Some((key, su)) = self.coll_assoc_struct_elem(lvalue) else {
            return false;
        };
        if items.is_empty() {
            return false;
        }
        self.assign_pattern_into_struct(&key, &su, items);
        if self.get_signal_value_by_name(&key).is_none() {
            self.set_signal_value_by_name(&key, Value::zero(1));
        }
        true
    }

    /// §7.2, §7.4.2 (#1801): decompose `base[index]` when it selects an
    /// element of a multi-dimensional (2+ unpacked dims) array member of a
    /// struct held in a class property's queue, dynamic array, or associative
    /// array (`h.q[0].m[1][0]`, `q[0].in.m[1][0]`).
    /// Returns `(elem_path, coll_base, member_steps, idx_vals, in_bounds)` or
    /// `None` if `base[index]` is not such a select or has side effects.
    #[allow(clippy::type_complexity)]
    fn decompose_class_elem_member_select(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<(String, String, Vec<String>, Vec<i64>, bool)> {
        if self.module.classes.is_empty() || !matches!(base.kind, ExprKind::Index { .. }) {
            return None;
        }
        if !Self::cond_expr_is_effect_free(index, false) {
            return None;
        }
        let mut rev_selects: Vec<&Expression> = vec![index];
        let mut cur = base;
        while let ExprKind::Index { expr, index: ix } = &cur.kind {
            if !Self::cond_expr_is_effect_free(ix, false) {
                return None;
            }
            rev_selects.push(ix);
            cur = expr;
        }
        if rev_selects.len() < 2 {
            return None;
        }
        // Peel trailing MemberAccess steps down to the collection element Index.
        let mut rev_members: Vec<String> = Vec::new();
        while let ExprKind::MemberAccess(bx_member_access38) = &cur.kind {let (expr, member) = (&bx_member_access38.expr, &bx_member_access38.member);
            rev_members.push(member.name.clone());
            cur = expr;
        }
        if rev_members.is_empty() || !matches!(cur.kind, ExprKind::Index { .. }) {
            return None;
        }
        // Ensure the collection element selects are also effect-free.
        {
            let mut ec = cur;
            while let ExprKind::Index { expr, index: ix } = &ec.kind {
                if !Self::cond_expr_is_effect_free(ix, false) {
                    return None;
                }
                ec = expr;
            }
        }
        let elem_path = self.class_struct_element_path(cur)?;
        let coll_base = elem_path.split('[').next()?.to_string();
        let is_static_fixed = coll_base.contains("::") && self.has_array_entry(&coll_base);
        if !self.has_dynamic_array(&coll_base)
            && !self.is_associative_array(&coll_base)
            && !is_static_fixed
        {
            return None;
        }
        // Check queue/dynamic-array/static-fixed-array element index bounds.
        let mut elem_in_bounds = true;
        if (self.has_dynamic_array(&coll_base) || is_static_fixed)
            && !self.is_associative_array(&coll_base)
        {
            if let Some(rest) = elem_path.strip_prefix(&coll_base)
                && let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
                && let Ok(eidx) = inner.parse::<i64>()
            {
                if self.has_dynamic_array(&coll_base) {
                    let sz = self.get_queue_size(&coll_base);
                    if eidx < 0 || (eidx as u64) >= sz {
                        elem_in_bounds = false;
                    }
                } else if let Some((lo, hi, _)) = self.array_bounds_opt(&coll_base)
                    && (eidx < lo || eidx > hi)
                {
                    elem_in_bounds = false;
                }
            }
        }
        rev_members.reverse();
        rev_selects.reverse();
        let mut idxs = Vec::with_capacity(rev_selects.len());
        for ix_e in rev_selects {
            let iv = self.eval_expr(ix_e);
            if iv.has_xz() {
                return None;
            }
            idxs.push(iv.to_i64()?);
        }
        Some((elem_path, coll_base, rev_members, idxs, elem_in_bounds))
    }

    /// §7.2, §7.4.2 (#1801): resolve the cell key `<h>#q[0].m[1][0]` for a
    /// read of a 2-D+ unpacked array member of a struct in a class collection.
    pub(super) fn class_elem_member_leaf(
        &mut self,
        base: &Expression,
        index: &Expression,
    ) -> Option<String> {
        let (elem_path, _coll_base, members, idxs, in_bounds) =
            self.decompose_class_elem_member_select(base, index)?;
        if !in_bounds {
            return None;
        }
        let mut leaf = elem_path;
        for m in &members {
            leaf.push('.');
            leaf.push_str(m);
        }
        for i in &idxs {
            leaf.push('[');
            leaf.push_str(&i.to_string());
            leaf.push(']');
        }
        Some(leaf)
    }

    /// §7.2, §7.4.2 (#1801): store `val` into a 2-D+ unpacked array member of
    /// a struct in a class collection (`h.q[0].m[1][0] = v`), checking every
    /// select against declared bounds and converting `val` to the member's
    /// declared type (creating the cell if never written before).
    pub(super) fn assign_class_elem_member_leaf(
        &mut self,
        base: &Expression,
        index: &Expression,
        val: &Value,
    ) -> Option<bool> {
        let (elem_path, coll_base, members, idxs, elem_in_bounds) =
            self.decompose_class_elem_member_select(base, index)?;
        if !elem_in_bounds {
            return Some(false);
        }
        let su = self.queue_elem_struct(&coll_base)?;
        // Walk `members` through `su` to find the leaf member's DataType and unpacked dims.
        let mut cur_su = su;
        let mut final_dt: Option<DataType> = None;
        let mut final_udims: Vec<crate::ast::types::UnpackedDimension> = Vec::new();
        for (si, mname) in members.iter().enumerate() {
            let (mdt, mdims) = cur_su.members.iter().find_map(|m| {
                m.declarators
                    .iter()
                    .find(|d| d.name.name == *mname)
                    .map(|d| (m.data_type.clone(), d.dimensions.clone()))
            })?;
            let eff_dims = self.member_dims(&mdt, &mdims).into_owned();
            if si + 1 == members.len() {
                final_dt = Some(mdt);
                final_udims = eff_dims;
            } else {
                if !eff_dims.is_empty() {
                    return None;
                }
                cur_su = self.unpacked_struct_of(&mdt)?;
            }
        }
        let member_dt = final_dt?;
        if final_udims.len() != idxs.len() {
            return None;
        }
        // Check every select against declared unpacked dimension bounds.
        for (dim, &idx) in final_udims.iter().zip(&idxs) {
            let (l, r) = self.fixed_dim_bounds(dim)?;
            if idx < l.min(r) || idx > l.max(r) {
                return Some(false);
            }
        }
        let mut leaf = elem_path.clone();
        for m in &members {
            leaf.push('.');
            leaf.push_str(m);
        }
        for i in &idxs {
            leaf.push('[');
            leaf.push_str(&i.to_string());
            leaf.push(']');
        }
        let fitted = self.fit_value_for_decl_dt(&member_dt, &leaf, val);
        let prev = self.get_signal_value_by_name(&leaf);
        let changed = prev.as_ref() != Some(&fitted);
        self.set_signal_value_by_name(&leaf, fitted);
        if self.is_associative_array(&coll_base) {
            if self.get_signal_value_by_name(&elem_path).is_none() {
                self.set_signal_value_by_name(&elem_path, Value::zero(1));
            }
            self.mark_struct_coll_owner_present(&leaf);
        }
        if changed
            && (self.has_dynamic_array(&coll_base) || self.is_associative_array(&coll_base))
        {
            self.touch_queue(&coll_base);
        }
        Some(changed)
    }

    /// Fit `val` to the declared member type `dt` (used by `#1801` and `#1802`).
    pub(super) fn fit_value_for_decl_dt(&self, dt: &DataType, leaf: &str, val: &Value) -> Value {
        let resolved = self.resolve_dt_ref(dt);
        if matches!(
            resolved,
            DataType::Simple {
                kind: crate::ast::types::SimpleType::String,
                ..
            }
        ) {
            return val.clone();
        }
        if let DataType::Real { kind, .. } = resolved {
            return if matches!(kind, crate::ast::types::RealType::ShortReal) {
                Value::from_f64(val.to_f64() as f32 as f64)
            } else if val.is_real {
                val.clone()
            } else {
                Value::from_f64(val.to_f64())
            };
        }
        let is_integral = matches!(
            resolved,
            DataType::IntegerVector { .. }
                | DataType::IntegerAtom { .. }
                | DataType::Enum(_)
                | DataType::Implicit { .. }
        ) || matches!(resolved, DataType::Struct(su) if su.packed);
        if !is_integral {
            return val.clone();
        }
        let w = super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        if w == 0 {
            return val.clone();
        }
        let mut f = if val.is_real {
            Self::real_to_int(val.to_f64(), w)
        } else if self.member_text_overflows(leaf, w, val) {
            val.clone()
        } else {
            val.resize_for_assign(w)
        };
        if f.has_xz() && super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
        {
            f = f.to_two_state();
        }
        f.is_signed = super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types);
        f
    }

    /// §6.11.1, §7.2 (#1802): element type of a class static collection stored
    /// under its bare name (not a module variable).
    fn static_coll_elem_type(&self, name: &str) -> Option<&DataType> {
        if self.module.classes.is_empty()
            || self.module.var_decl_types.contains_key(name)
            || self.signal_name_to_id.contains_key(name)
        {
            return None;
        }
        for cd in self.module.classes.values() {
            if cd.static_collections.iter().any(|(n, ..)| n == name)
                || cd.static_fixed_arrays.iter().any(|(n, ..)| n == name)
            {
                if let Some(dt) = cd.property_types.get(name) {
                    return Some(dt);
                }
            }
        }
        None
    }

    /// §8.9: whether the store `name` (`q`, `C::q`, `C#spec::q`) is a static
    /// queue, dynamic or associative array of a class.
    pub(super) fn is_static_collection_store(&self, name: &str) -> bool {
        match name.rsplit_once("::") {
            Some((owner, member)) => {
                self.member_is_static_coll(owner.split('#').next().unwrap_or(owner), member)
            }
            None => self
                .module
                .classes
                .values()
                .any(|cd| cd.static_collections.iter().any(|(n, ..)| n == name)),
        }
    }

    /// §6.11.1, §7.2 (#1802): declared `DataType` of a leaf cell inside a
    /// class-held struct collection element (`<h>#q[0].s[1]`, `C::q[2].in.m`,
    /// static queue `sq[0].s[1]`), borrowed from the AST type tables.
    pub(super) fn coll_elem_leaf_decl(&self, leaf: &str) -> Option<&DataType> {
        if self.module.classes.is_empty() {
            return None;
        }
        let split = leaf.find("].")?;
        let head = &leaf[..split];
        let tail = &leaf[split + 2..];
        let bracket = head.find('[')?;
        let coll = &head[..bracket];
        let elem_dt: &DataType = if let Some((hstr, prop)) = coll.split_once('#')
            && let Ok(h) = hstr.parse::<usize>()
        {
            let inst = self.heap.get(h)?.as_ref()?;
            let mut cur: Option<&str> = Some(inst.class_name.as_str());
            let mut found = None;
            for _ in 0..64 {
                let cn = cur?;
                let cd = self.module.classes.get(cn)?;
                if let Some(dt) = cd.property_types.get(prop) {
                    found = Some(dt);
                    break;
                }
                cur = cd.extends.as_deref();
            }
            found?
        } else if let Some((scope, prop)) = coll.rsplit_once("::") {
            // §8.25: `Cls#sig::prop` is the store of a specialization.
            let mut cur: Option<&str> = scope.split('#').next();
            let mut found = None;
            for _ in 0..64 {
                let cn = cur?;
                let cd = self.module.classes.get(cn)?;
                if let Some(dt) = cd.property_types.get(prop) {
                    found = Some(dt);
                    break;
                }
                cur = cd.extends.as_deref();
            }
            found?
        } else {
            self.static_coll_elem_type(coll)?
        };
        let mut cur_dt: &DataType = elem_dt;
        let mut parts = tail.split('.').peekable();
        while let Some(step) = parts.next() {
            let is_last = parts.peek().is_none();
            let sel_count = step.bytes().filter(|&b| b == b'[').count();
            let fname = step.split('[').next().unwrap_or(step);
            let DataType::Struct(su) = self.resolve_dt_ref(cur_dt) else {
                return None;
            };
            if !Self::spreads_member_wise(su) {
                return None;
            }
            let (mdt, decl_dims) = su.members.iter().find_map(|m| {
                m.declarators
                    .iter()
                    .find(|d| d.name.name == fname)
                    .map(|d| (&m.data_type, d.dimensions.len()))
            })?;
            let td_dims = match mdt {
                DataType::TypeReference { name, .. } => self
                    .typedef_unpacked_dims_of(&name.name.name)
                    .map(|d| d.len())
                    .unwrap_or(0),
                _ => 0,
            };
            let total_dims = decl_dims + td_dims;
            if sel_count != total_dims {
                return None;
            }
            cur_dt = mdt;
            if is_last {
                return Some(cur_dt);
            }
        }
        None
    }

    /// §6.11.1, §7.2 (#1802): fit `val` to the declared type of a class-held
    /// struct collection element leaf (`<h>#q[0].s[1]`, `sq[0].s[1]`,
    /// `<h>#q[0].in.m`). Leaves non-integral members and unrelated names alone.
    pub(super) fn fit_coll_elem_leaf(&self, leaf: &str, val: Value) -> Value {
        if val.is_real || self.module.classes.is_empty() || !leaf.contains("].") {
            return val;
        }
        let Some(dt) = self.coll_elem_leaf_decl(leaf) else {
            return val;
        };
        let resolved = self.resolve_dt_ref(dt);
        let is_integral = matches!(
            resolved,
            DataType::IntegerVector { .. }
                | DataType::IntegerAtom { .. }
                | DataType::Enum(_)
                | DataType::Implicit { .. }
        ) || matches!(resolved, DataType::Struct(su) if su.packed);
        if !is_integral {
            return val;
        }
        let w = super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        if w == 0 {
            return val;
        }
        let mut f = val.resize_for_assign(w);
        if f.has_xz() && super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
        {
            f = f.to_two_state();
        }
        f.is_signed = super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types);
        f
    }

    /// §6.8, §7.2.2 (#1804): an unwritten member of a static fixed array of
    /// unpacked structs (`box::sr[1].v`, `h.sr[1].in.v`, bare `sr[1].v`) reads
    /// its declared type default (x for 4-state, 0 for 2-state, or its
    /// declared initializer) when the element cell has not been written or
    /// initialized to a non-default value.
    #[inline(never)]
    pub(super) fn unwritten_static_elem_member(
        &mut self,
        expr: &Expression,
        member: &str,
    ) -> Option<Value> {
        if self.module.classes.is_empty() {
            return None;
        }
        let mut nested: Vec<&str> = Vec::new();
        let mut cur = expr;
        while let ExprKind::MemberAccess(bx_member_access39) = &cur.kind
        {let (inner, m) = (&bx_member_access39.expr, &bx_member_access39.member);
            nested.push(m.name.as_str());
            cur = inner;
        }
        // `Box::sr[1]`, `h.sr[1]`, `this.sr[1]`, or a bare `sr[1]` in a class
        // method.
        let (base, indices) = Self::split_row_selects(cur);
        let leaf = Self::receiver_prop_name(&base)?;
        if indices.is_empty()
            || !self.class_member_names().constant_arrays.contains(leaf)
            || !self
                .module
                .classes
                .values()
                .any(|cd| cd.static_fixed_arrays.iter().any(|(n, ..)| n == leaf))
        {
            return None;
        }
        let storage = self
            .expr_assoc_name(&base)
            .filter(|k| self.is_static_class_array(k))?;
        let dims = self.static_class_array_dims(&storage)?;
        if indices.len() != dims.len() {
            return None;
        }
        let dt = self.static_class_array_elem_type(&storage)?;
        let su = self.unpacked_struct_of(&dt)?;
        let mut elem_key = storage;
        for (index, &(l, r)) in indices.iter().zip(&dims) {
            let i = self
                .eval_expr(index)
                .to_index()
                .filter(|i| (l.min(r)..=l.max(r)).contains(i))?;
            elem_key = Self::name_with_index(&elem_key, i);
        }
        let mut suffix = String::new();
        for m in nested.iter().rev() {
            suffix.push('.');
            suffix.push_str(m);
        }
        suffix.push('.');
        suffix.push_str(member);
        let leaf_key = format!("{elem_key}{suffix}");
        if self.sig_contains_key(&leaf_key) || self.signal_name_to_id.contains_key(leaf_key.as_str())
        {
            return None;
        }
        // If the whole element cell holds non-default bits (e.g., from a
        // static initializer `static s_t a[2] = '{ ... };`), decline so the
        // regular slicing path reads those initialized bits.
        if let Some(ev) = self.sig_get(&elem_key)
            && ev.width > 1
        {
            let all_x = ev.width > 0 && (0..ev.width as usize).all(|b| ev.get_bit(b) == LogicBit::X);
            let all_zero = !ev.has_xz() && ev.is_nonzero() == Some(false);
            let elem_two_state =
                super::elaborate::is_type_two_state_resolved(&dt, &self.module.typedef_types);
            let is_initial = if elem_two_state { all_zero } else { all_x };
            if !is_initial {
                return None;
            }
        }
        let mut defaults = Vec::new();
        self.unpacked_struct_leaf_defaults("", &su, 0, &mut defaults);
        let (_, v, _) = defaults.into_iter().find(|(k, _, _)| k == &suffix)?;
        if v.width == 0 && !v.is_real {
            return None;
        }
        Some(v)
    }
}

impl Simulator {
    fn vm_struct_cell_inner(&self, idx: super::bytecode::RegId) -> Option<i64> {
        self.vm_regs[idx as usize].to_index()
    }
    pub(super) fn vm_struct_cell(
        &mut self,
        handle: usize,
        member: &super::bytecode::ClassMemberRef,
        cell: &super::bytecode::StructCell,
        write: bool,
    ) -> Option<ClassAggRef> {
        use super::bytecode::CellStorage;
        let prop = &*member.field;
        let w = match member.agg_width? {
            0 => super::string_members::STRING_CELL_WIDTH,
            width => width,
        };
        let field = &cell.member;
        let (handle, key) = match &cell.storage {
            CellStorage::Object | CellStorage::ScalarField(true) => {
                (handle, format!("{prop}.{field}"))
            }
            CellStorage::ScalarField(false) => {
                let su = self.class_prop_struct(handle, prop)?;
                return self.packed_member_select(
                    handle,
                    prop,
                    &su,
                    &[MemberSel::Member(field.clone())],
                );
            }
            CellStorage::Static(c) => (
                self.static_struct_holder(c, prop)?,
                format!("{prop}.{field}"),
            ),
            CellStorage::IndexedField => {
                let idx = self.vm_struct_cell_inner(cell.index?)?;
                if field.is_empty() {
                    let shape = self.class_prop_packed_shape(handle, prop)?;
                    return self.packed_element_at(handle, prop.to_string(), shape, idx);
                }
                let su = self.class_prop_struct(handle, prop)?;
                let mut sels: Vec<_> = field
                    .split('.')
                    .map(|s| MemberSel::Member(s.to_owned()))
                    .collect();
                sels.push(MemberSel::Index(idx));
                return if Self::spreads_member_wise(&su) {
                    self.unpacked_member_select(handle, prop, &su, &sels)
                } else {
                    self.packed_member_select(handle, prop, &su, &sels)
                };
            }
            CellStorage::FixedNd(_) => {
                let i = self.vm_struct_cell_inner(cell.index?)?;
                return Some(ClassAggRef::Flat {
                    handle,
                    key: format!("{handle}#{prop}[{i}].{field}"),
                    w,
                });
            }
            CellStorage::Fixed => {
                let i = self.vm_struct_cell_inner(cell.index?)?;
                (handle, format!("{prop}[{i}].{field}"))
            }
            CellStorage::Assoc | CellStorage::StaticCollection => {
                let base = if matches!(cell.storage, CellStorage::StaticCollection) {
                    self.instance_assoc_member(prop)?
                } else {
                    self.handle_collection_name(handle, prop)?
                };
                let index = &self.vm_regs[cell.index? as usize];
                let k = if self.is_associative_array(&base) {
                    let ak = self.assoc_key_from_val(&base, index)?;
                    let text = ak.to_canon_string();
                    if write {
                        self.assoc_mark_compound(&base, ak, format!("{base}[{text}]"));
                    }
                    text
                } else {
                    let i = index.to_index()?;
                    if i < 0 || i as u64 >= self.get_queue_size(&base) {
                        return None;
                    }
                    i.to_string()
                };
                return Some(ClassAggRef::Flat {
                    handle,
                    key: format!("{base}[{k}].{field}"),
                    w,
                });
            }
            CellStorage::Sequence | CellStorage::StaticFixed(_) => {
                let i = self.vm_struct_cell_inner(cell.index?)?;
                let base = if let CellStorage::StaticFixed(c) = &cell.storage {
                    self.static_fixed_key_in(c, prop)?
                } else {
                    let base = self.handle_collection_name(handle, prop)?;
                    if i < 0 || i as u64 >= self.get_queue_size(&base) {
                        return None;
                    }
                    base
                };
                return Some(ClassAggRef::Flat {
                    handle,
                    key: format!("{base}[{i}].{field}"),
                    w,
                });
            }
        };
        Some(ClassAggRef::Unpacked { handle, key, w })
    }
}
