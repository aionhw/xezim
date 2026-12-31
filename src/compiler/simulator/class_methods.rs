//! Simulator class methods.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

impl Simulator {
    pub(super) fn stmts_call_super_new(stmts: &[Statement]) -> bool {
        stmts.iter().any(Self::stmt_calls_super_new)
    }

    pub(super) fn stmt_calls_super_new(s: &Statement) -> bool {
        use crate::ast::stmt::StatementKind as SK;
        let expr_is_super_new = |e: &Expression| -> bool {
            let ExprKind::Call(bx_call) = &e.kind else {
                return false;
            };let func = &bx_call.func;
            match &func.kind {
                // Flattened form: `super.new` as a single dotted Ident.
                ExprKind::Ident(h) => {
                    h.path.first().is_some_and(|s| s.name.name == "super")
                        && h.path.last().is_some_and(|s| s.name.name == "new")
                }
                // Common form: `super.new(...)` parses as a MemberAccess whose
                // base is the `super` keyword and member is `new`.
                ExprKind::MemberAccess(bx_member_access) => {let (expr, member) = (&bx_member_access.expr, &bx_member_access.member);
                    member.name == "new"
                        && matches!(&expr.kind, ExprKind::Ident(h)
                            if h.path.last().is_some_and(|s| s.name.name == "super"))
                }
                _ => false,
            }
        };
        match &s.kind {
            SK::Expr(e) => expr_is_super_new(e),
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                Self::stmts_call_super_new(stmts)
            }
            SK::TimingControl { stmt, .. } => Self::stmt_calls_super_new(stmt),
            SK::If {
                then_stmt,
                else_stmt,
                ..
            } => {
                Self::stmt_calls_super_new(then_stmt)
                    || else_stmt
                        .as_ref()
                        .is_some_and(|e| Self::stmt_calls_super_new(e))
            }
            _ => false,
        }
    }

    pub(super) fn super_call_parent(&self) -> Option<String> {
        let ctx = self
            .class_context_stack
            .last()
            .cloned()
            .flatten()
            .or_else(|| {
                self.this_stack.last().copied().flatten().and_then(|h| {
                    self.heap
                        .get(h)
                        .and_then(|o| o.as_ref())
                        .map(|i| i.class_name.to_string())
                })
            })?;
        self.module
            .classes
            .get(&ctx)
            .and_then(|cd| cd.extends.clone())
    }

    /// §8.15 / §8.25: the parent LEVEL of the class executing `super.`, as
    /// `(entry to start the walk at, level to bind)`.
    ///
    /// `super_call_parent` reads the context entry's `extends`, which for a
    /// generic class whose base is its own type parameter is the DEFAULT
    /// link: `cb.vtag_super()` on `Cn#(Cn#(Leaf,2),3)` ran `Leaf::vtag`
    /// because that level's entry is the origin `Cn`, whose `extends` is
    /// `Leaf`. The parent is the level `Cn#(Leaf,2)`, reached by
    /// substituting the level's arguments into `extends`, and the frame must
    /// bind `T,N` from THAT level rather than from the receiver.
    ///
    /// None (so the entry-level lookup stands) for any class whose base does
    /// not depend on its parameters, which is every non-generic class.
    #[cold]
    #[inline(never)]
    fn super_call_parent_level(&self) -> Option<(String, (String, String))> {
        use super::class_specialization::SpecHop;
        let ctx = self.class_context_stack.last().cloned().flatten()?;
        let (base, sig) = self.current_spec.as_ref()?;
        let origin = self.class_origin(base);
        if self.class_origin(&ctx) != origin || !self.is_dep_class(origin) {
            return None;
        }
        let (b, s) = match self.spec_level_hop(origin, sig) {
            SpecHop::Level(b, s) => (b, s),
            _ => return None,
        };
        let parent_origin = self.class_origin(&b).to_string();
        let entry = self.spec_entry(&parent_origin, &s);
        Some((entry, (parent_origin, s)))
    }

    /// IEEE 1800-2017 §8.15: run `method_name` starting the resolution walk
    /// at the parent of the calling context's class and execute it
    /// NON-virtually (`exec_method_in_class_hierarchy` runs the first body
    /// found walking UP the extends chain; it never re-dispatches through
    /// the object's dynamic class).
    pub(super) fn exec_super_method_call(
        &mut self,
        handle: usize,
        method_name: &str,
        args: &[Expression],
    ) -> Value {
        // §8.25: a level of a generic class whose base is its own type
        // parameter has a parent of its own; bind the frame to it.
        if let Some((entry, spec)) = self.super_call_parent_level() {
            let prev = self.pending_super_spec.take();
            let saved_spec = self.clone_spec_pooled();
            self.pending_super_spec = Some(spec.clone());
            // A leaf body compiled with `skip_aux` never seeds a frame, so the
            // parent level has to be installed here as well; the frame
            // establishment paths that do seed consume the binding above.
            self.current_spec = Some(spec);
            let res = self.exec_method_in_class_hierarchy(handle, &entry, method_name, args);
            self.pending_super_spec = prev;
            self.restore_spec_pooled(saved_spec);
            return res;
        }
        // §8.15: bind from the parent of the class lexically containing the
        // call (see super_call_parent), then execute non-virtually.
        if let Some(pname) = self.super_call_parent() {
            return self.exec_method_in_class_hierarchy(handle, &pname, method_name, args);
        }
        Value::zero(32)
    }

    /// §8.20: the class whose definition a NON-virtual call through a handle
    /// of declared type `decl_cls` must bind to — the first class from
    /// `decl_cls` upward that defines `m` with a real body. `None` when the
    /// method is virtual anywhere in the chain (an override of a virtual
    /// method is implicitly virtual), has no body in the chain (extern /
    /// pure — other machinery owns those), is a constructor, or the chain is
    /// not fully resolvable — all of which keep runtime dispatch.
    pub(super) fn nonvirtual_target_class(&self, decl_cls: &str, m: &str) -> Option<String> {
        if m == "new" {
            return None;
        }
        let cid = self.exact_class_meta_id(decl_cls)?;
        let slot = self.intern_method_slot(m);
        // A function of the class tables alone: memoized per (class, method).
        if let Some(mslot) = slot
            && let Some(hit) = self.nonvirtual_target_cache.borrow().get(&(cid, mslot))
        {
            return hit.clone();
        }
        let v = self.nonvirtual_target_class_walk(decl_cls, m);
        if let Some(mslot) = slot {
            self.nonvirtual_target_cache
                .borrow_mut()
                .insert((cid, mslot), v.clone());
        }
        v
    }

    pub(super) fn nonvirtual_target_class_walk(&self, decl_cls: &str, m: &str) -> Option<String> {
        use crate::ast::decl::{ClassMethodKind, ClassQualifier};
        let mut target: Option<String> = None;
        let mut cur = Some(decl_cls.to_string());
        let mut guard = 0;
        while let Some(cname) = cur {
            guard += 1;
            if guard > 32 {
                return None;
            }
            let cd = self.module.classes.get(&cname)?;
            if let Some(method) = cd.methods.get(m) {
                if method.qualifiers.contains(&ClassQualifier::Virtual)
                    || method.qualifiers.contains(&ClassQualifier::Pure)
                {
                    return None; // virtual: runtime dispatch is correct
                }
                match &method.kind {
                    ClassMethodKind::Function(_) | ClassMethodKind::Task(_) => {
                        if target.is_none() {
                            target = Some(cd.name.clone());
                        }
                        // Keep walking: a virtual declaration higher up makes
                        // every override virtual.
                    }
                    _ => return None, // extern / pure prototype
                }
            }
            cur = cd
                .extends
                .clone()
                .map(|e: String| e.split('#').next().unwrap_or(e.as_str()).to_string());
        }
        target
    }

    pub(super) fn cached_class_method(
        &self,
        class_name: &str,
        method_name: &str,
    ) -> Option<Arc<crate::ast::decl::ClassMethod>> {
        // A specialization's class entry shares its origin's method bodies.
        let class_name = self.class_origin(class_name);
        if let Some(cached) = self
            .class_method_cache
            .borrow()
            .get(class_name)
            .and_then(|methods| methods.get(method_name))
        {
            return cached.clone();
        }
        let method = self
            .module
            .classes
            .get(class_name)
            .and_then(|class_def| class_def.methods.get(method_name))
            .filter(|method| {
                matches!(
                    method.kind,
                    crate::ast::decl::ClassMethodKind::Function(_)
                        | crate::ast::decl::ClassMethodKind::Task(_)
                )
            })
            .cloned()
            .map(|mut method| {
                // §8.3/§13.4: preserve the existing per-origin runtime body
                // ownership. Uncalled class declarations stay shared in the
                // elaborated model; this private copy can cache name lookups.
                let body = match &mut method.kind {
                    crate::ast::decl::ClassMethodKind::Function(fd) => &mut fd.items,
                    crate::ast::decl::ClassMethodKind::Task(td) => &mut td.items,
                    _ => unreachable!("filtered callable method"),
                };
                *body = crate::ast::cache::with_fresh_scope_caches(|| body.to_vec()).into();
                Arc::new(method)
            });
        self.class_method_cache
            .borrow_mut()
            .entry(class_name.to_string())
            .or_default()
            .insert(method_name.to_string(), method.clone());
        method
    }

    pub(super) fn class_member_names(&self) -> &ClassMemberNames {
        self.class_member_names_cell.get_or_init(|| {
            let mut statics: HashSet<String> = HashSet::default();
            let mut vif_props: HashSet<String> = HashSet::default();
            let mut methods: HashSet<String> = HashSet::default();
            let mut tasks: HashSet<String> = HashSet::default();
            let mut packed_vec_props: HashSet<String> = HashSet::default();
            let mut static_methods: HashSet<String> = HashSet::default();
            let mut params: HashSet<String> = HashSet::default();
            let mut assoc_props: HashSet<String> = HashSet::default();
            let mut shaped_props: HashSet<String> = HashSet::default();
            let mut string_props: HashSet<String> = HashSet::default();
            let mut static_or_param: HashSet<String> = HashSet::default();
            let mut constant_arrays: HashSet<String> = HashSet::default();
            let mut string_methods: HashSet<String> = HashSet::default();
            // §8.14: names a class redeclares below a base that declares
            // them too, where either declaration is a collection.
            let mut hidden_colls: HashSet<String> = HashSet::default();
            let is_coll = |cd: &super::elaborate::ElaboratedClass, p: &str| {
                cd.assoc_properties.contains_key(p)
                    || cd.queue_properties.contains_key(p)
                    || cd.array_properties.contains_key(p)
                    || cd.array_nd_properties.contains_key(p)
                    || cd.static_collections.iter().any(|(n, ..)| n == p)
                    || cd.static_fixed_arrays.iter().any(|(n, ..)| n == p)
            };
            for cd in self.module.classes.values() {
                let mut cur = cd.extends.as_deref();
                let mut guard = 0;
                while let Some(base) = cur.and_then(|c| self.module.classes.get(c)) {
                    guard += 1;
                    if guard > 64 {
                        break;
                    }
                    for p in cd.properties.keys() {
                        if base.properties.contains_key(p)
                            && (is_coll(cd, p) || is_coll(base, p))
                        {
                            hidden_colls.insert(p.clone());
                        }
                    }
                    cur = base.extends.as_deref();
                }
            }
            for cd in self.module.classes.values() {
                for (name, cm) in cd.methods.iter() {
                    if let crate::ast::decl::ClassMethodKind::Function(fd)
                    | crate::ast::decl::ClassMethodKind::Extern(fd)
                    | crate::ast::decl::ClassMethodKind::PureVirtual(fd) = &cm.kind
                    {
                        if Self::is_string_data_type(self.resolve_dt_ref(&fd.return_type)) {
                            string_methods.insert(name.clone());
                        }
                    }
                }
                string_props.extend(cd.string_properties.iter().cloned());
                // §6.16, §6.18, §8.25 (#1793): include properties declared
                // through a typedef of `string` and properties typed by a
                // class type parameter (which reach the per-object binding
                // check).
                for p in cd.property_types.keys() {
                    if self.class_prop_typedef_is_string(cd, p)
                        || self.class_prop_is_type_param(cd, p).is_some()
                    {
                        string_props.insert(p.clone());
                    }
                }
                statics.extend(cd.static_properties.iter().cloned());
                vif_props.extend(cd.virtual_iface_properties.keys().cloned());
                methods.extend(cd.methods.keys().cloned());
                tasks.extend(
                    cd.methods
                        .iter()
                        .filter(|(_, m)| {
                            matches!(m.kind, crate::ast::decl::ClassMethodKind::Task(_))
                        })
                        .map(|(n, _)| n.clone()),
                );
                for (n, dt) in cd.property_types.iter() {
                    // §7.4.1 / §6.18: an alias-typed or enum-typed property
                    // (`byte_t tx;`, `e_t [1:0] penum;`) is a packed vector
                    // too. Its dimensions live behind the typedef, so the
                    // declared-type arms alone admitted only the direct
                    // spellings and every `<obj>.<prop>[i]` write on an
                    // alias-typed property was dropped. So are an integral
                    // atom (`int i; i[31]`, §6.11) and a packed structure
                    // (§7.2.1).
                    let vector_like = match dt {
                        DataType::IntegerVector { dimensions, .. }
                        | DataType::Implicit { dimensions, .. } => !dimensions.is_empty(),
                        // An unpacked collection of them indexes its unpacked
                        // dimension first (§7.4.2): not this select, and
                        // admitting it would evaluate the receiver twice.
                        DataType::TypeReference { .. }
                        | DataType::Enum(_)
                        | DataType::IntegerAtom { .. }
                        | DataType::Struct(_)
                            if !cd.array_properties.contains_key(n)
                                && !cd.array_nd_properties.contains_key(n)
                                && !cd.queue_properties.contains_key(n)
                                && !cd.assoc_properties.contains_key(n) =>
                        {
                            Self::decl_is_packed_vector(
                                dt,
                                Some(cd.as_ref()),
                                &self.module.typedef_types,
                            )
                        }
                        _ => false,
                    };
                    if vector_like {
                        packed_vec_props.insert(n.clone());
                    }
                }
                constant_arrays.extend(cd.array_properties.keys().filter(|name| {
                    cd.param_order.contains(*name)
                        || (cd.properties.get(*name).is_some_and(|s| s.is_const)
                            && !cd.property_order.contains(*name))
                }).cloned());
                constant_arrays.extend(
                    cd.param_order
                        .iter()
                        .filter(|name| self.class_param_typedef_unpacked_bounds(cd, name).is_some())
                        .cloned(),
                );
                constant_arrays.extend(cd.static_fixed_arrays.iter().map(|(name, ..)| name.clone()));
                static_methods.extend(cd.static_methods.iter().cloned());
                params.extend(cd.type_param_names.iter().cloned());
                params.extend(cd.param_order.iter().cloned());
                assoc_props.extend(cd.assoc_properties.keys().cloned());
                shaped_props.extend(
                    (cd.prop_coll_shapes.iter())
                        .filter(|(_, shape)| shape.dims.len() >= 2)
                        .map(|(n, _)| n.clone()),
                );
                static_or_param.extend(cd.static_properties.iter().cloned());
                static_or_param.extend(cd.param_defaults.iter().map(|(n, _)| n.clone()));
                static_or_param.extend(cd.array_properties.keys().filter(|name| {
                    cd.properties.get(*name).is_some_and(|s| s.is_const)
                        && !cd.property_order.contains(*name)
                }).cloned());
            }
            let mut subroutine_suffixes: HashSet<String> = HashSet::default();
            for k in self.module.functions.keys().chain(self.module.tasks.keys()) {
                subroutine_suffixes.insert(k.clone());
                for (i, b) in k.bytes().enumerate() {
                    if b == b'.' {
                        subroutine_suffixes.insert(k[i + 1..].to_string());
                    }
                }
            }
            // Every target `typedef_alias_frag` can spell must pass this
            // gate — including `logic [7:0]` vectors and signed atoms
            // (`int unsigned`): leaving them out kept same-named
            // class-local typedefs of those types keyed by the bare
            // leaf, and let an unrelated class's `typedef int T;` open
            // the gate for them by leaf alone.
            let alias_target = |dt: &DataType| match dt {
                DataType::Interface { .. }
                | DataType::IntegerAtom { .. }
                | DataType::IntegerVector { .. }
                | DataType::Real { .. }
                | DataType::Simple { .. } => true,
                DataType::TypeReference {
                    dimensions,
                    type_args,
                    ..
                } => dimensions.is_empty() && type_args.is_empty(),
                _ => false,
            };
            // §6.18, §8.23: a typedef name several classes declare is
            // keyed class-qualified (`A::T`); the bare leaf is how a method
            // of the declaring class writes it (`box#(T)`), so the leaf
            // must pass this gate too. Resolution itself stays
            // context-aware (`lookup_typedef_target`): with no enclosing
            // class declaring the leaf, the lookup misses and the fragment
            // keeps its verbatim keying.
            let mut alias_typedefs: HashSet<String> = HashSet::default();
            let mut add_alias = |n: &String| {
                alias_typedefs.insert(n.clone());
                if let Some((_, leaf)) = n.rsplit_once("::") {
                    alias_typedefs.insert(leaf.to_string());
                }
            };
            for (n, dt) in self.module.typedef_types.iter() {
                if alias_target(dt) {
                    add_alias(n);
                }
            }
            for cd in self.module.classes.values() {
                for (n, dt) in cd.typedef_targets.iter() {
                    if alias_target(dt) {
                        add_alias(n);
                    }
                }
            }
            // Typedefs (module or class scope) aliasing a CLASS-SCOPED type
            // (`typedef R::elem_t et_t;`) — see `scoped_typedef_concrete`.
            let scoped_target = |dt: &DataType| {
                matches!(dt, DataType::TypeReference { name, .. } if name.has_scope())
            };
            // Same leaf insertion as `alias_typedefs` above: a
            // same-named class-local scoped typedef is keyed `A::et_t`,
            // but `scoped_typedef_concrete` gates on the bare leaf a
            // method writes, so the leaf must be present too (the
            // lookup itself stays class-context-aware).
            let mut scoped_typedefs: HashSet<String> = HashSet::default();
            let mut add_scoped = |n: &String| {
                scoped_typedefs.insert(n.clone());
                if let Some((_, leaf)) = n.rsplit_once("::") {
                    scoped_typedefs.insert(leaf.to_string());
                }
            };
            for (n, dt) in self.module.typedef_types.iter() {
                if scoped_target(dt) {
                    add_scoped(n);
                }
            }
            for cd in self.module.classes.values() {
                for (n, dt) in cd.typedef_targets.iter() {
                    if scoped_target(dt) {
                        add_scoped(n);
                    }
                }
            }
            // Class typedefs of a virtual interface (`typedef virtual bus_if
            // vif_t;`), by leaf: the names `class_scope_typedef_target`
            // looks up through a class scope. A leaf several classes declare
            // is keyed `<class>::<leaf>`.
            let mut vif_typedef_leaves: HashSet<String> = HashSet::default();
            for cd in self.module.classes.values() {
                vif_typedef_leaves.extend(
                    cd.typedef_targets
                        .iter()
                        .filter(|(_, dt)| {
                            matches!(
                                Self::resolve_type_ref_borrowed(dt, &self.module.typedef_types),
                                DataType::Interface { .. }
                            )
                        })
                        .map(|(n, _)| n.rsplit("::").next().unwrap_or(n).to_string()),
                );
            }
            // Names that can prefix `name::member` without being a class
            // key: class parameters and typedef names (module or class
            // scope) — see `class_scope_member_value`.
            let mut scope_prefixes: HashSet<String> = params.clone();
            scope_prefixes.extend(self.module.typedef_types.keys().cloned());
            for cd in self.module.classes.values() {
                scope_prefixes.extend(cd.typedef_targets.keys().cloned());
            }
            let mut ident_slow: HashSet<String> = HashSet::default();
            ident_slow.extend(statics.iter().cloned());
            ident_slow.extend(vif_props.iter().cloned());
            ident_slow.extend(self.struct_capable_names().iter().cloned());
            for (cn, cd) in self.module.classes.iter() {
                for (p, dt) in cd.property_types.iter() {
                    if self.class_dt_is_event(cn, dt) || self.event_param_prop(cn, p, dt) {
                        ident_slow.insert(p.clone());
                    }
                }
            }
            let mut param_first = [false; 256];
            for n in &params {
                if let Some(&b) = n.as_bytes().first() {
                    param_first[b as usize] = true;
                }
            }
            let mut static_first = [false; 256];
            for n in &statics {
                if let Some(&b) = n.as_bytes().first() { static_first[b as usize] = true; }
            }
            let mut vif_first = [false; 256];
            for n in &vif_props {
                if let Some(&b) = n.as_bytes().first() {
                    vif_first[b as usize] = true;
                }
            }
            // §7.2, §12.7.3 (#1814, #1815, #1816): collect every member name
            // declared in any unpacked struct type across typedefs, variables,
            // and class properties/typedefs (nested structs up to depth 8).
            fn collect_struct_member_names(
                dt: &DataType,
                typedefs: &HashMap<String, DataType>,
                out: &mut HashSet<String>,
                depth: u32,
            ) {
                if depth > 8 {
                    return;
                }
                let mut cur = dt;
                for _ in 0..16 {
                    let DataType::TypeReference { name, .. } = cur else {
                        break;
                    };
                    if let Some(target) = typedefs.get(&name.name.name) {
                        cur = target;
                    } else {
                        return;
                    }
                }
                if let DataType::Struct(su) = cur {
                    if !su.packed && su.kind == crate::ast::types::StructUnionKind::Struct {
                        for m in &su.members {
                            for d in &m.declarators {
                                out.insert(d.name.name.clone());
                            }
                            collect_struct_member_names(&m.data_type, typedefs, out, depth + 1);
                        }
                    }
                }
            }
            let mut struct_members: HashSet<String> = HashSet::default();
            for dt in self.module.typedef_types.values() {
                collect_struct_member_names(dt, &self.module.typedef_types, &mut struct_members, 0);
            }
            for dt in self.module.var_decl_types.values() {
                collect_struct_member_names(dt, &self.module.typedef_types, &mut struct_members, 0);
            }
            for cd in self.module.classes.values() {
                for dt in cd.property_types.values() {
                    collect_struct_member_names(dt, &self.module.typedef_types, &mut struct_members, 0);
                }
                for dt in cd.typedef_targets.values() {
                    collect_struct_member_names(dt, &self.module.typedef_types, &mut struct_members, 0);
                }
            }
            ClassMemberNames {
                ident_slow,
                ident_slow_first: std::cell::OnceCell::new(),
                statics,
                static_first,
                vif_props,
                vif_first,
                methods,
                tasks,
                packed_vec_props,
                string_methods,
                static_methods,
                subroutine_suffixes,
                alias_typedefs,
                scoped_typedefs,
                vif_typedef_leaves,
                scope_prefixes,
                param_first,
                params,
                assoc_props,
                shaped_props,
                string_props,
                struct_members,
                static_or_param,
                constant_arrays,
                hidden_colls,
            }
        })
    }

    /// The instantiation template of the class chain `chain` (leaf first).
    pub(super) fn inst_template(
        &self,
        chain: &[Arc<crate::compiler::elaborate::ElaboratedClass>],
    ) -> std::rc::Rc<InstTemplate> {
        let leaf = chain[0].name.as_str();
        if let Some(t) = self.inst_templates.borrow().get(leaf) {
            if t.chain.len() == chain.len()
                && t.chain.iter().zip(chain).all(|(a, b)| Arc::ptr_eq(a, b))
            {
                return t.clone();
            }
        }
        let mut leaf_declarer: HashMap<&str, &str> = HashMap::default();
        for cdef in chain {
            // leaf-first: the first declarer seen is the leaf-most.
            for p in cdef.properties.keys().filter(|p| !p.contains("::")) {
                leaf_declarer
                    .entry(p.as_str())
                    .or_insert(cdef.name.as_str());
            }
        }
        let has_value_params = chain.iter().any(|c| !c.param_defaults.is_empty());
        let mut base_props: HashMap<String, Value> = HashMap::default();
        let mut shadowed_props: Vec<String> = Vec::new();
        // Parameter defaults are evaluated in a frame of the declaring
        // class's parameter names (§8.25). Any collision between a value
        // parameter and an instance property anywhere on the chain (derived
        // property hiding a base parameter, or derived parameter hiding an
        // inherited instance property) uses the unslotted `properties` map so
        // root-to-leaf seeding and runtime writes stay coherent.
        let interleaved_seeds = has_value_params
            && chain.iter().any(|cdef| {
                cdef.param_defaults.iter().any(|(name, _)| {
                    chain.iter().any(|other| {
                        other.properties.contains_key(name)
                            && !other.static_properties.contains(name)
                            && !other.assoc_properties.contains_key(name)
                    })
                })
            });
        let mut property_seed_keys = interleaved_seeds.then(|| vec![Vec::new(); chain.len()]);
        for (ci, cdef) in chain.iter().enumerate().rev() {
            for (prop_name, prop_sig) in cdef.properties.iter() {
                // The entry of a hidden collection (`alias_hidden_collections`).
                if prop_name.contains("::") {
                    continue;
                }
                let redeclared = leaf_declarer
                    .get(prop_name.as_str())
                    .is_some_and(|l| *l != cdef.name.as_str());
                if cdef.static_properties.contains(prop_name)
                    || cdef.assoc_properties.contains_key(prop_name)
                {
                    // §8.14: a static or an associative array a derived class
                    // redeclares is still what the base class's code and base
                    // handles name.
                    if redeclared && !shadowed_props.contains(prop_name) {
                        shadowed_props.push(prop_name.clone());
                    }
                    continue;
                }
                let key = if redeclared {
                    if !shadowed_props.contains(prop_name) {
                        shadowed_props.push(prop_name.clone());
                    }
                    format!("{}::{}", cdef.name, prop_name)
                } else {
                    prop_name.clone()
                };
                let prop_seeds_x = self.prop_seeds_x(cdef, prop_name);
                let v = if cdef.property_inits.contains_key(prop_name) && !prop_seeds_x {
                    // §8.7: an EXPLICIT-default property is not yet
                    // initialized when its own class's `new` begins — only
                    // the base classes' initializers have run, and this
                    // class's run AFTER its `super.new` returns (LRM §8.7
                    // example: `D::new`'s `super.new(d3)` reads `d3`
                    // uninitialized, so `c3` holds undefined, not the
                    // folded `6`). Seed it with the un-initialized default
                    // (0 / 0.0) here; `initialize_pending_class_properties`
                    // applies the real default at the correct point. Always
                    // re-apply by the pending path, so an early read of the
                    // value (a `super.new` argument) sees the default too.
                    if prop_sig.is_real {
                        Value::from_f64(0.0)
                    } else {
                        let mut z = Value::zero(prop_sig.width.max(1));
                        z.is_signed = prop_sig.is_signed;
                        z
                    }
                } else if self.prop_seeds_x(cdef, prop_name) {
                    let mut x = Value::new(prop_sig.width.max(1));
                    x.is_signed = prop_sig.is_signed;
                    x
                } else {
                    prop_sig.value.to_value()
                };
                if let Some(keys) = &mut property_seed_keys {
                    keys[ci].push(key.clone());
                }
                base_props.insert(key, v);
            }
        }
        let mut coll_candidates = Vec::new();
        for (ci, cdef) in chain.iter().enumerate() {
            for (prop, sig) in cdef.properties.iter() {
                if cdef.queue_properties.contains_key(prop)
                    || cdef.assoc_properties.contains_key(prop)
                    || cdef.array_properties.contains_key(prop)
                    || cdef.array_nd_properties.contains_key(prop)
                    || cdef.static_collections.iter().any(|(n, ..)| n == prop)
                    // `prop_bound_collection` answers false without one.
                    || sig.type_name.is_none()
                {
                    continue;
                }
                coll_candidates.push((ci, prop.clone()));
            }
        }
        let mut struct_defaults = Vec::new();
        for cdef in chain.iter().rev() {
            for (prop, dt) in cdef.property_types.iter() {
                if cdef.static_properties.contains(prop)
                    || cdef.property_inits.contains_key(prop)
                    || !cdef.properties.contains_key(prop)
                    || cdef.array_properties.contains_key(prop)
                    || cdef.queue_properties.contains_key(prop)
                    || cdef.assoc_properties.contains_key(prop)
                {
                    continue;
                }
                // Typedef chain by reference first: almost every property
                // is not a struct, and this runs once per class chain.
                if let DataType::Struct(su) = self.typedef_chain_end(dt) {
                    if !su.packed {
                        self.struct_member_defaults(prop, su, 0, &mut struct_defaults);
                    }
                }
            }
        }
        // §6.8 / §7.2: every member cell of an unpacked-struct property starts
        // at its type's default; an absent cell read back 0.
        let mut struct_cells = Vec::new();
        for cdef in chain.iter().rev() {
            for (prop, dt) in cdef.property_types.iter() {
                if cdef.static_properties.contains(prop)
                    || cdef.property_inits.contains_key(prop)
                    || !cdef.properties.contains_key(prop)
                    || cdef.array_properties.contains_key(prop)
                    || cdef.array_nd_properties.contains_key(prop)
                    || cdef.array_of_coll_properties.contains_key(prop)
                    || cdef.queue_properties.contains_key(prop)
                    || cdef.assoc_properties.contains_key(prop)
                    || leaf_declarer
                        .get(prop.as_str())
                        .is_some_and(|l| *l != cdef.name.as_str())
                {
                    continue;
                }
                let dt = self.class_prop_elem_type(cdef, prop).unwrap_or(dt);
                if let DataType::Struct(su) = self.typedef_chain_end(dt) {
                    self.struct_leaf_plain_defaults(prop, su, 0, &mut struct_cells);
                }
            }
        }
        let layout = std::rc::Rc::new(self.class_layout(chain, &base_props));
        // Invariant: the slot layout is built from the same keys/values that
        // seed `base_props`, so they must agree in count (every instance
        // property gets a slot). Active under debug (the full test suite);
        // a mismatch means the layout and `base_props` drifted.
        debug_assert_eq!(
            layout.keys.len(),
            base_props.len(),
            "ClassLayout out of sync with base_props"
        );
        let base_props = property_seed_keys.is_some().then_some(base_props);
        let t = std::rc::Rc::new(InstTemplate {
            root_without_initializers: chain.len() == 1
                && chain[0].extends.is_none()
                && chain[0].property_inits.is_empty(),
            has_constructor: chain[0].methods.contains_key("new"),
            scan_prop_widths: has_value_params
                || chain.iter().any(|c| !c.typedef_targets.is_empty())
                || chain.iter().any(|c| !c.type_param_names.is_empty()),
            chain: chain.to_vec(),
            base_props,
            property_seed_keys,
            shadowed_props,
            has_value_params,
            coll_candidates,
            struct_defaults,
            struct_cells,
            layout,
        });
        self.inst_templates
            .borrow_mut()
            .insert(leaf.to_string(), t.clone());
        t
    }

    /// Build the deterministic slot layout of the chain's instance properties. The legacy `base_props` seed map is
    /// populated by iterating `cdef.properties` (a `HashMap`, so randomized
    /// per process); slot indices MUST NOT inherit that ordering, or a
    /// checkpoint saved in one process would re-map slots in another. So the
    /// layout enumerates the chain ROOT-first and each class's properties in
    /// DECLARATION order (`property_order`, then any unlisted names in sorted
    /// order — the same deterministic convention as
    /// `property_initialization`), resolves shadowing to the exact runtime
    /// key `base_props` uses, and emits only keys the seed map actually
    /// holds. `defaults` mirrors the seed values so a slot-indexed store can
    /// replay them.
    fn class_layout(
        &self,
        chain: &[Arc<crate::compiler::elaborate::ElaboratedClass>],
        base_props: &HashMap<String, Value>,
    ) -> ClassLayout {
        let mut leaf_declarer: HashMap<&str, &str> = HashMap::default();
        for cdef in chain {
            for p in cdef.properties.keys() {
                leaf_declarer.entry(p.as_str()).or_insert(cdef.name.as_str());
            }
        }
        let mut keys: Vec<String> = Vec::new();
        let mut defaults: Vec<Value> = Vec::new();
        let mut write_keys: Vec<NameKey> = Vec::new();
        let mut fits: Vec<SlotFit> = Vec::new();
        let mut handle_slots: Vec<u16> = Vec::new();
        let mut type_param_slots: Vec<u16> = Vec::new();
        for cdef in chain.iter().rev() {
            // Deterministic iteration order: declaration order first, then any
            // remaining declared property names sorted by name.
            let mut ordered: Vec<&str> = cdef.property_order.iter().map(String::as_str).collect();
            for name in cdef.properties.keys() {
                if !name.contains("::") && !cdef.property_order.iter().any(|p| p == name) {
                    ordered.push(name.as_str());
                }
            }
            ordered.sort_unstable();
            ordered.dedup();
            for prop_name in ordered {
                // Skip the property kinds the seed map omits (static and
                // associative-array instance members get no scalar field slot).
                if cdef.static_properties.contains(prop_name)
                    || cdef.assoc_properties.contains_key(prop_name)
                {
                    continue;
                }
                let redeclared = leaf_declarer
                    .get(prop_name)
                    .is_some_and(|l| *l != cdef.name.as_str());
                let key = if redeclared {
                    format!("{}::{prop_name}", cdef.name)
                } else {
                    prop_name.to_string()
                };
                if let Some(v) = base_props.get(&key) {
                    if !keys.contains(&key) {
                        let fit = match self.class_prop_width_fixed(&cdef.name, prop_name) {
                            Some(opt_w) => {
                                let dt_opt = cdef.property_types.get(prop_name).map(|dt| match dt {
                                    DataType::TypeReference { name, .. } => {
                                        cdef.typedef_targets.get(&name.name.name).unwrap_or(dt)
                                    }
                                    _ => dt,
                                });
                                let type_param_dependent = dt_opt.is_some_and(|dt| {
                                    self.bind_type_params_in(dt, &|name| {
                                        chain
                                            .iter()
                                            .any(|c| c.type_param_names.iter().any(|t| t == name))
                                            .then(String::new)
                                    })
                                    .is_some()
                                });
                                if type_param_dependent {
                                    SlotFit::Dynamic
                                } else {
                                    let is_two_state = dt_opt.is_some_and(|dt| {
                                        super::elaborate::is_type_two_state_resolved(
                                            dt,
                                            &self.module.typedef_types,
                                        )
                                    });
                                    SlotFit::Fixed {
                                        width: opt_w.unwrap_or(0),
                                        is_signed: cdef
                                            .properties
                                            .get(prop_name)
                                            .is_some_and(|s| s.is_signed),
                                        is_two_state,
                                    }
                                }
                            }
                            None => SlotFit::Dynamic,
                        };
                        keys.push(key);
                        let slot = (keys.len() - 1) as u16;
                        match cdef.property_types.get(prop_name) {
                            Some(DataType::TypeReference { name, .. }) => {
                                if !name.has_scope()
                                    && cdef.type_param_names.contains(&name.name.name)
                                {
                                    type_param_slots.push(slot);
                                } else {
                                    handle_slots.push(slot);
                                }
                            }
                            Some(
                                DataType::IntegerAtom { .. }
                                | DataType::IntegerVector { .. }
                                | DataType::Real { .. }
                                | DataType::Enum(_)
                                | DataType::Implicit { .. }
                                | DataType::Simple {
                                    kind: crate::ast::types::SimpleType::String,
                                    ..
                                },
                            ) => {}
                            _ => handle_slots.push(slot),
                        }
                        defaults.push(v.clone());
                        // Condition-waiter write gate from the UNQUALIFIED
                        // property name so a slot write wakes the same waiters
                        // `wait(prop)` compiled against the bare name does
                        // (shadowed `Base::v` must wake `wait(v)`).
                        write_keys.push(name_key(
                            prop_name.rsplit("::").next().unwrap_or(prop_name),
                        ));
                        fits.push(fit);
                    }
                }
            }
        }
        // Populate per-object collection slots (leaf-first with `hidden_collections`,
        // matching `allocate_class_instance` so derived properties hide base ones).
        let mut coll_slots: Vec<CollSlotDef> = Vec::new();
        let mut hidden_collections: HashSet<&str> = HashSet::default();
        for cdef in chain {
            let mut assoc_names: Vec<(&String, bool)> = cdef
                .assoc_properties
                .iter()
                .filter(|(p, _)| {
                    Self::coll_decl_live(&cdef.name, p, &hidden_collections)
                        && !p
                            .as_bytes()
                            .iter()
                            .any(|&b| b == b'[' || b == b'.')
                        && !Self::is_assoc_of_assoc_prop(cdef, p)
                })
                .map(|(p, &is_str)| (p, is_str))
                .collect();
            assoc_names.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (prop, is_string_key) in assoc_names {
                coll_slots.push(CollSlotDef {
                    name: prop.clone(),
                    kind: CollSlotKind::Assoc { is_string_key },
                });
            }
            // Plain 1-D queues and dynamic arrays with static element width & bound.
            let mut seq_props: Vec<(&String, u32, Option<u32>)> = cdef
                .queue_properties
                .iter()
                .filter(|(p, _)| {
                    Self::coll_decl_live(&cdef.name, p, &hidden_collections)
                        && !cdef.assoc_properties.contains_key(*p)
                        && !p
                            .as_bytes()
                            .iter()
                            .any(|&b| b == b'[' || b == b'.')
                        && !cdef.dynamic_tail_properties.contains_key(*p)
                        && !cdef.dynamic_assoc_properties.contains_key(*p)
                        && !cdef.queue_property_bounds.contains_key(*p)
                        && !cdef
                            .prop_coll_shapes
                            .get(*p)
                            .is_some_and(|sh| sh.dims.len() > 1)
                })
                .map(|(p, &(w, max))| (p, w, max))
                .collect();
            seq_props.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (prop, width, max) in seq_props {
                if let Some((elem_width, is_signed)) =
                    self.slottable_1d_seq_meta(cdef, chain, prop, width)
                {
                    let kind = if cdef.queue_property_names.contains(prop) {
                        CollSlotKind::Queue {
                            elem_width,
                            max_size: max.map(|m| m as usize),
                            is_signed,
                        }
                    } else {
                        CollSlotKind::DynArray {
                            elem_width,
                            is_signed,
                        }
                    };
                    coll_slots.push(CollSlotDef {
                        name: prop.clone(),
                        kind,
                    });
                }
            }
            // Plain 1-D fixed-size unpacked arrays with static ascending bounds,
            // static element width, and non-struct elements.
            let mut fixed_props: Vec<(&String, i64, i64, u32)> = cdef
                .array_properties
                .iter()
                .filter(|(p, (lo, hi, _))| {
                    let (lo, hi) = (*lo, *hi);
                    Self::coll_decl_live(&cdef.name, p, &hidden_collections)
                        && !cdef.assoc_properties.contains_key(*p)
                        && !cdef.queue_properties.contains_key(*p)
                        && !p
                            .as_bytes()
                            .iter()
                            .any(|&b| b == b'[' || b == b'.')
                        && !cdef.param_sized_props.contains_key(*p)
                        && !cdef.array_prop_decl_dims.contains_key(*p)
                        && !cdef
                            .prop_coll_shapes
                            .get(*p)
                            .is_some_and(|sh| sh.dims.len() > 1)
                        && lo <= hi
                        && (hi - lo + 1) <= 65536
                })
                .map(|(p, &(lo, hi, w))| (p, lo, hi, w))
                .collect();
            fixed_props.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (prop, lo, hi, width) in fixed_props {
                if let Some((elem_width, is_signed)) =
                    self.slottable_1d_seq_meta(cdef, chain, prop, width)
                {
                    let (mut fill, elem_su) = self.class_array_elem_fill(cdef, prop, elem_width);
                    if elem_su.is_none() {
                        if is_signed && !fill.is_real {
                            fill.is_signed = true;
                        }
                        coll_slots.push(CollSlotDef {
                            name: prop.clone(),
                            kind: CollSlotKind::Fixed1D {
                                lo,
                                hi,
                                elem_width,
                                fill,
                            },
                        });
                    }
                }
            }
            if chain.len() > 1 {
                hidden_collections.extend(cdef.properties.keys().map(String::as_str));
            }
        }
        let id = self.next_class_id.get();
        self.next_class_id.set(id.wrapping_add(1));
        // Each slot's gate key is its unqualified member name's, as in
        // `write_keys`: a `wait(q.size())` is gated on the bare name, also
        // when the slot is a hidden collection's (`Base::q`).
        let coll_write_keys = coll_slots
            .iter()
            .map(|d| name_key(d.name.rsplit("::").next().unwrap_or(&d.name)))
            .collect();
        let has_type_param_props =
            !type_param_slots.is_empty() || chain.iter().any(|cd| !cd.type_param_names.is_empty());
        ClassLayout {
            class_id: ClassId(id),
            class_name: ClassName::new(&chain[0].name),
            keys,
            defaults,
            write_keys,
            fits,
            handle_slots: handle_slots.into_boxed_slice(),
            type_param_slots: type_param_slots.into_boxed_slice(),
            has_type_param_props,
            coll_slots,
            coll_write_keys,
            meta_id: std::cell::Cell::new(0),
            slot_index: std::cell::OnceCell::new(),
            coll_slot_index: std::cell::OnceCell::new(),
        }
    }

    /// True when `prop` on `cdef` is a bare (path-free) associative-array
    /// property whose element is recursively associative (Category C: every
    /// declared dimension is `Dim::Assoc`, with `dims.len() >= 2`).
    pub(super) fn is_assoc_of_assoc_prop(
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
    ) -> bool {
        !prop.bytes().any(|b| matches!(b, b'[' | b'.'))
            && cdef.assoc_properties.contains_key(prop)
            && cdef.prop_coll_shapes.get(prop).is_some_and(|sh| {
                sh.dims.len() >= 2
                    && sh
                        .dims
                        .iter()
                        .all(|d| matches!(d, crate::compiler::elaborate::Dim::Assoc(_)))
            })
    }

    /// Return `Some((elem_width, is_signed))` when queue/dynamic-array property
    /// `prop` on `cdef` is a plain 1-D scalar/handle/string sequence whose width
    /// does not depend on per-instance parameters and whose element type is not
    /// an unpacked struct/union or typedef with unpacked dimensions.
    fn slottable_1d_seq_meta(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        chain: &[Arc<crate::compiler::elaborate::ElaboratedClass>],
        prop: &str,
        default_width: u32,
    ) -> Option<(u32, bool)> {
        let has_type_params = chain.iter().any(|c| !c.type_param_names.is_empty());
        let is_type_param = |tn: &str| {
            chain
                .iter()
                .any(|c| c.type_param_names.iter().any(|t| t == tn))
        };
        if has_type_params
            && cdef
                .properties
                .get(prop)
                .and_then(|s| s.type_name.as_deref())
                .is_some_and(|tn| is_type_param(tn.as_str()))
        {
            return None;
        }
        if has_type_params && !cdef.property_types.contains_key(prop) {
            return None;
        }
        let mut elem_width = default_width;
        if let Some(raw_dt) = cdef.property_types.get(prop) {
            let mentions_tp = |dt: &DataType| {
                if let DataType::TypeReference { name, .. } = dt
                    && is_type_param(name.name.name.as_str())
                {
                    return true;
                }
                self.bind_type_params_in(dt, &|name| is_type_param(name).then(|| "int".to_string()))
                    .is_some()
            };
            if has_type_params && mentions_tp(raw_dt) {
                return None;
            }
            if let DataType::TypeReference { name, .. } = raw_dt {
                let tn = name.name.name.as_str();
                if cdef.typedef_unpacked_dims.contains_key(tn)
                    || self.module.typedef_unpacked_dims.contains_key(tn)
                {
                    return None;
                }
            }
            let decl_dt = self.class_prop_decl_type(cdef, prop).unwrap_or(raw_dt);
            let via_typedef = !std::ptr::eq(decl_dt, raw_dt);
            let end_dt = self.typedef_chain_end(decl_dt);
            if has_type_params && (mentions_tp(decl_dt) || mentions_tp(end_dt)) {
                return None;
            }
            match end_dt {
                DataType::Struct(su) => {
                    if !su.packed || Self::spreads_member_wise(su) {
                        return None;
                    }
                    if via_typedef && !cdef.param_defaults.is_empty() {
                        return None;
                    }
                    if via_typedef {
                        let w = super::elaborate::resolve_type_width(
                            decl_dt,
                            None,
                            Some(&self.module.typedefs),
                        );
                        if w > 0 {
                            elem_width = w;
                        }
                    }
                }
                DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. }
                    if !dimensions.is_empty() =>
                {
                    let param_dep = self.packed_dims_name_class_param(&cdef.name, dimensions)
                        || dimensions.iter().any(|d| {
                        matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                            if super::elaborate::const_eval_i64_with_params(left, None).is_none()
                                || super::elaborate::const_eval_i64_with_params(right, None).is_none())
                    });
                    if param_dep {
                        return None;
                    }
                    if via_typedef {
                        let w = super::elaborate::resolve_type_width(
                            decl_dt,
                            None,
                            Some(&self.module.typedefs),
                        );
                        if w > 0 {
                            elem_width = w;
                        }
                    }
                }
                _ => {}
            }
        }
        let is_signed = cdef.property_types.get(prop).is_some_and(|dt| {
            matches!(
                dt,
                DataType::IntegerAtom { .. } | DataType::IntegerVector { .. }
            ) && super::elaborate::is_type_signed_resolved(dt, &self.module.typedef_types)
        });
        Some((elem_width, is_signed))
    }

    /// `dt` followed through bare typedef names in `typedef_types`, by
    /// reference (no resolved-type clone). Stops at the first non-alias.
    /// A class-scoped virtual-interface typedef (`cfg_t::vif_t`, §8.23) is
    /// followed too, so its local's initializer binds the interface.
    pub(super) fn typedef_chain_end<'a>(&'a self, dt: &'a DataType) -> &'a DataType {
        let mut cur = dt;
        for _ in 0..16 {
            match cur {
                DataType::TypeReference { name, .. } => {
                    let next = if name.scopes.is_empty() {
                        self.module.typedef_types.get(&name.name.name)
                    } else {
                        self.class_scope_vif_typedef(name)
                    };
                    match next {
                        Some(next) if !std::ptr::eq(next, cur) => cur = next,
                        _ => break,
                    }
                }
                _ => break,
            }
        }
        cur
    }

    /// The §7.2.2 member defaults of an unpacked struct rooted at `prefix`
    /// (nested unpacked structs recurse), as `(cell key, default, type)`.
    pub(super) fn struct_member_defaults(
        &self,
        prefix: &str,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
        out: &mut Vec<(String, Expression, DataType)>,
    ) {
        if depth > 8 || !Self::spreads_member_wise(su) {
            return;
        }
        for m in &su.members {
            let nested = match self.resolve_dt(&m.data_type) {
                DataType::Struct(inner) => Some(inner),
                _ => None,
            };
            for md in &m.declarators {
                if !md.dimensions.is_empty() {
                    continue;
                }
                let key = format!("{}.{}", prefix, md.name.name);
                match (&nested, &md.init) {
                    (Some(inner), _) => self.struct_member_defaults(&key, inner, depth + 1, out),
                    (None, Some(init)) => out.push((key, init.clone(), m.data_type.clone())),
                    (None, None) => {}
                }
            }
        }
    }

    /// §6.8 Table 6-7, §8.7: whether scalar property `prop` of `cdef` must be
    /// seeded with x. Elaboration seeds a property of a NAMED type (`l4_t m;`,
    /// an enum, a packed struct) with 0, since it cannot tell a typedef from a
    /// class handle; the typedef table can. Collections and initialized
    /// properties keep their elaborated seed.
    pub(super) fn prop_seeds_x(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
    ) -> bool {
        let Some(sig) = cdef.properties.get(prop) else {
            return false;
        };
        sig.type_name.is_some()
            && !sig.is_real
            && !cdef.property_inits.contains_key(prop)
            && !cdef.queue_properties.contains_key(prop)
            && !cdef.array_properties.contains_key(prop)
            && !cdef.array_nd_properties.contains_key(prop)
            && !cdef.array_of_coll_properties.contains_key(prop)
            && !cdef.string_properties.contains(prop)
            && !cdef.virtual_iface_properties.contains_key(prop)
            && self
                .class_prop_elem_type(cdef, prop)
                .is_some_and(|dt| self.type_starts_x(dt))
    }

    /// §6.8, §7.4: the initial value of each element of class array property
    /// `prop` (x for a 4-state element type, else 0), plus the element's
    /// unpacked struct type when its elements are stored member-wise.
    pub(super) fn class_array_elem_fill(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
        width: u32,
    ) -> (Value, Option<crate::ast::types::StructUnionType>) {
        let Some(dt) = self.class_prop_elem_type(cdef, prop) else {
            return (Value::zero(width), None);
        };
        let su = match self.resolve_dt_ref(dt) {
            DataType::Struct(su) if Self::spreads_member_wise(su) => Some(su.clone()),
            _ => None,
        };
        let fill = if su.is_none() && self.dt_is_real(dt) {
            // §6.8, Table 6-7: a real/shortreal element starts at real 0.0.
            Value::from_f64(0.0)
        } else if su.is_none() && self.type_starts_x(dt) {
            Value::new(width)
        } else {
            Value::zero(width)
        };
        (fill, su)
    }

    pub(super) fn class_bound_array_fill(
        &self,
        cdef: &crate::compiler::elaborate::ElaboratedClass,
        handle: usize,
        prop: &str,
        width: u32,
    ) -> Value {
        if let Some(concrete) = self.class_prop_type_name(handle, prop)
            && let Some(starts_x) = self.concrete_type_starts_x(&concrete)
        {
            return if starts_x {
                Value::new(width)
            } else {
                Value::zero(width)
            };
        }
        self.class_array_elem_fill(cdef, prop, width).0
    }

    /// Seed the member leaves of the unpacked-struct element `elem` with their
    /// §6.8 defaults (see `struct_leaf_plain_defaults`).
    pub(super) fn seed_struct_elem_cells(
        &mut self,
        elem: &str,
        su: &crate::ast::types::StructUnionType,
    ) {
        let mut cells = Vec::new();
        self.struct_leaf_plain_defaults(elem, su, 0, &mut cells);
        for (k, v) in cells {
            if !v.is_real {
                self.widths.insert(k.clone(), v.width);
            }
            self.sig_insert(k, v);
        }
        let mut defaults = Vec::new();
        self.struct_member_defaults(elem, su, 0, &mut defaults);
        for (key, init, dt) in defaults {
            self.assign_pattern_or_leaf(&key, &dt, &init);
        }
    }

    pub(super) fn seed_class_struct_cells(
        &mut self,
        handle: usize,
        prop: &str,
        su: &crate::ast::types::StructUnionType,
    ) {
        let mut cells = Vec::new();
        self.struct_leaf_plain_defaults(prop, su, 0, &mut cells);
        if let Some(Some(inst)) = self.heap.get_mut(handle) {
            for (key, value) in cells {
                inst.insert_unslotted_prop(key, value);
            }
        }
    }

    /// §6.8, §7.5.1: whether a new element of the collection stored at
    /// `name` starts at x. A class member (`<handle>#da`) takes its type from
    /// the class; anything else from its declaration.
    pub(super) fn coll_elem_starts_x(&self, name: &str) -> bool {
        if let Some((h, member)) = name.split_once('#')
            && let Ok(handle) = h.parse::<usize>()
            && let Some(concrete) =
                self.class_prop_type_name(handle, member.split('[').next().unwrap_or(member))
            && let Some(starts_x) = self.concrete_type_starts_x(&concrete)
        {
            return starts_x;
        }
        if let Some(dt) = self.class_member_coll_type(name) {
            return self.type_starts_x(dt);
        }
        self.p_elem_type_ref(name)
            .is_some_and(|dt| self.type_starts_x(&dt))
    }

    /// §6.8, Table 6-7: whether the elements of the collection stored at
    /// `name` (a class member's `<handle>#<member>` or a declared array)
    /// are `real`/`shortreal`, so a new element starts at real 0.0.
    pub(super) fn coll_elem_is_real(&self, name: &str) -> bool {
        if let Some(dt) = self.class_member_coll_type(name) {
            return self.dt_is_real(dt);
        }
        self.p_elem_type_ref(name)
            .is_some_and(|dt| self.dt_is_real(&dt))
    }

    /// The declared element type of the class-member collection stored at
    /// `<handle>#<member>` (or an element of one, `<handle>#<member>[i]`),
    /// from the object's class chain. `None` for any other name.
    pub(super) fn class_member_coll_type(&self, name: &str) -> Option<&DataType> {
        // A static member's store `Cls::member` (`Cls#<spec>::member`).
        // The member follows the LAST `::`: a colliding package class's
        // key itself contains one (`p1::lib#8::pts`), as may a
        // specialization argument. An element index rides after the
        // member (`Cls::map[pkg::foo]`, a row of one), and its key may
        // itself contain `::` — strip the trailing `[...]` suffix(es)
        // first, or the last `::` splits inside the key. A `[...]` in
        // the `#<spec>` (`Cls#int[3]::map`) precedes the member's `::`
        // and is preserved: only a bracket group with a `::` before it
        // is an element index. A member of an element (`q[0].m`) is no
        // collection of this property's element type.
        let mut base = name;
        while base.ends_with(']') {
            let mut depth = 0usize;
            let mut open = None;
            for (i, b) in base.bytes().enumerate().rev() {
                match b {
                    b']' => depth += 1,
                    b'[' => {
                        depth -= 1;
                        if depth == 0 {
                            open = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(open) = open.filter(|&i| base[..i].contains("::")) else {
                break;
            };
            base = &base[..open];
        }
        // `<handle>#<Class>::<member>` is an object's hidden member (§8.14).
        if !name.starts_with(|c: char| c.is_ascii_digit())
            && let Some((cls, member)) = base.rsplit_once("::")
        {
            if member.contains('.') {
                return None;
            }
            let cls = cls.split('#').next()?;
            let member = member.split('[').next()?;
            let cd = self.module.classes.get(cls)?;
            return self.class_prop_elem_type(cd, member);
        }
        let (h, member) = name.split_once('#')?;
        let handle: usize = h.parse().ok()?;
        if member.contains('.') {
            return None;
        }
        let member = member.split('[').next()?;
        if member.is_empty() {
            return None;
        }
        let mut cur = self
            .heap
            .get(handle)?
            .as_ref()
            .map(|i| i.class_name.as_str());
        let mut hops = 0;
        while let Some(cn) = cur {
            let cd = self.module.classes.get(cn)?;
            if cd.property_types.contains_key(member) {
                if cd
                    .properties
                    .get(member)
                    .and_then(|sig| sig.type_name.as_ref())
                    .is_some_and(|name| cd.type_param_names.contains(name))
                    && let Some(concrete) = self.class_prop_type_name(handle, member)
                    && let Some(dt) = self.module.typedef_types.get(&concrete)
                {
                    return Some(dt);
                }
                return self.class_prop_elem_type(cd, member);
            }
            hops += 1;
            if hops > 64 {
                break;
            }
            cur = cd.extends.as_deref();
        }
        None
    }

    /// §6.8 Table 6-7: whether a variable of `dt` held as ONE value starts
    /// at x — a 4-state integral type (`logic`, `reg`, `integer`, `time`, an
    /// enum over one of them, a packed struct or union with a 4-state member)
    /// — rather than 0. Strings, reals, handles, unresolved type names and
    /// unpacked structs (stored as member leaves) answer false.
    pub(super) fn type_starts_x(&self, dt: &DataType) -> bool {
        let r = self.resolve_dt_ref(dt);
        match r {
            DataType::IntegerVector { .. }
            | DataType::IntegerAtom { .. }
            | DataType::Implicit { .. }
            | DataType::Enum(_) => {
                !super::elaborate::is_type_two_state_resolved(r, &self.module.typedef_types)
            }
            DataType::Struct(su) if !Self::spreads_member_wise(su) => {
                !super::elaborate::is_type_two_state_resolved(r, &self.module.typedef_types)
            }
            _ => false,
        }
    }

    /// The declared (element) type of property `prop` of class `cd`, with a
    /// class-local typedef (`typedef logic [3:0] n_t; n_t m[2];`) followed
    /// into the class's own typedef table.
    pub(super) fn class_prop_elem_type<'a>(
        &'a self,
        cd: &'a crate::compiler::elaborate::ElaboratedClass,
        prop: &str,
    ) -> Option<&'a DataType> {
        self.class_prop_decl_type(cd, prop)
    }

    /// §6.8 / §8.25: an integral type parameter takes its bound type's default.
    /// Non-integral and unresolved bindings keep their existing storage paths.
    pub(super) fn concrete_type_starts_x(&self, name: &str) -> Option<bool> {
        // §8.25.1 (#1844): a type named through a class specialization
        // (`box#(5)::vec_t`) is that specialization's typedef; its bare name
        // may be another class's typedef, or no single one.
        let scoped = (name.contains('#') && name.contains("::"))
            .then(|| super::elaborate::specialized_class_scope_type_of_text(name, &self.module))
            .flatten();
        if let Some(dt) = &scoped {
            return match dt {
                DataType::IntegerVector { .. }
                | DataType::IntegerAtom { .. }
                | DataType::Implicit { .. }
                | DataType::Enum(_) => Some(self.type_starts_x(dt)),
                DataType::Struct(su) if !Self::spreads_member_wise(su) => {
                    Some(self.type_starts_x(dt))
                }
                _ => None,
            };
        }
        match name {
            "logic" | "reg" | "integer" | "time" => Some(true),
            "bit" | "byte" | "shortint" | "int" | "longint" => Some(false),
            _ if vector_fragment_width(name).is_some() => Some(!name.starts_with("bit")),
            _ => {
                let lookup_name = if name.contains("#(") {
                    name.rsplit_once("::").map_or(name, |(_, leaf)| leaf)
                } else {
                    name
                };
                self.module
                    .typedef_types
                    .get(lookup_name)
                    .and_then(|dt| match self.resolve_dt_ref(dt) {
                        DataType::IntegerVector { .. }
                        | DataType::IntegerAtom { .. }
                        | DataType::Implicit { .. }
                        | DataType::Enum(_) => Some(self.type_starts_x(dt)),
                        DataType::Struct(su) if !Self::spreads_member_wise(su) => {
                            Some(self.type_starts_x(dt))
                        }
                        _ => None,
                    })
            }
        }
    }

    /// §6.8 / §7.2: the initial cells of an unpacked struct stored member-wise
    /// under `prefix` — `(prefix.member[...], default)` per leaf, x for a
    /// 4-state member and 0 for a 2-state one (0.0 for a real; a
    /// non-integral member gets no cell). Same keys as `unpacked_struct_leaves`; member initializers are
    /// not evaluated here (callers apply them on top).
    pub(super) fn struct_leaf_plain_defaults(
        &self,
        prefix: &str,
        su: &crate::ast::types::StructUnionType,
        depth: u32,
        out: &mut Vec<(String, Value)>,
    ) {
        if depth > 8 || !Self::spreads_member_wise(su) {
            return;
        }
        for m in &su.members {
            let nested = match self.resolve_dt_ref(&m.data_type) {
                DataType::Struct(inner) if Self::spreads_member_wise(inner) => Some(inner),
                _ => None,
            };
            let dv = if nested.is_some() {
                Value::zero(0)
            } else if self.dt_is_real(&m.data_type) {
                Value::from_f64(0.0)
            } else if Self::dt_is_class_handle(&m.data_type, &self.module) {
                // §8.4: a class handle member starts null.
                Value::zero(32)
            } else if !matches!(
                self.resolve_dt_ref(&m.data_type),
                DataType::IntegerVector { .. }
                    | DataType::IntegerAtom { .. }
                    | DataType::Implicit { .. }
                    | DataType::Enum(_)
                    | DataType::Struct(_)
            ) {
                // A string, handle or other non-integral member keeps the
                // storage paths' own default.
                continue;
            } else {
                let mw = super::elaborate::resolve_type_width(
                    &m.data_type,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                )
                .max(1);
                let mut v = if self.type_starts_x(&m.data_type) {
                    Value::new(mw)
                } else {
                    Value::zero(mw)
                };
                v.is_signed = super::elaborate::is_type_signed_resolved(
                    &m.data_type,
                    &self.module.typedef_types,
                );
                v
            };
            for md in &m.declarators {
                let mkey = format!("{}.{}", prefix, md.name.name);
                let keys: Vec<String> = match self.member_elem_indices(&md.dimensions) {
                    Some(tups) => tups
                        .iter()
                        .map(|t| format!("{}{}", mkey, Self::index_suffix(t)))
                        .collect(),
                    None if md.dimensions.is_empty() => vec![mkey],
                    // A dynamic / queue / associative member has no cells.
                    None => continue,
                };
                for k in keys {
                    match nested {
                        Some(inner) => self.struct_leaf_plain_defaults(&k, inner, depth + 1, out),
                        None => out.push((k, dv.clone())),
                    }
                }
            }
        }
    }

    /// The call plan of `method`, which `class` defines (see `MethodCallPlan`).
    pub(super) fn method_call_plan(
        &self,
        class: &str,
        method: &Arc<crate::ast::decl::ClassMethod>,
    ) -> std::rc::Rc<MethodCallPlan> {
        let key = Arc::as_ptr(method) as usize;
        if let Some(p) = self.method_plans.borrow().get(&key) {
            return p.clone();
        }
        let plan = std::rc::Rc::new(self.build_method_call_plan(class, method));
        self.method_plans.borrow_mut().insert(key, plan.clone());
        plan
    }

    /// The call plan of `method`, which class `cname` defines, built anew;
    /// `method_call_plan` keeps it.
    pub(super) fn build_method_call_plan(
        &self,
        cname: &str,
        method: &Arc<crate::ast::decl::ClassMethod>,
    ) -> MethodCallPlan {
        use crate::ast::decl::ClassMethodKind;
        let ports = match &method.kind {
            ClassMethodKind::Function(f) => &f.ports[..],
            ClassMethodKind::Task(t) => &t.ports[..],
            _ => &[],
        };
        let ports: Vec<PortPlan> = ports
            .iter()
            .map(|port| {
                let class_ref = self.port_class_ref(port);
                let dt = &port.data_type;
                // §8.25: a formal named through a class specialization has
                // that specialization's width.
                let fixed_width = self.specialized_decl_width(dt).or_else(|| {
                    (matches!(dt, DataType::IntegerAtom { .. })
                        || Self::packed_dims_are_constant(dt))
                    .then(|| {
                        super::elaborate::resolve_type_width(
                            dt,
                            Some(&self.module.parameters),
                            Some(&self.module.typedefs),
                        )
                    })
                });
                let never_vif = match dt {
                    DataType::Interface { .. } => false,
                    DataType::TypeReference { .. } => self.plain_class_ref(dt).is_some(),
                    _ => true,
                };
                PortPlan {
                    plain_scalar: Self::port_is_plain_scalar(port),
                    class_ref,
                    fixed_width,
                    signed: super::elaborate::is_type_signed(dt),
                    two_state: port.dimensions.is_empty()
                        && matches!(
                            dt,
                            DataType::IntegerAtom { .. }
                                | DataType::IntegerVector { .. }
                                | DataType::Implicit { .. }
                        )
                        && super::elaborate::is_type_two_state(dt),
                    never_vif,
                }
            })
            .collect();
        let ret = match &method.kind {
            ClassMethodKind::Function(f) => {
                let rt = &f.return_type;
                let is_string = match rt {
                    DataType::TypeReference { .. } => {
                        self.plain_class_ref(rt).is_some().then_some(false)
                    }
                    _ => Some(Self::is_string_data_type(rt)),
                };
                let dims = match rt {
                    DataType::IntegerVector { dimensions, .. } => Some(dimensions),
                    DataType::Implicit { dimensions, .. } => Some(dimensions),
                    _ => None,
                };
                let dyn_ret = dims
                    .filter(|ds| {
                        ds.iter().any(|d| {
                            matches!(d, crate::ast::types::PackedDimension::Range { left, right, .. }
                                if crate::elaborate::const_eval_i64_with_params(left, None).is_none()
                                    || crate::elaborate::const_eval_i64_with_params(right, None).is_none())
                        })
                    })
                    .map(|_| rt.clone());
                let class = match rt {
                    DataType::TypeReference { name, .. }
                        if self.module.classes.contains_key(&name.name.name) =>
                    {
                        Some(name.name.name.clone())
                    }
                    _ => None,
                };
                Some(RetPlan {
                    is_string,
                    dyn_ret,
                    unpacked: self.unpacked_struct_of(rt),
                    width: self.specialized_decl_width(rt).unwrap_or_else(|| {
                        super::elaborate::resolve_type_width(
                            rt,
                            Some(&self.module.parameters),
                            Some(self.method_typedef_widths()),
                        )
                    }),
                    signed: super::elaborate::is_type_signed(rt),
                    real: self.dt_is_real(rt),
                    // §8.4: a class handle starts as `null` (zero), so the
                    // implicit return variable of a handle-typed method does
                    // too; a path that falls off the end must yield null, not
                    // x (UVM's `find_wrapper_by_name` does this for an unknown
                    // name).
                    // §6.18: a typedef'd 2-state type starts at 0, through the
                    // typedefs of the class that declares the method.
                    two_state: class.is_some()
                        || self
                            .return_var_two_state(rt, Some(cname), None)
                            .unwrap_or_else(|| super::elaborate::is_type_two_state(rt))
                        || Self::dt_is_class_handle(rt, &self.module),
                    class,
                    collection: self.fn_returns_collection(rt)
                        || self.typedef_fixed_nd_dims(rt).is_some(),
                })
            }
            _ => None,
        };
        let all_never_vif = ports.iter().all(|p: &PortPlan| p.never_vif);
        let ret_name = match &method.kind {
            ClassMethodKind::Function(f) => Some(f.name.name.name.as_str()),
            _ => None,
        };
        let port_decls = match &method.kind {
            ClassMethodKind::Function(f) => &f.ports[..],
            ClassMethodKind::Task(t) => &t.ports[..],
            _ => &[],
        };
        let mut meta_ks = Vec::new();
        let mut meta_bloom = 0u64;
        let mut meta_bits = Vec::new();
        for k in 0..=port_decls.len() {
            if let Some(n) = Self::formal_meta_name(port_decls, ret_name, k) {
                meta_ks.push(k);
                meta_bloom |= meta_key_bits(n);
                meta_bits.push(meta_key_bits(n));
            }
        }
        MethodCallPlan {
            _method: method.clone(),
            calls_super_new: match &method.kind {
                ClassMethodKind::Function(f) if ret_name == Some("new") => {
                    Self::stmts_call_super_new(&f.items)
                }
                ClassMethodKind::Task(t) if t.name.name.name == "new" => {
                    Self::stmts_call_super_new(&t.items)
                }
                _ => false,
            },
            type_gen: self.type_tables_gen,
            ports,
            ret,
            all_never_vif,
            meta_ks,
            meta_bloom,
            meta_bits,
        }
    }

    /// §8.25: seed `current_spec` from a receiver instance (and, for a
    /// method declared in a parameterized ancestor, the receiver's derived
    /// ancestor spec) so the callee's BARE static member accesses key the
    /// same per-specialization cell regardless of dispatch route. Extracted
    /// from `exec_method_in_class_hierarchy`, which seeds for interpreter
    /// calls; the VM's direct dispatch (`vm_try_direct_call`) skips that
    /// prologue and must seed identically or a compiled callee of
    /// `C#(spec)` resolves bare statics to the shared `C::member` cell
    /// while every interpreter route uses `C#spec::member` — storage
    /// silently splits. Returns the saved spec for restore.
    /// §8.25: the width of `dt`, a packed type sized by a class value
    /// parameter, or a typedef of the class naming one, in a method of
    /// `cname` called on `handle`: the receiver's specialization, else the
    /// class's defaults. `None` for a literal or non-packed type.
    fn register_method_formal_type_metadata(
        &mut self,
        handle: usize,
        cname: &str,
        name: &str,
        dt: &DataType,
        no_unpacked_dims: bool,
    ) {
        let saved_spec = self.seed_callee_spec_from_instance(handle, cname);
        self.this_stack.push(Some(handle));
        self.class_context_stack.push(Some(cname.to_string()));
        // §8.25: freeze class-sized ranges in this receiver's parameter
        // scope before registering the packed stride and index bounds.
        let mut resolved;
        let mut dt = dt;
        if !Self::packed_dims_are_literal(dt)
            && matches!(dt, DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } if dimensions.len() > 1)
        {
            let params = self.class_param_overlay(cname);
            let env = super::elaborate::ParamEnv::Overlay {
                base: &self.module.parameters,
                top: &params,
            };
            resolved = dt.clone();
            if let DataType::IntegerVector { dimensions, .. }
                | DataType::Implicit { dimensions, .. } = &mut resolved
            {
                for dim in dimensions {
                    if let crate::ast::types::PackedDimension::Range { left, right, .. } = dim {
                        for bound in [left, right] {
                            if let Some(v) = super::elaborate::const_eval_i64_with_params_env(
                                bound, Some(&env),
                            ) {
                                **bound = Self::int_literal_expr(v, bound.span);
                            }
                        }
                    }
                }
                dt = &resolved;
            }
        }
        self.register_formal_type_metadata(name, dt, no_unpacked_dims);
        self.class_context_stack.pop();
        self.this_stack.pop();
        self.restore_spec_pooled(saved_spec);
    }

    /// §7.2.1, §13.5: the width of a formal declared with a packed struct or
    /// union type name; None for any other type.
    pub(super) fn packed_struct_formal_width(&self, dt: &DataType) -> Option<u32> {
        if let Some(w) = self.specialized_decl_width(dt) {
            return Some(w);
        }
        if let DataType::TypeReference { name, .. } = dt
            && name.has_specialized_scope()
        {
            return None;
        }
        if !matches!(
            super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types),
            DataType::Struct(su) if su.packed && !su.tagged
        ) {
            return None;
        }
        let w = super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (w > 0).then_some(w)
    }

    /// §8.25, §13.5: the width of a formal or return type named through a
    /// class specialization (`box#(PX)::item_t`), the specialization's
    /// struct; the bare name is the default specialization's.
    fn specialized_decl_width(&self, dt: &DataType) -> Option<u32> {
        let st = self.design_specialized_decl_type(dt)?;
        Some(super::elaborate::resolve_type_width(
            &st,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        ))
    }

    /// §8.25: the width of a param-sized return type as bound at `handle` —
    /// value parameters read from the object plus TYPE parameters bound to
    /// their concrete widths, so `$bits(TD)` folds against the
    /// specialization. `static_dyn_w` (already computed for a static,
    /// no-object call) short-circuits. 0 when the range cannot fold.
    fn instance_dyn_ret_width(
        &self,
        handle: usize,
        rt: &DataType,
        static_dyn_w: Option<u32>,
    ) -> u32 {
        if let Some(w) = static_dyn_w {
            return w;
        }
        let mut values: HashMap<String, Value> =
            self.instance_value_params(handle).into_iter().collect();
        if let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) {
            let cn = inst.class_name.clone();
            if let Some(prefix) = self.module_class_instance_scope(&cn, handle) {
                let dot = format!("{prefix}.");
                for (k, v) in &self.module.parameters {
                    if let Some(bare) = k.strip_prefix(&dot)
                        && !bare.contains('.')
                    {
                        values.entry(bare.to_string()).or_insert_with(|| v.clone());
                    }
                }
            }
        }
        for (tp, tw) in self.instance_type_param_widths(handle) {
            values
                .entry(tp)
                .or_insert_with(|| Value::from_u64(u64::from(tw), tw));
        }
        let scope = self.instance_param_env(&values);
        super::elaborate::resolve_type_width_env(rt, Some(&scope), Some(&self.module.typedefs))
    }

    pub(super) fn method_formal_param_width(
        &mut self,
        handle: usize,
        cname: &str,
        dt: &DataType,
    ) -> Option<u32> {
        if Self::packed_dims_are_literal(dt) {
            return None;
        }
        // Only a typedef of the class itself or a class type parameter can be
        // sized by its parameters; look before seeding the receiver's
        // specialization.
        if let DataType::TypeReference { name, dimensions, .. } = dt {
            if name.has_scope() {
                return None;
            }
            if dimensions.is_empty()
                && let Some(bound) = self.obj_type_param(handle, cname, &name.name.name)
                && let Some(w) = self.concrete_type_width(bound.trim())
                && w > 0
            {
                return Some(w);
            }
            if self.class_local_typedef(cname, &name.name.name).is_none() {
                return None;
            }
        }
        let saved = self.seed_callee_spec_from_instance(handle, cname);
        self.this_stack.push(Some(handle));
        self.class_context_stack.push(Some(cname.to_string()));
        let w = self.class_param_sized_width(dt);
        self.class_context_stack.pop();
        self.this_stack.pop();
        self.restore_spec_pooled(saved);
        w
    }

    /// §8.25: the type that THIS receiver's specialization binds to the
    /// method's return type, when that is a CLASS TYPE PARAMETER (`function T
    /// get();`). Unlike the type-param resolution done once at
    /// `build_method_call_plan` (which has no receiver yet), this resolves
    /// against the live receiver instance, so `T` is `item` on every call for
    /// a `box#(item)` and `longint` for a `box#(longint)`.
    pub(super) fn method_return_type_binding(
        &mut self,
        handle: usize,
        cname: &str,
        dt: &DataType,
    ) -> Option<String> {
        // Only a class-scoped (`T`, a class type parameter) reference can be
        // bound by the specialization; a direct class name is already handled
        // by `rp.two_state` via the plan's `class` field.
        let DataType::TypeReference { name, .. } = dt else {
            return None;
        };
        if name.has_scope()
            || self.module.classes.contains_key(&name.name.name)
        {
            return None;
        }
        let saved = self.seed_callee_spec_from_instance(handle, cname);
        self.this_stack.push(Some(handle));
        self.class_context_stack.push(Some(cname.to_string()));
        let concrete = self.local_type_param_concrete(dt);
        self.class_context_stack.pop();
        self.this_stack.pop();
        self.restore_spec_pooled(saved);
        concrete
    }

    pub(super) fn seed_callee_spec_from_instance(
        &mut self,
        handle: usize,
        def_class: &str,
    ) -> Option<(String, String)> {
        let saved = self.clone_spec_pooled();
        // §8.15 / §8.25: a `super.` frame (or an implicit base constructor) was
        // entered for a LEVEL the caller had already substituted. Re-seeding
        // it from the receiver's most-derived level would bind the parent's
        // parameters to the child's (`cb.vtag_super()` on `Cn#(Cn#(Leaf,2),3)`
        // answering 13 for the `Cn#(Leaf,2)` level).
        //
        // The binding is claimed only by a frame of the class it names: the
        // walk to that frame establishes other frames first (the base's own
        // property initializers and the non-generic root's constructor), and a
        // first-come claim let one of those swallow the level, after which the
        // intended frame re-seeded from the object and ran the base body at the
        // child's level. A method the parent body itself calls still seeds from
        // the object's dynamic type, because that is a different class or a
        // fresh call.
        let claimed = self
            .pending_super_spec
            .as_ref()
            .is_some_and(|(c, _)| self.class_origin(c) == self.class_origin(def_class));
        if claimed {
            // Do NOT consume the binding: one `super.` call establishes several
            // frames (the walk's intermediate scopes and the body's own), and a
            // single claim let the next one re-seed from the receiver's
            // most-derived level, putting the child's parameters back. The
            // binding is scoped to the call by `exec_super_method_call`, which
            // restores the previous one when the walk returns.
            if let Some(bound) = self.pending_super_spec.clone() {
                self.current_spec = Some(bound);
                return saved;
            }
        }
        if let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) {
            let cn = &inst.class_name;
            let bindings = inst.type_bindings();
            // Override the active spec with THIS instance's own
            // specialization when it differs from the active
            // spec's class. Prefer the instance's captured full
            // specialization (`spec`), which carries BOTH type
            // and value params as a complete sig (unlike the
            // type_bindings-only rebuild below). The full `spec`
            // is what restores the specialization a
            // typedef-specialization singleton was constructed
            // under, so a later virtual call can answer
            // value-param lookups (the factory
            // get_type_name chain). The type_bindings rebuild is
            // the legacy fallback: an instance method of
            // `resource#(int)` must key resource's
            // per-spec cell even when called while an UNRELATED
            // spec is active (e.g. the enclosing
            // `config_db#(int)`, whose base `config_db`
            // wouldn't match `resource` in static_prop_key
            // and would fall back to the shared unspec'd cell →
            // the get_type/get_type_handle mismatch).
            let differs = match self.current_spec.as_ref() {
                None => true,
                // Switch when the base class differs OR the
                // instance's own specialization (same base,
                // different sig) differs. The latter is the
                // callback typewide-recursion case:
                // `base_comp.m_add_tw_cbs` calls
                // `cb_pair.m_add_tw_cbs(cb)` where cb_pair is a
                // DIFFERENT specialization's instance (e.g.
                // `callbacks#(b_comp)`). Without restoring
                // the instance's spec, the recursed method's
                // `m_t_inst.m_tw_cb_q` static access keys off
                // the caller's (base_comp) cell, so typewide
                // callbacks never propagate to derived types.
                Some((b, s)) => {
                    b != self.class_origin(cn)
                        || inst
                            .spec()
                            .is_some_and(|(ib, is)| ib != b || is != s)
                }
            };
            if differs {
                if let Some(src) = inst.spec() {
                    // Copied into the current buffers when there are
                    // any (same value as a fresh clone).
                    match self.current_spec.as_mut() {
                        Some(dst) => {
                            dst.0.clone_from(&src.0);
                            dst.1.clone_from(&src.1);
                        }
                        None => self.current_spec = Some(src.clone()),
                    }
                } else if let Some(cd) = self.module.classes.get(cn.as_str()) {
                    let param_names: &[String] = if cd.param_order.is_empty() {
                        &cd.type_param_names
                    } else {
                        &cd.param_order
                    };
                    if !param_names.is_empty() {
                        let sig_frags: Vec<String> = param_names
                            .iter()
                            .filter_map(|p| {
                                if let Some(b) = bindings.get(p) {
                                    Some(b.clone())
                                } else if let Some(v) = inst.get_unslotted_prop(p) {
                                    Some(v.to_string())
                                } else {
                                    None
                                }
                            })
                            .collect();
                        if sig_frags.len() == param_names.len() {
                            self.current_spec = Some((cn.to_string(), sig_frags.join(",")));
                        }
                    }
                }
            }
        }
        // §8.25 (generic receiver specialization): when a method is
        // reached on a CONCRETE receiver (static, `ext1::ID()`; or
        // instance, `x3.get_type_handle()`) but is DECLARED in a
        // PARAMETERIZED ancestor (`uvm_tlm_extension#(ext1)`), the
        // receiver's `#(...)` specialization is not captured anywhere
        // once the body runs a BARE static member like `m_singleton`.
        // Seed current_spec from the concrete receiver's extends chain
        // so the body's inner static access keys per specialization.
        if let Some(spec) = self.inherited_method_spec(handle, def_class) {
            self.current_spec = Some(spec);
        }
        saved
    }

    /// A copy of `current_spec` in recycled buffers (see `recycle_spec`):
    /// the save half of a save/restore around a call, without allocating.
    pub(super) fn clone_spec_pooled(&mut self) -> Option<(String, String)> {
        let (b, s) = self.current_spec.as_ref()?;
        let mut buf = self.spec_buf_pool.pop().unwrap_or_default();
        buf.0.clone_from(b);
        buf.1.clone_from(s);
        Some(buf)
    }

    /// Put `saved` back as `current_spec`, keeping the displaced value's
    /// buffers for the next `clone_spec_pooled`.
    pub(super) fn restore_spec_pooled(&mut self, saved: Option<(String, String)>) {
        if let Some(old) = std::mem::replace(&mut self.current_spec, saved) {
            if self.spec_buf_pool.len() < 64 {
                self.spec_buf_pool.push(old);
            }
        }
    }

    /// The class on `start_class`'s chain that defines function/task
    /// `method_name`, with the method; memoized per (start class, method)
    /// and shared across subclasses that inherit the same defining class.
    pub(super) fn method_defining_class(
        &self,
        start_class: &str,
        method_name: &str,
    ) -> Option<MethodDef> {
        let start_id = self.exact_class_meta_id(start_class)?;
        let slot = self.intern_method_slot(method_name);
        if let Some(mslot) = slot
            && let Some(hit) = self.method_def_cache.borrow().get(&(start_id, mslot))
        {
            return hit.clone();
        }
        let mut found = None;
        let mut def_class: Option<&str> = None;
        let mut probe: Option<&str> = Some(start_class);
        while let Some(cn) = probe {
            if let Some(m) = self.cached_class_method(cn, method_name) {
                if cn != start_class
                    && let Some(mslot) = slot
                    && let Some(def_id) = self.exact_class_meta_id(cn)
                    && let Some(shared) = self
                        .method_def_cache
                        .borrow()
                        .get(&(def_id, mslot))
                        .and_then(|opt| opt.as_ref())
                {
                    found = Some(shared.clone());
                } else {
                    found = Some(MethodDef {
                        class: std::rc::Rc::new(cn.to_string()),
                        method: m,
                        string_props: self.class_string_props_of(cn),
                        plan: std::rc::Rc::new(std::cell::RefCell::new(None)),
                    });
                    def_class = Some(cn);
                }
                break;
            }
            probe = self
                .module
                .classes
                .get(cn)
                .and_then(|class_def| class_def.extends.as_deref());
        }
        if let Some(mslot) = slot {
            let mut cache = self.method_def_cache.borrow_mut();
            if let (Some(cn), Some(md)) = (def_class, &found)
                && cn != start_class
                && let Some(def_id) = self.exact_class_meta_id(cn)
            {
                cache
                    .entry((def_id, mslot))
                    .or_insert_with(|| Some(md.clone()));
            }
            cache.insert((start_id, mslot), found.clone());
        }
        found
    }

    /// The string properties of `class_name` and its ancestors.
    /// §6.16/§13.5: the interpreter's string typing for one method
    /// activation — its string formals, a string result variable and the
    /// class's string properties join `string_signals` (the non-string
    /// formals of a function leave it), and the frame's formal types are
    /// classified under the active specialization. Compiled bytecode never
    /// reads these, so only interpreted statements need them: the whole body
    /// on the AST path, or a compiled body's statement fallbacks.
    pub(super) fn method_string_frame_begin(
        &mut self,
        cname: &str,
        ports: &[crate::ast::decl::FunctionPort],
        is_function: bool,
        string_ret: Option<&str>,
        found_string_props: Option<std::rc::Rc<Vec<String>>>,
    ) -> MethodStringFrame {
        // Common frame teardown removes this entry.
        if let Some(&fgen) = self.local_gen_stack.last() {
            if let Some(entry) = self.task_frame_strings(fgen, ports) {
                self.task_string_formals.push(entry);
            }
        }
        let mut signals: Vec<String> = Vec::new();
        self.string_signals_removed.push(Vec::new());
        // A formal's string-ness must resolve a TYPE PARAMETER bound to
        // `string` (e.g. `uvm_pool#(string,..)::first(ref KEY key)`), or a
        // multi-byte string key written through the formal is sized by the
        // formal's fallback width and truncates (the report-handler pool
        // iteration never terminates when a key like "ID207" reads back
        // "207"). Same resolution `method_return_is_string` already does for
        // return types.
        let port_is_string = |me: &Self, dt: &crate::ast::types::DataType| -> bool {
            me.method_return_is_string(dt)
        };
        if is_function {
            for port in ports.iter() {
                if !port_is_string(self, &port.data_type) {
                    self.forget_string_flag(&port.name.name);
                }
            }
            if let Some(r) = string_ret {
                if class_metadata!(self.string_signals, insert(r.to_string())) {
                    signals.push(r.to_string());
                }
            }
        }
        for port in ports.iter() {
            if port_is_string(self, &port.data_type) {
                if class_metadata!(self.string_signals, insert(port.name.name.clone())) {
                    signals.push(port.name.name.clone());
                }
            }
        }
        let props = found_string_props.unwrap_or_else(|| self.class_string_props_of(cname));
        let mut prop_mask: u64 = 0;
        let mut prop_more: Vec<usize> = Vec::new();
        for (i, sp) in props.iter().enumerate() {
            if !self.string_signals.contains(sp) {
                class_metadata!(self.string_signals, insert(sp.clone()));
                if i < 64 {
                    prop_mask |= 1u64 << i;
                } else {
                    prop_more.push(i);
                }
            }
        }
        // §6.16, §8.25 (#1793): per-object type-parameter properties bound to
        // `string` (or a typedef of `string`) join `string_signals` for this
        // method frame; non-string bindings clear any outer string flag so a
        // `PI#(int)` call nested inside `PI#(string)` stays integral.
        if let Some(h) = self.this_stack.last().copied().flatten() {
            let skip_type_param_scan = self
                .heap
                .get(h)
                .and_then(|o| o.as_ref())
                .and_then(|inst| inst.layout.as_deref())
                .is_some_and(|l| !l.has_type_param_props);
            if !skip_type_param_scan {
                let owners = self.prop_owners(cname);
                for (p, (_, cd)) in owners.iter() {
                    if self.class_prop_is_type_param(cd, p).is_some() {
                        if self.class_prop_param_is_string(h, p) {
                            if !self.string_signals.contains(p.as_str())
                                && class_metadata!(self.string_signals, insert(p.to_string()))
                            {
                                signals.push(p.to_string());
                            }
                        } else if self.string_signals.contains(p.as_str())
                            && !props.iter().any(|sp| sp == p)
                        {
                            self.forget_string_flag(p);
                        }
                    }
                }
            }
        }
        MethodStringFrame {
            signals,
            props,
            prop_mask,
            prop_more,
        }
    }

    /// Undo `method_string_frame_begin`.
    pub(super) fn method_string_frame_end(&mut self, f: MethodStringFrame) {
        for n in &f.signals {
            class_metadata!(self.string_signals, remove(n));
        }
        let mut mask = f.prop_mask;
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            class_metadata!(self.string_signals, remove(&f.props[i]));
        }
        for &i in &f.prop_more {
            class_metadata!(self.string_signals, remove(&f.props[i]));
        }
        if let Some(removed) = self.string_signals_removed.pop() {
            for n in removed {
                class_metadata!(self.string_signals, insert(n));
            }
        }
    }

    /// §6.16, §6.18 (#1793): whether property `prop` of class `cd` is declared
    /// through a `typedef` chain resolving to `string` (not a type parameter).
    pub(super) fn class_prop_typedef_is_string(
        &self,
        cd: &super::elaborate::ElaboratedClass,
        prop: &str,
    ) -> bool {
        let Some(dt) = cd.property_types.get(prop) else {
            return false;
        };
        if self.class_prop_is_type_param(cd, prop).is_some() {
            return false;
        }
        self.dt_names_string(dt, cd)
    }

    /// §8.25 (#1793): if property `prop` of class `cd` is directly typed by a
    /// type parameter of `cd` (scalar or unpacked collection, no packed dims),
    /// return that type-parameter name.
    pub(super) fn class_prop_is_type_param<'a>(
        &self,
        cd: &'a super::elaborate::ElaboratedClass,
        prop: &str,
    ) -> Option<&'a str> {
        let DataType::TypeReference {
            name, dimensions, ..
        } = cd.property_types.get(prop)?
        else {
            return None;
        };
        if name.scopes.is_empty()
            && dimensions.is_empty()
            && cd.type_param_names.iter().any(|tp| tp == &name.name.name)
        {
            Some(name.name.name.as_str())
        } else {
            None
        }
    }

    /// §6.16, §6.18, §8.25 (#1793): whether a type-parameter binding string
    /// (`"string"`, `"name_t"`, `"pk::name_t"`) resolves to `string`.
    pub(super) fn bound_type_name_is_string(
        &self,
        bound: &str,
        cd: &super::elaborate::ElaboratedClass,
    ) -> bool {
        let b = bound.trim();
        if b == "string" {
            return true;
        }
        let dt = if !b.contains("::") {
            let mut found = None;
            let mut c_opt = Some(cd);
            for _ in 0..32 {
                let Some(c) = c_opt else {
                    break;
                };
                if let Some(t) = c.typedef_targets.get(b) {
                    found = Some(t);
                    break;
                }
                c_opt = c
                    .extends
                    .as_deref()
                    .and_then(|e| self.module.classes.get(e).map(|v| v.as_ref()));
            }
            found.or_else(|| self.module.typedef_types.get(b))
        } else {
            self.module.typedef_types.get(b).or_else(|| {
                b.rsplit_once("::")
                    .and_then(|(_, leaf)| self.module.typedef_types.get(leaf))
            })
        };
        dt.is_some_and(|t| self.dt_names_string(t, cd))
    }

    /// §6.16, §8.25 (#1793): whether property `prop` on live object `handle`
    /// is typed by a class type parameter whose binding on this object resolves
    /// to `string`.
    pub(super) fn class_prop_param_is_string(&self, handle: usize, prop: &str) -> bool {
        let Some(inst) = self.heap.get(handle).and_then(|o| o.as_ref()) else {
            return false;
        };
        let owners = self.prop_owners(&inst.class_name);
        let Some((cn, cd)) = owners.get(prop) else {
            return false;
        };
        let Some(tp) = self.class_prop_is_type_param(cd, prop) else {
            return false;
        };
        let bound = self.obj_type_param(handle, cn, tp).or_else(|| {
            cd.type_param_defaults
                .iter()
                .find(|(n, _)| n == tp)
                .map(|(_, d)| d.clone())
        });
        let Some(bound) = bound else {
            return false;
        };
        self.bound_type_name_is_string(&bound, cd)
    }

    pub(super) fn class_string_props_of(&self, class_name: &str) -> std::rc::Rc<Vec<String>> {
        if let Some(hit) = self.class_string_props.borrow().get(class_name) {
            return hit.clone();
        }
        let mut props: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::default();
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            for p in cd.string_properties.iter() {
                if seen.insert(p.clone()) {
                    props.push(p.clone());
                }
            }
            for p in cd.property_types.keys() {
                if self.class_prop_typedef_is_string(cd, p) && seen.insert(p.clone()) {
                    props.push(p.clone());
                }
            }
            cur = cd.extends.as_deref();
        }
        let props = std::rc::Rc::new(props);
        self.class_string_props
            .borrow_mut()
            .insert(class_name.to_string(), props.clone());
        props
    }

    /// Whether `class_name` or an ancestor declares a property (of any
    /// kind: scalar, queue, associative, static, ...) named `prop`.
    ///
    /// Scopes the flat, name-global `string_signals` set inside
    /// `expr_is_string_valued`: a bare property reference in a class
    /// method shadows same-named module-scope signals (§6.21), and the
    /// flat set cannot distinguish specializations of a parameterized
    /// class — a string-typed `T val` formal of `uvm_resource_db#(string)`
    /// poisons the bare name for `uvm_resource#(<enum>)`'s `val` property,
    /// which routed an enum `val == t` through the TEXT comparison and
    /// made `X == 0` compare equal (skipping `uvm_resource#(T)::write`'s
    /// `if (val == t) return;` early-out, so the stored value stayed X).
    pub(super) fn class_declares_property(&self, class_name: &str, prop: &str) -> bool {
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if cd.properties.contains_key(prop)
                || cd.queue_properties.contains_key(prop)
                || cd.assoc_properties.contains_key(prop)
                || cd.array_properties.contains_key(prop)
                || cd.array_nd_properties.contains_key(prop)
                || cd.static_properties.contains(prop)
            {
                return true;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §8.14: does `cd` itself declare the property that the member path
    /// `member` (`p`, `p[0]`, `p.f`) starts at? A walk up the class chain
    /// for a member's declaration ends there: a base property of the same
    /// name is hidden, whatever its kind.
    #[inline]
    pub(super) fn class_declares_member(
        cd: &super::elaborate::ElaboratedClass,
        member: &str,
    ) -> bool {
        let root = match member.find(['[', '.']) {
            Some(i) => &member[..i],
            None => member,
        };
        cd.properties.contains_key(root)
    }

    pub(super) fn class_declares_nonstatic_collection(&self, class_name: &str, prop: &str) -> bool {
        let mut cur: Option<&str> = Some(class_name);
        while let Some(cn) = cur {
            let Some(cd) = self.module.classes.get(cn) else {
                break;
            };
            if !cd.static_properties.contains(prop)
                && (cd.queue_properties.contains_key(prop)
                    || cd.assoc_properties.contains_key(prop)
                    || cd.array_properties.contains_key(prop)
                    || cd.array_nd_properties.contains_key(prop))
            {
                return true;
            }
            if Self::class_declares_member(cd, prop) {
                return false;
            }
            cur = cd.extends.as_deref();
        }
        false
    }

    /// §6.20.3/§8.25: the design typedef that a formal of a method of
    /// `cname` declared through one of its class type parameters (`T item`)
    /// names in the object `handle`, before the call's frame is entered.
    pub(super) fn formal_bound_typedef(
        &mut self,
        handle: usize,
        cname: &str,
        dt: &DataType,
    ) -> Option<DataType> {
        let DataType::TypeReference {
            name,
            dimensions,
            type_args,
            ..
        } = dt
        else {
            return None;
        };
        if name.has_scope() || !dimensions.is_empty() || !type_args.is_empty() {
            return None;
        }
        self.this_stack.push(Some(handle));
        let binding = self.type_param_concrete_in(dt, cname);
        self.this_stack.pop();
        let bound = binding?;
        self.bound_typedef_dt(&bound).or_else(|| {
            // An unrelated outer typedef must not supply the formal's
            // shape when the receiver binds a built-in type of its own.
            self.module.typedefs.contains_key(&name.name.name)
                .then(|| self.resolve_type_binding_dt(&bound)).flatten()
        })
    }

    /// §8.25, §13.5.1: classify the method's declared type using its
    /// receiver, before evaluating an actual in the caller's frame.
    fn method_decl_type_is_string(&self, handle: usize, cname: &str, dt: &DataType) -> bool {
        let DataType::TypeReference { name, dimensions, type_args, .. } = dt else {
            return Self::is_string_data_type(dt);
        };
        if !dimensions.is_empty() || !type_args.is_empty() {
            return false;
        }
        let (owner, resolved) = if name.has_scope() {
            (cname, dt)
        } else {
            self.class_typedef_target_chain(cname, &name.name.name).unwrap_or((cname, dt))
        };
        let Some(cd) = self.module.classes.get(owner) else {
            return self.typedef_chain_is_string(resolved);
        };
        if let DataType::TypeReference { name, dimensions, type_args, .. } = resolved
            && !name.has_scope()
            && dimensions.is_empty()
            && type_args.is_empty()
            && cd.type_param_names.iter().any(|tp| *tp == name.name.name)
        {
            return self.obj_type_param(handle, owner, &name.name.name)
                .or_else(|| cd.type_param_defaults.iter()
                    .find(|(tp, _)| *tp == name.name.name).map(|(_, b)| b.clone()))
                .is_some_and(|bound| self.bound_type_name_is_string(&bound, cd));
        }
        self.dt_names_string(resolved, cd)
    }

    pub(super) fn exec_method_in_class_hierarchy(
        &mut self,
        handle: usize,
        start_class: &str,
        method_name: &str,
        args: &[Expression],
    ) -> Value {
        use crate::ast::decl::ClassMethodKind;
        let call_static_class = self.pending_call_static_class.take();
        let mut vm_val_args = self.pending_vm_value_args.take();
        if method_name == "new"
            && let Some(value) = self.try_implicit_class_constructor(handle, start_class, args)
        {
            if let Some(mut buf) = vm_val_args.take() {
                buf.clear();
                if self.vm_val_args_pool.len() < 32 {
                    self.vm_val_args_pool.push(buf);
                }
            }
            return value;
        }
        // Find the DEFINING class by borrow before doing any work: the old
        // form allocated `start_class.to_string()` plus one `extends.clone()`
        // per ancestor level on every method call, and UVM dispatch is the
        // hottest path in a testbench run (4.5% of the run's memcmp sat under
        // this function). The search is pure lookup, so it can hold a borrow;
        // only the class that actually defines the method is materialized.
        let found = self.method_defining_class(start_class, method_name);
        let mut found_method = found.as_ref().map(|d| d.method.clone());
        let found_plan = found.as_ref().map(|d| d.plan.clone());
        let found_string_props = found.as_ref().map(|d| d.string_props.clone());
        let mut cur_class: Option<std::rc::Rc<String>> = found.map(|d| d.class);
        while let Some(cname_rc) = cur_class {
            let cname: &String = &cname_rc;
            let method_opt = found_method.take();
            cur_class = None;
            if let Some(method) = method_opt {
                let (ports, body) = match &method.kind {
                    ClassMethodKind::Function(f) => (&f.ports, &f.items),
                    ClassMethodKind::Task(t) => (&t.ports, &t.items),
                    _ => unreachable!("non-Function/Task methods filtered out above"),
                };
                // The plan rides on the memoized definition; it is (re)built
                // when missing or when a run-time `typedef` moved the type
                // tables since.
                let cached_plan = found_plan
                    .as_ref()
                    .and_then(|c| c.borrow().clone())
                    .filter(|p| p.type_gen == self.type_tables_gen);
                let plan = match cached_plan {
                    Some(p) => p,
                    None => {
                        self.method_plans
                            .borrow_mut()
                            .remove(&(Arc::as_ptr(&method) as usize));
                        let p = self.method_call_plan(cname, &method);
                        if let Some(c) = found_plan.as_ref() {
                            *c.borrow_mut() = Some(p.clone());
                        }
                        p
                    }
                };
                let mut locals: HashMap<String, Value> = self.take_pooled_frame();
                // The callee frame's type overlay, pushed together with `locals`.
                let mut frame_types = self.take_pooled_types();
                // §8.20: when a virtual method is invoked through a static handle
                // type whose own (base) declaration differs from `cname`, any
                // omitted argument evaluates the static handle class's default
                // value (IEEE 1800-2023 §8.20) instead of the override's.
                let static_default_override: Option<(
                    String,
                    Vec<crate::ast::decl::FunctionPort>,
                )> = if method_name != "new"
                    && let Some(sc) = call_static_class
                        .as_deref()
                        .filter(|&sc| sc != cname.as_str())
                    && self.nonvirtual_target_class(sc, method_name).is_none()
                    && self.class_is_a(cname, sc)
                {
                    let mut out = None;
                    let mut probe = Some(sc.to_string());
                    let mut hops = 0;
                    while let Some(cn) = probe {
                        hops += 1;
                        if hops > 64 {
                            break;
                        }
                        if let Some(m) = self.cached_class_method(&cn, method_name) {
                            let sp = match &m.kind {
                                ClassMethodKind::Function(f)
                                | ClassMethodKind::PureVirtual(f)
                                | ClassMethodKind::Extern(f) => Some(f.ports.clone()),
                                ClassMethodKind::Task(t) => Some(t.ports.clone()),
                            };
                            if let Some(sp) = sp {
                                out = Some((cn, sp));
                            }
                            break;
                        }
                        // Fallback for interface classes: `cached_class_method`
                        // filters out `PureVirtual` declarations, so a method
                        // declared `pure virtual` in an interface class is never
                        // found there. Read the class's direct method table and
                        // use the pure-virtual declaration (with ITS defaults) as
                        // the static-handle default source when a call through an
                        // interface-class handle resolves to a concrete override.
                        if let Some(m) = self
                            .module
                            .classes
                            .get(&cn)
                            .and_then(|cd| cd.methods.get(method_name))
                            && let crate::ast::decl::ClassMethodKind::PureVirtual(f) = &m.kind
                        {
                            out = Some((cn, f.ports.clone()));
                            break;
                        }
                        probe = self
                            .module
                            .classes
                            .get(&cn)
                            .and_then(|cd| cd.extends.clone());
                    }
                    out
                } else {
                    None
                };
                // §13.5.3: reorder named args into formal order and fill any
                // omitted (`.name()` / positional `,,`) slot from the formal's
                // default before positional binding below.
                let norm_ports = static_default_override
                    .as_ref()
                    .map(|(_, sp)| sp.as_slice())
                    .filter(|sp| sp.len() == ports.len())
                    .unwrap_or(ports.as_slice());
                let (normalized, supplied) = if vm_val_args.is_some() {
                    (None, None)
                } else {
                    let norm = Self::normalize_call_args(norm_ports, args);
                    let sup = norm
                        .as_ref()
                        .map(|_| Self::supplied_argument_mask(norm_ports, args));
                    (norm, sup)
                };
                let args: &[Expression] = normalized.as_deref().unwrap_or(args);
                let supplied_len = vm_val_args.as_ref().map_or(args.len(), |v| v.len());
                let arg_supplied = |i: usize| {
                    i < supplied_len
                        && supplied
                            .as_ref()
                            .is_none_or(|mask| mask.get(i).copied().unwrap_or(false))
                };
                // A function may set its result via the implicit
                // return variable named after the function (`f = ...`)
                // instead of an explicit `return`.
                let fn_ret_name: Option<&str> = match &method.kind {
                    ClassMethodKind::Function(f) => Some(f.name.name.name.as_str()),
                    _ => None,
                };
                // Saved by position (see `formal_meta_name`) into a pooled
                // vector: no name copies and no allocation per call.
                // The formals' and return variable's metadata are saved when
                // first written (see `MetaFrame`).
                let meta_open = !plan.meta_ks.is_empty();
                if meta_open {
                    let parts = self.formal_parts_pool.pop().unwrap_or_default();
                    let cum_bloom =
                        plan.meta_bloom | self.meta_frames.last().map_or(0, |f| f.cum_bloom);
                    self.meta_frames.push(MetaFrame {
                        plan: plan.clone(),
                        saved: 0,
                        full: false,
                        parts,
                        cum_bloom,
                        unsaved_bloom: plan.meta_bloom,
                    });
                    self.meta_pending += 1;
                }
                let ret_is_string = match (&method.kind, plan.ret.as_ref()) {
                    (ClassMethodKind::Function(_), Some(r))
                        if plan.type_gen == self.type_tables_gen =>
                    {
                        match r.is_string {
                            Some(s) => s,
                            None => match &method.kind {
                                ClassMethodKind::Function(f) => {
                                    self.method_decl_type_is_string(handle, cname, &f.return_type)
                                }
                                _ => false,
                            },
                        }
                    }
                    (ClassMethodKind::Function(f), _) => {
                        self.method_decl_type_is_string(handle, cname, &f.return_type)
                    }
                    _ => false,
                };
                // A packed return type whose range references a CLASS
                // parameter (`function bit [W-1:0] mk();`) can only be
                // sized per instance — capture it for the clamp at the
                // return point below. Literal ranges resolve here (params
                // = None succeeds) and stay un-clamped as before.
                let dyn_ret_type: Option<DataType> =
                    plan.ret.as_ref().and_then(|r| r.dyn_ret.clone());
                self.push_queue_frame();
                let struct_coll_in_base = self.pending_struct_coll_in.len();
                let formal_dyn = self.begin_formal_dyn();
                // `output`/`inout`/`ref` formals copy back to the caller's
                // actual on return (e.g. `randomize_instr(output riscv_instr
                // instr, …)` writing the picked instruction to `instr_list[i]`).
                let mut output_bindings: Vec<(String, Expression)> = Vec::new();
                let mut ref_aliases: HashMap<String, String> = HashMap::default();
                let plan_fresh = plan.type_gen == self.type_tables_gen;
                let mut queue_writebacks: Vec<(String, String)> = Vec::new();
                let mut array_writebacks: Vec<(String, String, i64, i64)> = Vec::new();
                let mut array_inputs: Vec<(String, String, i64, i64)> = Vec::new();
                let mut default_out_bindings: Vec<(String, Expression)> = Vec::new();
                let mut assoc_params: Vec<(String, String, bool, Option<bool>)> = Vec::new();
                // Member-wise struct `output`/`inout`/`ref` formals bypass the
                // whole-value `output_bindings` path (see exec_function_call).
                let mut struct_output_writebacks: Vec<(String, Expression)> = Vec::new();
                for (i, port) in ports.iter().enumerate() {
                    // A plain scalar or class formal: none of the struct,
                    // collection, array or width probes below can claim it.
                    let pp = &plan.ports[i];
                    let class_ref = if plan.type_gen == self.type_tables_gen {
                        pp.class_ref
                    } else {
                        self.port_class_ref(port)
                    };
                    let plain_class = class_ref.is_some();
                    let plain = plain_class || pp.plain_scalar;
                    // §6.20.3/§8.25: a formal declared through a class type
                    // parameter (`T item`, `T q[$]`) has the type its binding
                    // names, for its metadata and for every binder below.
                    // Under the bare `T` no member layout was registered and
                    // `item.data` or `q[0].data` read 0.
                    let bound_port;
                    // §8.25: so does a formal of a packed struct named
                    // through a class specialization (`box#(PX)::item_t x`),
                    // which is that specialization's struct.
                    let port = match (!plain)
                        .then(|| {
                            self.formal_bound_typedef(handle, cname, &port.data_type)
                                .or_else(|| self.design_specialized_decl_type(&port.data_type))
                        })
                        .flatten()
                    {
                        Some(data_type) => {
                            bound_port = crate::ast::decl::FunctionPort {
                                data_type,
                                ..port.clone()
                            };
                            &bound_port
                        }
                        None => port,
                    };
                    // §7.4.1, §13.5: so does a formal that is a packed array
                    // of a named type (`lane_t [0:1] v`, or a typedef of
                    // one): its range labels its elements and their type
                    // gives them their signing, as for a function's formal.
                    if !plain && {
                        let local = if let DataType::TypeReference {
                            name,
                            dimensions,
                            type_args,
                            ..
                        } = &port.data_type
                            && dimensions.is_empty()
                            && type_args.is_empty()
                            && !name.has_scope()
                        {
                            self.class_local_typedef(cname, &name.name.name)
                        } else {
                            None
                        };
                        let chk_dt = local.unwrap_or(&port.data_type);
                        let resolved_chk = self.resolve_dt_ref(chk_dt);
                        let multi_packed = matches!(
                            resolved_chk,
                            DataType::IntegerVector { dimensions, .. }
                            | DataType::Implicit { dimensions, .. }
                                if dimensions.len() > 1
                        );
                        matches!(resolved_chk, DataType::Struct(_))
                            || multi_packed
                            || self.names_packed_array_of_named(chk_dt)
                            || matches!(self.resolve_dt_ref(chk_dt),
                                DataType::IntegerVector { dimensions, .. }
                                | DataType::Implicit { dimensions, .. } if dimensions.len() > 1)
                    } {
                        self.register_method_formal_type_metadata(
                            handle,
                            cname,
                            &port.name.name,
                            &port.data_type,
                            port.dimensions.is_empty(),
                        );
                    }
                    let is_assoc = !plain && self.port_is_assoc_array(port);
                    // §13.5.3: an omitted argument binds the formal's DEFAULT
                    // through the aggregate binders below, like a supplied
                    // actual (see `exec_function_call_body`).
                    let actual = args
                        .get(i)
                        .filter(|_| arg_supplied(i))
                        .or_else(|| Self::default_actual(port));
                    let is_event_port =
                        port.dimensions.is_empty() && self.method_dt_is_event(handle, cname, &port.data_type);
                    // Freeze the actual in the caller, before installing this method's
                    // receiver and locals. Ref writes go directly to that storage.
                    let ref_storage = if !is_event_port
                        && !is_assoc
                        && port.direction == PortDirection::Ref
                        && arg_supplied(i)
                        && self.method_formal_vif_kind(handle, cname, &port.data_type) != Some(true)
                    {
                        self.ref_call_alias_target(port, &args[i])
                    } else {
                        None
                    };
                    // An associative-array `output`/`inout`/`ref` formal
                    // is copied back via the assoc-param signal-namespace
                    // merge, NOT the scalar `output_bindings` path (which
                    // can't represent an AA). §13.5.2.
                    if matches!(
                        port.direction,
                        PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                    ) && !is_assoc
                    {
                        if let Some(storage) = &ref_storage {
                            ref_aliases.insert(port.name.name.clone(), storage.clone());
                        } else if arg_supplied(i) {
                            output_bindings.push((port.name.name.clone(), args[i].clone()));
                        } else if let Some(d) = port
                            .default
                            .as_ref()
                            .filter(|d| port.dimensions.is_empty() && Self::is_lvalue_expr(d))
                        {
                            // §13.5.3: a default is in the METHOD's scope, so
                            // `output int o = p` names this object's `p`:
                            // copied back while `this` is still current.
                            default_out_bindings.push((port.name.name.clone(), d.as_ref().clone()));
                        }
                    }
                    if let Some(actual) = actual.filter(|_| !plain) {
                        if let Some((param, caller, prior)) = self.bind_assoc_param(port, actual) {
                            let is_out = matches!(
                                port.direction,
                                PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                            );
                            assoc_params.push((param, caller, is_out, prior));
                            continue;
                        }
                        // §13.5.2: a formal with an unpacked QUEUE / array
                        // dimension is a COLLECTION of structs, not a
                        // member-wise struct formal — binding it here made
                        // `ref rec_t items[$]` a scalar struct, so the
                        // callee's push_backs never reached the caller.
                        let struct_arg_binding = if port.dimensions.is_empty() {
                            self.bind_unpacked_struct_arg(
                                &port.name.name,
                                &port.data_type,
                                port.direction,
                                actual,
                                &mut locals,
                                Some(handle),
                            )
                        } else {
                            None
                        };
                        if let Some(struct_entries) = struct_arg_binding {
                            queue_writebacks.append(&mut self.pending_struct_coll_wb);
                            // §13.5.2: a struct METHOD formal binds member-wise (above) but
                            // skips the scalar formal registration below, so `p_elem_type`
                            // misses it and a whole-struct reference to the formal reads a
                            // zeroed container. Register the same struct type metadata the
                            // free-function path does — resolving a type-PARAMETER formal
                            // (`function void f(T item)` with struct `T`) to its concrete
                            // bound struct, like `bind_unpacked_struct_arg` does.
                            let reg_dt =
                                if let DataType::TypeReference { name: tn, .. } = &port.data_type {
                                    let cname = self
                                        .heap
                                        .get(handle)
                                        .and_then(|o| o.as_ref())
                                        .and_then(|i| i.type_bindings().get(&tn.name.name).cloned())
                                        .or_else(|| {
                                            self.resolve_type_param_with(
                                                &tn.name.name,
                                                &self.current_spec,
                                            )
                                        })
                                        .unwrap_or_else(|| tn.name.name.clone());
                                    self.module
                                        .typedef_types
                                        .get(&cname)
                                        .cloned()
                                        .unwrap_or_else(|| port.data_type.clone())
                                } else {
                                    port.data_type.clone()
                                };
                            self.register_method_formal_type_metadata(
                                handle,
                                cname,
                                &port.name.name,
                                &reg_dt,
                                port.dimensions.is_empty(),
                            );
                            if matches!(
                                port.direction,
                                PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                            ) {
                                struct_output_writebacks.extend(struct_entries);
                            }
                            continue;
                        }
                        // §6.18/§6.20.3: typedef'd / type-param-bound
                        // formal — dims live on the type (see the same
                        // resolution in exec_function_call).
                        // getenv is NOT free: this probe ran once per
                        // typedef'd formal of every method call (0.85% of an
                        // AVIP run). Latch it once.
                        static BD_DBG: OnceLock<bool> = OnceLock::new();
                        if *BD_DBG.get_or_init(|| std::env::var("XEZIM_BD_DBG").is_ok()) {
                            if let crate::ast::types::DataType::TypeReference { name, .. } =
                                &port.data_type
                            {
                                eprintln!(
                                    "[BDDBG] port={} tn={} in_tud={} tud_keys={:?}",
                                    port.name.name,
                                    name.name.name,
                                    self.module
                                        .typedef_unpacked_dims
                                        .contains_key(&name.name.name),
                                    self.module.typedef_unpacked_dims.keys().collect::<Vec<_>>()
                                );
                            }
                        }
                        let eff_dims: Vec<crate::ast::types::UnpackedDimension> =
                            if port.dimensions.is_empty() {
                                if let crate::ast::types::DataType::TypeReference { name, .. } =
                                    &port.data_type
                                {
                                    let tn = &name.name.name;
                                    // Resolve against the CALLEE's own
                                    // type bindings — `this` isn't pushed
                                    // yet while formals bind.
                                    let concrete = self
                                        .heap
                                        .get(handle)
                                        .and_then(|o| o.as_ref())
                                        .and_then(|i| i.type_bindings().get(tn).cloned())
                                        .or_else(|| {
                                            self.resolve_type_param_with(tn, &self.current_spec)
                                        })
                                        .unwrap_or_else(|| tn.clone());
                                    // CLASS-LOCAL typedef (`typedef int
                                    // q_t[$];` inside the class): the dims
                                    // live on the callee class's own
                                    // typedef table, walked before the
                                    // module's — a `ref q_t out_q` formal
                                    // was bound as a scalar, so the
                                    // callee's push_backs never reached
                                    // the caller (§13.5.2).
                                    Self::typedef_dims_via_tables(&self.module, &cname, &concrete)
                                        .unwrap_or_default()
                                } else {
                                    Vec::new()
                                }
                            } else {
                                port.dimensions.clone()
                            };
                        let queue_elem_w = matches!(
                            eff_dims.first(),
                            Some(
                                crate::ast::types::UnpackedDimension::Queue { .. }
                                    | crate::ast::types::UnpackedDimension::Unsized(_)
                            )
                        )
                        .then(|| self.method_formal_param_width(handle, cname, &port.data_type))
                        .flatten();
                        if let Some((store, caller)) = self.bind_queue_param(
                            &port.name.name,
                            &eff_dims,
                            port.dimensions.is_empty(),
                            actual,
                            &port.data_type,
                            port.direction,
                            queue_elem_w,
                        ) {
                            let is_out = matches!(
                                port.direction,
                                PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                            );
                            if is_out && !caller.is_empty() {
                                queue_writebacks.push((store, caller));
                            }
                            continue;
                        }
                        // §13.5.2 / §18.5.12: a FIXED unpacked-array formal
                        // (`function bit [7:0] parity(bit [7:0] a[4])`) is
                        // passed BY VALUE. Only the free-function path bound
                        // one; a class method bound it as a scalar, so the
                        // body read X and a user function taking an array —
                        // legal in a constraint — always returned 0.
                        if let Some(info) = self.bind_array_arg(port, actual) {
                            // Keep fixed-array formals visible to class-scope lookup (§13.5).
                            locals.insert(
                                format!("\u{1}array_formal:{}", port.name.name),
                                Value::zero(1),
                            );
                            if matches!(
                                port.direction,
                                PortDirection::Output | PortDirection::Inout | PortDirection::Ref
                            ) {
                                if !info.1.is_empty() {
                                    array_writebacks.push(info);
                                }
                            } else {
                                // An input array formal is dropped on return
                                // too (#327's "warming"; see the function path).
                                array_inputs.push(info);
                            }
                            continue;
                        }
                    }
                    if is_event_port {
                        let canon = if port.direction == PortDirection::Output {
                            self.fresh_unbacked_event_key(&port.name.name)
                        } else if arg_supplied(i) {
                            self.event_handle_capture_key(&args[i])
                                .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string())
                        } else if let Some(def) = &port.default {
                            let saved_spec = self.seed_callee_spec_from_instance(handle, cname);
                            self.this_stack.push(Some(handle));
                            self.class_context_stack.push(Some(cname.clone()));
                            self.local_iface_aliases.push(None);
                            self.push_local_frame_typed(locals.clone(), frame_types.clone());
                            self.push_pending_formal_dyn(&formal_dyn);
                            let canon = self
                                .event_handle_capture_key(def)
                                .unwrap_or_else(|| Self::EVENT_NULL_KEY.to_string());
                            self.pop_pending_formal_dyn();
                            self.pop_local_frame();
                            self.local_iface_aliases.pop();
                            self.class_context_stack.pop();
                            self.this_stack.pop();
                            self.restore_spec_pooled(saved_spec);
                            canon
                        } else {
                            self.fresh_unbacked_event_key(&port.name.name)
                        };
                        self.note_event_handle_live();
                        locals.insert(
                            port.name.name.clone(),
                            Self::encode_event_handle_value(&canon),
                        );
                        continue;
                    }
                    // §11.6.1/§11.8.2: a call ACTUAL is CONTEXT-DETERMINED by
                    // the callee's declared formal, exactly like the operand of
                    // a comparison (see `actual_ctx_shape`). Gated to the shape
                    // `resize_for_assign` already understands, and the width is
                    // read from the cached plan rather than recomputed.
                    // §8.25/§13.5: a packed formal sized by a class value
                    // parameter (`bit [W-1:0] a`, or a class typedef of one)
                    // is as wide as the receiver's specialization makes it.
                    let param_w = if plan.ports[i].fixed_width.is_none()
                        && !plain_class
                        && (Self::actual_ctx_shape(port)
                            || (port.dimensions.is_empty()
                                && matches!(&port.data_type, DataType::TypeReference { .. })))
                    {
                        self.method_formal_param_width(handle, cname, &port.data_type)
                    } else {
                        None
                    };
                    let actual_ctx = if arg_supplied(i) && Self::actual_ctx_shape(port) {
                        plan.ports[i].fixed_width.filter(|w| *w > 0).or(param_w)
                    } else {
                        None
                    };
                    // Class methods have automatic lifetime. An output handle
                    // starts null on every call; it never copies in the caller's
                    // previous object (including when the actual is a default).
                    let is_vif_formal = !(plan_fresh && pp.never_vif)
                        && !self.vif_collection_formal(port)
                        && self.method_formal_vif_kind(handle, cname, &port.data_type)
                            == Some(true);
                    let formal_is_string = port.dimensions.is_empty()
                        && self.method_decl_type_is_string(handle, cname, &port.data_type);
                    let mut val = if let Some(value) = ref_storage.as_deref().and_then(|key| self.ref_alias_peek(key)) {
                        value
                    } else if (plain_class || is_vif_formal) && port.direction == PortDirection::Output {
                        Value::zero(32)
                    } else if port.direction == PortDirection::Output {
                        let concrete = match &port.data_type {
                            DataType::TypeReference { name, .. } if !name.has_scope() => self
                                .obj_type_param(handle, cname, &name.name.name)
                                .and_then(|b| self.resolve_type_binding_dt(&b)),
                            _ => None,
                        };
                        let dt = concrete.as_ref().unwrap_or(&port.data_type);
                        if concrete
                            .as_ref()
                            .is_some_and(|dt| self.type_ref_is_class_handle(dt))
                        {
                            Value::zero(32)
                        } else if self.method_dt_is_real(handle, cname, dt) {
                            Value::from_f64(0.0)
                        } else {
                            let width = match plan.ports[i].fixed_width.filter(|w| *w > 0) {
                                Some(w) => w,
                                None => self
                                    .method_formal_param_width(handle, cname, dt)
                                    .unwrap_or_else(|| {
                                        super::elaborate::resolve_type_width(
                                            dt,
                                            Some(&self.module.parameters),
                                            Some(&self.module.typedefs),
                                        )
                                    }),
                            };
                            self.formal_type_default(dt, width.max(1))
                        }
                    } else if let Some(v) = vm_val_args
                        .as_ref()
                        .filter(|_| arg_supplied(i))
                        .and_then(|vs| vs.get(i))
                    {
                        let mut value = v.clone();
                        if let Some(w) = actual_ctx
                            && !value.is_real
                            && value.width != w
                        {
                            value = value.resize(w);
                        }
                        value
                    } else if arg_supplied(i) {
                        let value = match self.formal_pattern_value(port, &args[i]) {
                            Some(v) => v,
                            None => match actual_ctx {
                                Some(w) => self.eval_expr_ctx(&args[i], w),
                                None => self.eval_expr(&args[i]),
                            },
                        };
                        let value = self.fit_string_actual(formal_is_string, &args[i], value);
                        self.vif_argument_value_resolved(is_vif_formal, false, &args[i], value)
                    } else if let Some((def, def_owner)) = static_default_override
                        .as_ref()
                        .and_then(|(so, sp)| {
                            sp.get(i)
                                .and_then(|p| p.default.as_deref())
                                .map(|d| (d, so.as_str()))
                        })
                        .or_else(|| port.default.as_deref().map(|d| (d, cname.as_str())))
                    {
                        let saved_spec = self.seed_callee_spec_from_instance(handle, def_owner);
                        self.this_stack.push(Some(handle));
                        self.class_context_stack.push(Some(def_owner.to_string()));
                        self.local_iface_aliases.push(None);
                        self.push_local_frame_typed(locals.clone(), frame_types.clone());
                        self.push_pending_formal_dyn(&formal_dyn);
                        let v = self.eval_formal_default(port, def);
                        let v = self.fit_string_actual(formal_is_string, def, v);
                        let v = self.vif_argument_value_resolved(is_vif_formal, false, def, v);
                        self.pop_pending_formal_dyn();
                        self.pop_local_frame();
                        self.local_iface_aliases.pop();
                        self.class_context_stack.pop();
                        self.this_stack.pop();
                        self.restore_spec_pooled(saved_spec);
                        v
                    } else if formal_is_string {
                        Value::zero(0)
                    } else {
                        Value::zero(32)
                    };
                    // §13.5.1/§6.18/§10.7: a scalar INTEGRAL formal adopts its
                    // declared (possibly typedef-derived) width and signedness.
                    // Without this a class-method formal declared as a wider
                    // typedef (e.g. `uvm_integral_t` = 64-bit) bound a 32-bit
                    // actual as-is, so the high bits read x and uvm_pack_*
                    // emitted garbage for `$realtobits(shortreal)` and negative
                    // ints passed to a 64-bit packer formal. This is scoped to
                    // TYPEREFERENCE formals only: a direct `bit[W-1:0]`/`int`
                    // ports stays on the old (signedness-only) path so a width
                    // derived from a CLASS type-param (not in module.parameters)
                    // isn't mis-resolved to `1` and truncates the caller's
                    // value.
                    if !plain_class
                        && port.dimensions.is_empty()
                        && self.method_dt_is_real(handle, cname, &port.data_type)
                    {
                        // §13.5, §6.12.1: a real formal (declared `real`,
                        // through a typedef, or by a type parameter bound to
                        // one) holds a real; an integral actual converts.
                        if !val.is_real && port.direction != PortDirection::Output {
                            val = Value::from_f64(val.to_f64());
                        }
                    } else if matches!(&port.data_type, DataType::TypeReference { .. }) {
                        if plain_class {
                            // A class handle is bound as passed.
                        } else if let Some(pw) = param_w {
                            let (signed, two_state) = match &port.data_type {
                                DataType::TypeReference { name, .. } => self
                                    .class_local_typedef(cname, &name.name.name)
                                    .map_or((false, false), |td| {
                                        (
                                            super::elaborate::is_type_signed(td),
                                            super::elaborate::is_type_two_state_resolved(
                                                td,
                                                &self.module.typedef_types,
                                            ),
                                        )
                                    }),
                                _ => (false, false),
                            };
                            if val.is_real {
                                val = Self::real_to_int(val.to_f64(), pw);
                            } else if pw != val.width {
                                val = val.resize_for_assign(pw);
                            }
                            val.is_signed = signed;
                            // §6.11.2: x and z become 0 in a 2-state formal.
                            if two_state && val.has_xz() {
                                val = val.to_two_state();
                            }
                        } else if let Some((pw, signed)) =
                            self.scalar_formal_integral(&port.data_type)
                        {
                            val = if val.is_real {
                                Self::real_to_int(val.to_f64(), pw.max(1))
                            } else if pw != val.width {
                                val.resize_for_assign(pw)
                            } else {
                                val
                            };
                            val.is_signed = signed;
                            if val.has_xz()
                                && super::elaborate::is_type_two_state_resolved(
                                    &port.data_type,
                                    &self.module.typedef_types,
                                )
                            {
                                val = val.to_two_state();
                            }
                        } else if let Some(pw) = self.packed_struct_formal_width(&port.data_type)
                            && !val.is_real
                        {
                            // §13.5, §7.2.1: a packed-struct formal holds
                            // the actual converted to the struct's width, as
                            // an assignment to it would; `$bits(x)` read the
                            // actual's width (`'0` gave 1).
                            if pw != val.width {
                                val = val.resize_for_assign(pw);
                            }
                        } else {
                            // A TYPE-PARAMETER formal (`T t` with `T`->`int`)
                            // isn't a resolvable integral typedef, so
                            // `scalar_formal_integral` falls through; still
                            // stamp the resolved signedness in the CALLEE's
                            // class/specialization context so a caller's
                            // same-named `T` cannot override it via
                            // `arg_scope_caller_spec`.
                            let saved = self.seed_callee_spec_from_instance(handle, cname);
                            self.this_stack.push(Some(handle));
                            self.class_context_stack.push(Some(cname.clone()));
                            let is_signed = self.type_is_signed_concrete(&port.data_type);
                            self.class_context_stack.pop();
                            self.this_stack.pop();
                            self.restore_spec_pooled(saved);
                            if is_signed {
                                val.is_signed = true;
                            }
                        }
                    } else if plan.ports[i].fixed_width.is_some() {
                        // A built-in integer formal (`int`, `byte`, ...) or a
                        // packed vector with constant bounds (`logic signed
                        // [16-1:0]`) has a fixed width that no class
                        // type-parameter can alter, so widen the actual FIRST
                        // and stamp the signedness after: marking a 2-bit
                        // unsigned actual signed and letting the frame widen it
                        // later sign-extended `2'b10` into -2 for every such
                        // method formal.
                        let pp = &plan.ports[i];
                        let pw = match pp.fixed_width {
                            Some(w) if plan.type_gen == self.type_tables_gen => w,
                            _ => super::elaborate::resolve_type_width(
                                &port.data_type,
                                Some(&self.module.parameters),
                                Some(&self.module.typedefs),
                            ),
                        };
                        if val.is_real {
                            val = Self::real_to_int(val.to_f64(), pw.max(1));
                        } else if pw > 0 && pw != val.width {
                            val = val.resize_for_assign(pw);
                        }
                        val.is_signed = pp.signed;
                    } else if let Some(pw) = param_w {
                        if val.is_real {
                            val = Self::real_to_int(val.to_f64(), pw);
                        } else if pw != val.width {
                            val = val.resize_for_assign(pw);
                        }
                        val.is_signed = plan.ports[i].signed;
                    } else if plan.ports[i].signed {
                        val.is_signed = true;
                    }
                    if plan.ports[i].two_state && val.has_xz() {
                        val = val.to_two_state();
                    }
                    if let DataType::TypeReference {
                        name: tn,
                        type_args,
                        ..
                    } = &port.data_type
                    {
                        let type_name = if Self::is_process_state_type_ref(tn) {
                            "process::state".to_string()
                        } else {
                            tn.name.name.clone()
                        };
                        // A plain class is a class here; a forward-declared
                        // one is registered as its typedef. Class check
                        // first — see the exec_function_call port loop (a
                        // class name can also key the typedef width table,
                        // which misfiled class-typed formals into the
                        // typedef maps).
                        if self.module.classes.contains_key(&type_name) {
                            // A real class — whether decl'd inline or via a
                            // forward `typedef class` placeholder (`class_ref`
                            // Some(true)) — names a CLASS OBJECT, so record
                            // it in the class overlay (`frame_types.0`),
                            // not just the typedef tables. Otherwise a
                            // forward-declared-class formal (e.g. UVM's
                            // `uvm_process_guard_base guard`) is classified
                            // as a plain typedef and `class_of_var` returns
                            // None, so `receiver_may_be_handle` fails and a
                            // class-handle member write is silently dropped.
                            frame_types
                                .0
                                .insert(port.name.name.clone(), type_name.clone());
                            self.note_formal_type_args(&port.name.name, type_args);
                            if self.var_class_types.get(port.name.name.as_str()) != Some(&type_name)
                            {
                                self.meta_note(&port.name.name);
                                class_metadata!(
                                    self.var_class_types,
                                    insert(port.name.name.clone(), type_name.clone())
                                );
                            }
                            // A forward-declared placeholder keeps its typedef
                            // alias so width/layout lookups still resolve it the
                            // same way (the pre-merge code also recorded it as a
                            // typedef).
                            if self.module.typedefs.contains_key(&type_name)
                                || self.module.enum_members.contains_key(&type_name)
                            {
                                frame_types
                                    .1
                                    .insert(port.name.name.clone(), type_name.clone());
                            }
                        } else if self.module.enum_members.contains_key(&type_name)
                            || self.module.typedefs.contains_key(&type_name)
                        {
                            frame_types
                                .1
                                .insert(port.name.name.clone(), type_name.clone());
                            // An entry already holding this type is left as
                            // is: rewriting it changes nothing, and an
                            // untouched name needs no metadata save.
                            if self.var_typedef_types.get(port.name.name.as_str())
                                != Some(&type_name)
                            {
                                self.meta_note(&port.name.name);
                                class_metadata!(
                                    self.var_typedef_types,
                                    insert(port.name.name.clone(), type_name)
                                );
                            }
                        } else if let Some(concrete) = self
                            .heap
                            .get(handle)
                            .and_then(|o| o.as_ref())
                            .and_then(|i| i.type_bindings().get(&type_name).cloned())
                            .or_else(|| {
                                self.resolve_type_param_with(&type_name, &self.current_spec)
                            })
                        {
                            // The receiver's own binding first: `current_spec`
                            // is not switched to the receiver until the body
                            // runs, and may still name another specialization
                            // (one a blocked process left behind), so `T` of
                            // `fifo #(item)` resolved as `fifo #(msg_t)`'s
                            // struct and the class handle `t` went unrecorded.
                            //
                            // See the identical branch in exec_function_call's
                            // port loop: the formal is typed with a class TYPE
                            // PARAMETER (`IMP imp`), not a real class name. It
                            // used to be skipped, so `class_of_var` fell back
                            // to a STALE same-named `var_class_types` entry from
                            // an unrelated scope (UVM's config_db methods)
                            // and `$cast(imp, parent)` resolved `imp` to the
                            // WRONG class — failing a valid TLM initiator
                            // socket with UVM/TLM2/NOIMP. Record the resolved
                            // concrete class so the cast/new sees the right
                            // type (mirrors the local-VarDecl path, §8.25).
                            let cn_is_class = self.module.classes.contains_key(&concrete)
                                || (concrete.contains('#')
                                    && self.module.classes.contains_key(
                                        concrete.split('#').next().unwrap_or(&concrete),
                                    ));
                            if cn_is_class {
                                frame_types
                                    .0
                                    .insert(port.name.name.clone(), concrete.clone());
                                if self.var_class_types.get(port.name.name.as_str())
                                    != Some(&concrete)
                                {
                                    self.meta_note(&port.name.name);
                                    class_metadata!(
                                        self.var_class_types,
                                        insert(port.name.name.clone(), concrete)
                                    );
                                }
                            }
                        }
                    }
                    if plan.ports[i].plain_scalar {
                        self.note_plain_formal_range(&port.name.name, &port.data_type);
                    }
                    locals.insert(port.name.name.clone(), val);
                }
                if let Some(mut buf) = vm_val_args.take() {
                    buf.clear();
                    if self.vm_val_args_pool.len() < 32 {
                        self.vm_val_args_pool.push(buf);
                    }
                }
                // The unpacked struct bound to a type-parameter return (§8.25).
                let mut ret_bound_su: Option<crate::ast::types::StructUnionType> = None;
                if let Some(rn) = fn_ret_name {
                    let ret_bound = match &method.kind {
                        ClassMethodKind::Function(f) => {
                            self.method_return_type_binding(handle, cname, &f.return_type)
                        }
                        _ => None,
                    };
                    // An UNPACKED-struct return type keeps its members in the
                    // frame under `<fn>.<member>`, like any other local of that
                    // type; without them a member write inside the body escaped
                    // the frame.
                    if let ClassMethodKind::Function(f) = &method.kind {
                        let su = match plan.ret.as_ref() {
                            Some(r) if plan.type_gen == self.type_tables_gen => r.unpacked.clone(),
                            _ => self.unpacked_struct_of(&f.return_type),
                        };
                        let bound_dt = ret_bound
                            .as_deref()
                            .and_then(|b| self.module.typedef_types.get(b.trim()))
                            .filter(|dt| {
                                ret_bound_su = self.unpacked_struct_of(dt);
                                ret_bound_su.is_some()
                            })
                            .cloned();
                        let su = su.or_else(|| ret_bound_su.clone());
                        // §13.4.1: the implicit result also needs the packed
                        // layout for reads and writes through member names.
                        if su.is_none() && self.packed_struct_formal_width(&f.return_type).is_some() {
                            self.register_method_formal_type_metadata(
                                handle, cname, rn, &f.return_type, true,
                            );
                        }
                        if let Some(su) = su {
                            // §13.4.1: and the return variable is a variable
                            // of that type, so a whole-struct assignment to
                            // it (`f = s;`, `f = '{...};`) writes its members.
                            self.register_method_formal_type_metadata(
                                handle,
                                cname,
                                rn,
                                bound_dt.as_ref().unwrap_or(&f.return_type),
                                true,
                            );
                            for (k, seed) in self.struct_return_leaf_seeds(rn, &su) {
                                locals.insert(k, seed);
                            }
                        }
                    }
                    // Initialise the implicit return variable to match its
                    // declared type. A STRING return must start as an empty
                    // string Value, not a 32-bit int — otherwise an implicit
                    // `funcname = {a, "b", ...}` string-concat assignment
                    // coerces to the int's 32-bit width and reads back empty.
                    let mut ret_signed: Option<bool> = None;
                    // The class bound to a type-parameter return (§8.25).
                    let mut ret_bound_class: Option<String> = None;
                    let mut init = if matches!(
                        &method.kind,
                        ClassMethodKind::Function(f)
                            if self.method_dt_is_event(handle, cname, &f.return_type)
                    ) {
                        self.note_event_handle_live();
                        let k = self.fresh_unbacked_event_key(rn);
                        Self::encode_event_handle_value(&k)
                    } else if let (ClassMethodKind::Function(f), Some(rp)) =
                        (&method.kind, plan.ret.as_ref())
                    {
                        if ret_is_string {
                            Value::from_string("")
                        } else {
                            // Size the implicit return cell to the declared
                            // return width so a bit-select write
                            // `retname[i] = ...` for i >= 32 (unpack routines
                            // filling a 64-bit integral type) lands; a 32-bit
                            // cell dropped the upper half. Register the width
                            // too so a later `retname = <narrow>` zero-extends
                            // back, mirroring a typed VarDecl.
                            // §8.25: a return type sized by the class's
                            // parameters takes the receiver's specialization,
                            // and one that IS a type parameter (`function T
                            // get();`) the type bound there: the plan, made
                            // without a receiver, has 32 bits for any `T`.
                            let bound = ret_bound.as_deref().map(str::trim);
                            let bound_w = bound.and_then(|b| self.type_param_result_width(b));
                            let bound_real =
                                matches!(bound, Some("real" | "realtime" | "shortreal"));
                            let (rw, signed, two_state) =
                                if let (Some(b), Some(w)) = (bound, bound_w) {
                                    (
                                        w,
                                        self.concrete_type_signed(b).unwrap_or(rp.signed),
                                        self.concrete_type_two_state(b),
                                    )
                                } else if bound_real {
                                    (64, true, false)
                                } else if let Some(w) =
                                    self.method_formal_param_width(handle, cname, &f.return_type)
                                {
                                    (w, rp.signed, rp.two_state)
                                } else {
                                    (rp.width, rp.signed, rp.two_state)
                                };
                            let rw = rw.max(1);
                            ret_signed = Some(signed);
                            match self.widths.get_mut(rn) {
                                Some(slot) => *slot = rw,
                                None => {
                                    self.widths.insert(rn.to_string(), rw);
                                }
                            }
                            if signed {
                                if !self.signed_signals.contains(rn) {
                                    class_metadata!(self.signed_signals, insert(rn.to_string()));
                                }
                            } else {
                                class_metadata!(self.signed_signals, remove(rn));
                            }
                            // §13.4.1: type default — x for 4-state (see
                            // the module-function twin above).
                            // §8.25: a return type that is a CLASS TYPE
                            // PARAMETER (`function T get();`) is a handle of
                            // the concrete bound class in THIS receiver's
                            // specialization, so it starts null — a path that
                            // falls off the end (UVM's `find_wrapper_by_name`
                            // does this for an unknown name) must yield null,
                            // not x.
                            if rp.real || bound_real {
                                Value::from_f64(0.0)
                            } else if let Some(b) = bound.filter(|b| {
                                self.module.classes.contains_key(*b)
                                    && !self.module.interfaces.contains(*b)
                            }) {
                                ret_bound_class = Some(b.to_string());
                                Value::zero(rw)
                            } else if two_state {
                                Value::zero(rw)
                            } else {
                                Value::new(rw)
                            }
                        }
                    } else {
                        Value::zero(32)
                    };
                    if let Some(rp) = plan.ret.as_ref()
                        && rp.class.is_none()
                        && !ret_is_string
                        && !rp.collection
                    {
                        init.is_signed = ret_signed.unwrap_or(rp.signed);
                    }
                    if !locals.contains_key(rn) {
                        locals.insert(rn.to_string(), init);
                    }
                    if let ClassMethodKind::Function(f) = &method.kind {
                        if matches!(self.resolve_dt_ref(&f.return_type),
                            DataType::IntegerVector { dimensions, .. }
                            | DataType::Implicit { dimensions, .. } if dimensions.len() > 1)
                        {
                            self.register_method_formal_type_metadata(
                                handle, cname, rn, &f.return_type, true,
                            );
                        } else {
                            self.note_plain_formal_range(rn, &f.return_type);
                        }
                    }
                    // Register the return variable's class type so an
                    // implicit-return `funcname = new()` knows WHICH class to
                    // construct — exactly as a typed local `T t = new()` does
                    // (var_class_types is consulted when a bare `new()` has no
                    // explicit class). Without this the bare `new()` can't
                    // resolve its class and yields a broken instance whose
                    // method calls bind the wrong `this`/params. This is the
                    // `uvm_report_message::new_report_message` form
                    // (`new_report_message = new(name)`); fixing it makes the
                    // real report message's set_action/get_action persist so
                    // the report-server `$display` fires natively.
                    let ret_class = plan.ret.as_ref().and_then(|r| r.class.as_deref());
                    if let Some(cn) = ret_class.or(ret_bound_class.as_deref()) {
                        frame_types.0.insert(rn.to_string(), cn.to_string());
                        if self.var_class_types.get(rn).map(String::as_str) != Some(cn) {
                            self.meta_note(rn);
                            class_metadata!(
                                self.var_class_types,
                                insert(rn.to_string(), cn.to_string())
                            );
                        }
                    }
                }
                // Loop-control flags (`break`/`continue`) are frame-local:
                // save the caller's, clear them for this body, and restore
                // afterward so a `continue`/`break` inside the callee can't
                // leak out and poison the caller's subsequent statements
                // (exec_statement bails when either flag is set).
                let saved_break = self.break_flag;
                let saved_continue = self.continue_flag;
                let saved_return = self.return_flag;
                let saved_return_value = self.return_value.take();
                self.break_flag = false;
                self.continue_flag = false;
                self.return_flag = false;
                // LRM §25.9 virtual-interface formal-arg aliasing
                // (class-method dispatch). Resolve the actuals' vif bindings
                // NOW, while `this_stack` and `local_iface_aliases` are still
                // the CALLER's context (the bound vif lives there), before
                // pushing the callee's.
                let mut iface_alias_frame: HashMap<String, String> = HashMap::default();
                if !(plan_fresh && plan.all_never_vif) {
                    for (i, port) in ports.iter().enumerate() {
                        if (plan_fresh && plan.ports[i].never_vif)
                            || self.vif_collection_formal(port)
                        {
                            continue;
                        }
                        let formal_vif =
                            self.method_formal_vif_kind(handle, &cname, &port.data_type);
                        if formal_vif == Some(false) {
                            continue;
                        }
                        let supplied_arg = args.get(i).filter(|_| arg_supplied(i));
                        if formal_vif == Some(true) {
                            let bound = if matches!(port.direction, PortDirection::Output) {
                                String::new()
                            } else if supplied_arg.is_some()
                                || static_default_override
                                    .as_ref()
                                    .and_then(|(_, sp)| sp.get(i))
                                    .is_some_and(|p| p.default.is_some())
                                || port.default.is_some()
                            {
                                locals
                                    .get(&port.name.name)
                                    .and_then(|v| v.to_u64())
                                    .filter(|&token| token != 0)
                                    .and_then(|token| self.iface_by_token(token))
                                    .map(str::to_string)
                                    .or_else(|| {
                                        supplied_arg
                                            .and_then(|a| self.resolve_vif_rhs_name_strict(a))
                                    })
                                    .unwrap_or_default()
                            } else {
                                String::new()
                            };
                            iface_alias_frame.insert(port.name.name.clone(), bound);
                        } else if !matches!(port.direction, PortDirection::Output)
                            && Self::formal_may_carry_vif(&port.data_type)
                            && self.port_class_ref(port).is_none()
                            && let Some(actual) = supplied_arg
                            && let Some(bound) = self.resolve_vif_rhs_name_strict(actual)
                        {
                            iface_alias_frame.insert(port.name.name.clone(), bound);
                        }
                        if iface_alias_frame.contains_key(&port.name.name)
                            && ref_aliases.remove(&port.name.name).is_some()
                            && let Some(actual) = supplied_arg
                        {
                            output_bindings.push((port.name.name.clone(), actual.clone()));
                        }
                    }
                }
                let vif_frame = if iface_alias_frame.is_empty() {
                    None
                } else {
                    self.consume_vif_argument_return();
                    Some(Box::new(VifAliasFrame {
                        is_task_frame: false,
                        bindings: iface_alias_frame,
                    }))
                };
                // PURE_SV_LRM §8.25: a `static` member of a parameterized
                // class is per-SPECIALIZATION. Reached from an INSTANCE method
                // (e.g. `resource#(T)::my_type` via `r.get_type_handle()->
                // get_type()`) there is no `#(spec)` on the call, so
                // `current_spec` is None and static_prop_key uses the shared
                // `Class::member` cell — while an explicit `Class#(spec)::member`
                // uses `Class#spec::member`. That made get_type() !=
                // get_type_handle(), breaking resource-pool type matching.
                // Seed current_spec from the instance's own type bindings so
                // both paths key the same per-spec cell. Sig = the type params'
                // bound leaf names in declaration order (the parser now captures
                // builtin type args as Ident leaf names, so this matches
                // extract_call_spec's type_args_text).
                // §8.25 (seeded callee spec — see
                // seed_callee_spec_from_instance): interpreter-route parity
                // for per-specialization statics. §8.15: an active `super.`
                // level binding is consumed there, so the parent's frame keeps
                // the parent's parameters.
                let saved_spec = self.seed_callee_spec_from_instance(handle, &cname);
                self.this_stack.push(Some(handle));
                // §23.8 / §23.10.1: hierarchical names in the method body
                // resolve upward from the object's CREATION scope, not the
                // caller's. Installed as the resolve hint (the upward walk
                // tries `current_scope` first, then the hint), so a proxy
                // object built inside a bound module finds its binder's
                // host signals even when the call comes from the top level.
                // §8/§23.9: an object of a class declared inside a module
                // runs in its instance (`modclass_instance`), whichever scope
                // made the call.
                let modclass_inst = if self.any_modclass() {
                    self.modclass_instance(handle)
                } else {
                    None
                };
                let saved_resolve_hint = {
                    // `creation_scope` is kept in `%m` form (`tb.u_w`, top
                    // module first) for the method's own `%m`; the
                    // resolution hint must be instance-relative (`u_w`,
                    // the key form of every signal). Installing the `%m`
                    // form made every hinted lookup miss, so a method of an
                    // object built inside `u_w` could not read `u_w`'s own
                    // variables or reach its sibling instances (issue #155).
                    let birth = match &modclass_inst {
                        Some(inst) => inst.clone(),
                        None => self.instance_relative_scope(
                            self.heap
                                .get(handle)
                                .and_then(|o| o.as_ref())
                                .map(|i| i.creation_scope())
                                .unwrap_or_default(),
                        ),
                    };
                    if birth.is_empty() {
                        None
                    } else {
                        let prev = self.name_resolve_hint.borrow().clone();
                        *self.name_resolve_hint.borrow_mut() = Some(birth);
                        Some(prev)
                    }
                };
                self.commit_formal_dyn(formal_dyn);
                // Its collections (kept out of the name resolution above)
                // through the call's rename frame, under every formal and
                // local of the body.
                let saved_modclass = modclass_inst.map(|inst| {
                    self.modclass_rename_frame(handle, &cname, &inst);
                    self.modclass_depth.set(self.modclass_depth.get() + 1);
                    self.activation_scope.replace(Some(inst))
                });
                let aliased_formals = !ref_aliases.is_empty();
                let ref_frame = aliased_formals || self.ref_redirect_possible();
                if ref_frame {
                    if ref_aliases
                        .values()
                        .any(|s| Self::is_ref_elem_storage(s))
                    {
                        self.ref_park_flags |= super::ref_aliases::REF_PARK_ELEMS;
                    }
                    self.ref_pins_acquire(&ref_aliases);
                    self.ref_alias_stack.push(ref_aliases);
                    self.ref_identity_stack.push(Vec::new());
                    self.ref_binding_stack.push(HashMap::default());
                    self.refresh_ref_redirect_hot();
                }
                self.install_struct_formal_colls(struct_coll_in_base);
                self.push_local_frame_typed(locals, frame_types);
                // §8.6, §6.21: class methods have their own automatic
                // activation even when called by a static task.
                let caller_static_task = self.current_static_task.take();
                self.open_decl_shadow_frame();
                // Record the `local_stack` depth BEFORE this method's own
                // frame (i.e. the count of caller frames) so that
                // `get_expr_type_name`'s `in_any_frame` check only considers
                // the current method's locals — not a caller's same-named
                // local that leaked into the flat `var_class_types` map.
                self.method_local_base.push(self.local_stack.len() - 1);
                // §8.7 ctor-time binding (reference behavior): while class
                // C's `new` body runs, an unqualified method call on `this`
                // binds within C's own chain — a derived override must not
                // run against a partially-constructed object.
                if method_name == "new" {
                    self.ctor_class_stack.push((handle, cname.clone()));
                    if self
                        .pending_class_initializers
                        .get(&handle)
                        .is_some_and(|classes| {
                            classes.iter().any(|cd| {
                                cd.name == *cname
                                    || self
                                        .module
                                        .classes
                                        .get(cname.as_str())
                                        .is_some_and(|target| std::sync::Arc::ptr_eq(target, cd))
                            })
                        })
                        && !plan.calls_super_new
                    {
                        self.initialize_implicit_constructor_base(handle, cname);
                        self.initialize_pending_class_properties(handle, cname);
                    }
                }
                // Push the callee's lexical class context BEFORE resolving its
                // return-type metadata (`tp_ret_fit`, `ret_conv`, `static_dyn_w`).
                // All actual arguments have already been evaluated above, so the
                // caller's scope is no longer active; leaving the caller's class
                // on `class_context_stack` caused `arg_scope_caller_spec()` to
                // resolve a callee return type `T` against a caller's same-named
                // `T` (e.g. `bit [7:0]`), truncating returned handles to 8 bits.
                self.class_context_stack.push(Some(cname.clone()));
                // A function returning a bare type-parameter name: the
                // width and signedness of the type bound on this object, for
                // the return fit below (§6.20.2).
                let tp_ret_fit: Option<(u32, Option<bool>)> = match &method.kind {
                    ClassMethodKind::Function(f) => match &f.return_type {
                        DataType::TypeReference { name, .. }
                            if self.class_member_names().params.contains(&name.name.name) =>
                        {
                            self.type_param_concrete_in(&f.return_type, &cname)
                                .and_then(|c| {
                                    let c = c.trim();
                                    Some((
                                        self.type_param_result_width(c)?,
                                        self.concrete_type_signed(c),
                                    ))
                                })
                        }
                        _ => None,
                    },
                    _ => None,
                };
                // §13.4.1: the numeric kind of the declared return type, for
                // the value conversion at the return below.
                let ret_conv = match (&method.kind, plan.ret.as_ref()) {
                    // A class-handle return (the common UVM shape): no lookup.
                    (ClassMethodKind::Function(_), Some(r))
                        if r.class.is_some() && plan.type_gen == self.type_tables_gen =>
                    {
                        RetConv::Keep
                    }
                    (ClassMethodKind::Function(f), _) if method_name != "new" => {
                        self.method_ret_conv(&f.return_type, &cname)
                    }
                    _ => RetConv::Keep,
                };
                // A STATIC call (no object) of a function whose return is
                // sized by a class parameter: the call's specialization
                // sizes it, there being no instance to read it from.
                let static_dyn_w: Option<u32> = match &dyn_ret_type {
                    Some(rt) if self.heap.get(handle).and_then(|o| o.as_ref()).is_none() => {
                        self.class_param_sized_width(rt)
                    }
                    _ => None,
                };
                self.local_iface_aliases.push(vif_frame);
                // §13.4: a FUNCTION method may return a collection (queue /
                // unsized dynamic array) via a LITERAL (`return '{}` /
                // `return '{...}`). The free-function `Return` handler routes
                // those through `fn_ret_collection_stack`, so push the flag
                // here too — otherwise the shared `StatementKind::Return`
                // lost the whole collection (an empty `'{}` came back as a
                // one-element queue when assigned to a queue variable).
                let method_ret_collection = match (&method.kind, plan.ret.as_ref()) {
                    (ClassMethodKind::Function(_), Some(r))
                        if plan.type_gen == self.type_tables_gen =>
                    {
                        r.collection
                    }
                    (ClassMethodKind::Function(f), _) => {
                        self.fn_returns_collection(&f.return_type)
                            || self.typedef_fixed_nd_dims(&f.return_type).is_some()
                    }
                    _ => false,
                };
                self.fn_ret_collection_stack.push(method_ret_collection);
                // §13.4/§7.9.9: and whether it returns an ASSOCIATIVE array,
                // so `return w;` snapshots the local before the frame is
                // torn down (as for a free function); the caller read an
                // empty array.
                let method_ret_assoc = match &method.kind {
                    ClassMethodKind::Function(f) => matches!(
                        self.fn_ret_coll_dims(&f.return_type)
                            .as_ref()
                            .and_then(|d| d.first()),
                        Some(crate::ast::types::UnpackedDimension::Associative { .. })
                    ),
                    _ => false,
                };
                self.fn_ret_assoc_stack.push(method_ret_assoc);
                let method_ret_ctx = match &method.kind {
                    // §11.6.1: `return a + b;` is sized by the type bound to
                    // `T`, not by its operands.
                    ClassMethodKind::Function(f) => tp_ret_fit.map_or_else(
                        || match &dyn_ret_type {
                            // §8.25: a return range sized by a class
                            // parameter — value or TYPE
                            // (`logic [$bits(TD):0]`) — sizes the return
                            // expression in the assignment-like context of
                            // the return type; resolve it against this
                            // object's bindings so the carry out of
                            // `return a + b;` survives.
                            Some(rt) => {
                                self.instance_dyn_ret_width(handle, rt, static_dyn_w)
                            }
                            None => self
                                .scalar_formal_integral(&f.return_type)
                                .map_or(0, |(w, _)| w),
                        },
                        |(w, _)| w,
                    ),
                    _ => 0,
                };
                self.fn_ret_ctx_stack.push(method_ret_ctx);
                let frame = match &method.kind {
                    ClassMethodKind::Function(f) if self.method_dt_is_event(handle, cname, &f.return_type) => {
                        ReturnPatternType::Event
                    }
                    ClassMethodKind::Function(f) if Self::ret_may_take_pattern(&f.return_type) => {
                        ReturnPatternType::Method(method.clone())
                    }
                    _ => ReturnPatternType::NotPacked,
                };
                self.fn_ret_frames.push(frame);
                // §13.4.1: a method returning a queue, dynamic or associative
                // array has a return VARIABLE of that type, which the body may
                // fill in place (`build[k] = v`); declare it as a collection
                // local, as for a free function.
                let method_ret_coll: Option<crate::ast::decl::FunctionDeclaration> =
                    match &method.kind {
                        ClassMethodKind::Function(f)
                            if fn_ret_name.is_some()
                                && (self.fn_ret_coll_dims(&f.return_type).is_some()
                                    || self.typedef_fixed_nd_dims(&f.return_type).is_some()) =>
                        {
                            Some(f.clone())
                        }
                        _ => None,
                    };
                if let (Some(f), Some(rn)) = (&method_ret_coll, fn_ret_name) {
                    if let Some(frame) = self.local_stack.last_mut() {
                        frame.make_mut().remove(rn);
                    }
                    self.widths.remove(rn);
                    let decl = Statement::new(
                        StatementKind::VarDecl {
                            data_type: f.return_type.clone(),
                            lifetime: None,
                            declarators: vec![crate::ast::stmt::VarDeclarator {
                                decl: crate::ast::binding::Bound::UNSET,
                                name: f.name.name.clone(),
                                dimensions: Vec::new(),
                                init: None,
                                span: f.span,
                            }],
                        },
                        f.span,
                    );
                    self.exec_statement(&decl);
                }
                // §6.21: open a static-local sync frame so a `static`
                // local declared in the method body persists across calls.
                // (Class methods previously never opened one — only free
                // functions/tasks did — so a `static this_type m_inst;`
                // inside `get()` was re-initialized every call and class
                // factory singletons never survived.) The key itself is
                // made class/spec-aware at the declaration site above.
                let sync_name = self.sync_frame_name(method_name);
                self.static_local_syncs.push((sync_name, Vec::new()));
                // §21.2.1.7: the method body starts its own `%m` chain (see
                // `m_path`); the caller's named blocks are not its scope.
                let saved_m_scope = std::mem::take(&mut self.m_scope_stack);
                // Sampled-method profiler: publish this method as in-flight
                // so a sampler thread can build a wall-time histogram. Use a
                // save/restore guard so nested method calls (which re-enter
                // this function) surface the INNERMOST active method while
                // running, then restore the caller's on the way out. Gated by
                // SAMPLER_READY so normal runs pay only a predicted branch.
                let _prev_meth = if SAMPLER_READY.load(Ordering::Relaxed) {
                    sampler_register_name(fnv_name(method_name), method_name);
                    Some(CUR_METHOD_HASH.swap(fnv_name(method_name), Ordering::Relaxed))
                } else {
                    None
                };
                // Planner split: publish whether THIS method's body runs as
                // bytecode (true) or the AST interpreter (false), restored
                // alongside _prev_meth above when the method returns.
                let _prev_compiled = if SAMPLER_READY.load(Ordering::Relaxed) {
                    Some(CUR_METHOD_COMPILED.swap(false, Ordering::Relaxed))
                } else {
                    None
                };
                // class-perf pilot: a lowered Function body may run as
                // bytecode instead of the AST interpreter.
                // `try_run_compiled_method` returns None unless every
                // statement lowered, or runs as a statement fallback carrying
                // the registers it touches, in which case the value is
                // byte-identical to the interpreter by construction (the
                // compiled block reads `this` members and locals from the same
                // heap / register file the AST path uses).
                // Wait-free tasks compile like functions, after the same
                // call-count tier: compiling every task on its first call
                // paid a whole plan + compile for each of the many tasks a
                // UVM run calls only a few times.
                let is_fn_method = matches!(method.kind, ClassMethodKind::Function(_));
                if is_fn_method {
                    self.in_function_depth += 1;
                }
                let mut ast_string_cleanup = None;
                let compiled_val = if compiled_methods_enabled() {
                    if !aliased_formals {
                        self.try_run_compiled_method(
                            handle,
                            cname,
                            method_name,
                            ports,
                            body,
                            fn_ret_name,
                            ret_is_string,
                            tp_ret_fit.map(|(w, _)| w),
                            CompiledBodyKind::of(&method.kind),
                        )
                    } else {
                        let body_refs: Vec<&Statement> = body.iter().collect();
                        let exact = self.ref_alias_stack.last().is_some_and(|a| {
                            self.ref_copy_is_exact(
                                a,
                                &output_bindings,
                                &default_out_bindings,
                                Some(cname),
                                &body_refs,
                            )
                        });
                        if exact {
                            let parked = std::mem::take(self.ref_alias_stack.last_mut().unwrap());
                            self.refresh_ref_redirect_hot();
                            let res = self.try_run_compiled_method(
                                handle,
                                cname,
                                method_name,
                                ports,
                                body,
                                fn_ret_name,
                                ret_is_string,
                                tp_ret_fit.map(|(w, _)| w),
                                CompiledBodyKind::of(&method.kind),
                            );
                            if res.is_some() {
                                for (formal, storage) in &parked {
                                    if let Some(v) =
                                        self.local_stack.last().and_then(|f| f.get(formal)).cloned()
                                    {
                                        self.ref_alias_write(storage, &v);
                                    }
                                }
                            }
                            *self.ref_alias_stack.last_mut().unwrap() = parked;
                            self.refresh_ref_redirect_hot();
                            res
                        } else {
                            None
                        }
                    }
                } else {
                    None
                };
                if let Some(cval) = compiled_val {
                    // As for a free function (`eval_user_function`): an array
                    // left in the return variable is read below.
                    if method_ret_coll.is_none() || self.pending_ret_collection.is_some() {
                        self.return_value = Some(cval);
                    }
                } else {
                    if aliased_formals
                        && let Some(aliases) = self.ref_alias_stack.last()
                        && let Some(frame) = self.local_stack.last_mut()
                    {
                        let frame = frame.make_mut();
                        for (formal, storage) in aliases {
                            if formal == storage {
                                frame.remove(formal);
                            }
                        }
                    }
                    // §8.25, §13.4.1: the implicit result variable has
                    // the specialization's resolved type, like the result.
                    let string_ret = fn_ret_name.filter(|_| ret_is_string);
                    let string_frame = self.method_string_frame_begin(
                        cname,
                        ports,
                        matches!(method.kind, ClassMethodKind::Function(_)),
                        string_ret,
                        found_string_props.clone(),
                    );
                    // class-perf loop-heat boost (pass C): while this method
                    // body runs on the AST interpreter, attribute its loop
                    // back-edges to it so the measured-heat gate can admit
                    // repeat-loop bodies WITHOUT compiling short UVM loops.
                    // Only wait-free loop candidates are tracked (memoized via
                    // is_loop_candidate / pass B), and only when the boost is
                    // enabled; when off the heat stack stays empty and
                    // `record_ast_loop_heat` is a no-op, keeping the default
                    // path flat.
                    let heat_key = if compiled_methods_enabled() && method_boost_enabled() {
                        let kind_of = CompiledBodyKind::of(&method.kind);
                        match (
                            self.compiled_class_method_ids.get(cname.as_str()).copied(),
                            self.compiled_class_method_ids.get(method_name).copied(),
                        ) {
                            (Some(c), Some(m)) => {
                                let key = (c, m, self.instance_spec_id(handle));
                                if self.is_loop_candidate(key, cname, &kind_of, body) {
                                    Some(key)
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(k) = heat_key {
                        self.compiled_method_heat_stack.push(k);
                    }
                    let typedef_undo_mark = self.local_typedef_undo.len();
                    for stmt in body {
                        self.exec_statement(stmt);
                        if self.break_flag || self.return_flag {
                            break;
                        }
                    }
                    if self.local_typedef_undo.len() > typedef_undo_mark {
                        self.restore_local_typedefs(typedef_undo_mark);
                    }
                    if heat_key.is_some() {
                        self.compiled_method_heat_stack.pop();
                    }
                    ast_string_cleanup = Some(string_frame);
                } // end else: AST interpreter path
                if is_fn_method {
                    self.in_function_depth -= 1;
                }
                if let Some(prev) = _prev_meth {
                    CUR_METHOD_HASH.store(prev, Ordering::Relaxed);
                }
                if let Some(prev) = _prev_compiled {
                    CUR_METHOD_COMPILED.store(prev, Ordering::Relaxed);
                }
                // Write back any static locals declared in this body before
                // the locals frame is dropped.
                self.sync_static_locals();
                self.current_static_task = caller_static_task;
                self.fn_ret_collection_stack.pop();
                self.fn_ret_assoc_stack.pop();
                self.fn_ret_ctx_stack.pop();
                self.fn_ret_frames.pop();
                // Declaration snapshots describe this activation's string
                // flags. Restore them before reinstating the caller's flags
                // (§6.21/§23.8), or an integral shadow can erase the caller's
                // string classification after it has already been restored.
                self.close_decl_shadow_frame();
                if let Some(string_frame) = ast_string_cleanup {
                    self.method_string_frame_end(string_frame);
                }
                self.restore_spec_pooled(saved_spec);
                if let Some(prev) = saved_resolve_hint {
                    *self.name_resolve_hint.borrow_mut() = prev;
                }
                if let Some(prev) = saved_modclass {
                    self.modclass_depth.set(self.modclass_depth.get() - 1);
                    *self.activation_scope.borrow_mut() = prev;
                }
                let vif_alias_ended = self.local_iface_aliases.pop().flatten();
                if self.parked_from_exec {
                    // The process was parked by exec_statement's Wait handler.
                    // Keep break/return flags set so they propagate up to
                    // run_process_stmts. Don't restore the saved values.
                } else {
                    self.break_flag = saved_break;
                    self.continue_flag = saved_continue;
                    self.return_flag = saved_return;
                }
                if method_name == "new" {
                    self.ctor_class_stack.pop();
                    if let Some((caller_handle, caller_class)) =
                        self.ctor_class_stack.last().cloned()
                        && caller_handle == handle
                    {
                        self.initialize_pending_class_properties(handle, &caller_class);
                    }
                }
                self.m_scope_stack = saved_m_scope;
                self.class_context_stack.pop();
                self.method_local_base.pop();
                // §13.4.1: a method returning an UNPACKED struct has no single
                // return cell — its members are frame leaves, so the bare name
                // read back x. Collapse them into the packed form while the
                // frame is still live, exactly as a free function does.
                let unpacked_ret_su = match (&method.kind, plan.ret.as_ref()) {
                    (ClassMethodKind::Function(_), Some(r))
                        if plan.type_gen == self.type_tables_gen =>
                    {
                        r.unpacked.clone()
                    }
                    (ClassMethodKind::Function(f), _) => self.unpacked_struct_of(&f.return_type),
                    _ => None,
                }
                .or(ret_bound_su);
                if let (Some(rn), Some(su)) = (fn_ret_name, unpacked_ret_su.as_ref()) {
                    if self.return_value.is_none() {
                        if let Some(v) = self.pack_unpacked_struct(rn, &su.clone()) {
                            self.return_value = Some(v);
                        }
                    }
                }
                // Falling off the end of a collection-returning method hands
                // its return variable over as `return f;` does.
                if let (Some(_), Some(rn)) = (&method_ret_coll, fn_ret_name)
                    && self.return_value.is_none()
                {
                    let n = self
                        .dyn_name_lookup(rn)
                        .map(str::to_string)
                        .unwrap_or_else(|| rn.to_string());
                    if self.is_associative_array(&n) {
                        self.snapshot_ret_assoc(&n);
                        self.return_value = Some(Value::zero(32));
                    } else if self.has_dynamic_array(&n) {
                        if let Some(su) = self.queue_elem_struct(&n) {
                            let len = self.get_queue_size(&n) as i64;
                            let idx: Vec<i64> = (0..len).collect();
                            self.snapshot_ret_structs(&n, &idx, &su);
                        } else {
                            const RET_SNAP: &str = "__xz_ret_coll__";
                            self.copy_whole_queue(RET_SNAP, &n);
                            self.pending_ret_collection = Some(RET_SNAP.to_string());
                        }
                        self.return_value = Some(Value::zero(32));
                    } else if self.snapshot_ret_fixed(&n) {
                        self.return_value = Some(Value::zero(32));
                    }
                }
                let implicit = fn_ret_name.and_then(|rn| {
                    let lv = self.local_stack.last().and_then(|m| m.get(rn).cloned());
                    // A `funcname = {a, b, ...}` string-concat assignment is
                    // serviced by the string-concat path, which writes the
                    // result via set_signal_value_by_name (the SIGNAL store),
                    // not the local frame — so a string return whose local is
                    // still empty has its real value in the signal store.
                    if ret_is_string && lv.as_ref().is_none_or(|v| v.to_sv_string().is_empty()) {
                        self.get_signal_value_by_name(rn).or(lv)
                    } else {
                        lv
                    }
                });
                let mut ret = self
                    .return_value
                    .take()
                    .or(implicit)
                    .unwrap_or(Value::zero(32));
                self.return_value = saved_return_value;
                if Self::ret_needs_convert(&ret, ret_conv)
                    && !ret_is_string
                    && let ClassMethodKind::Function(f) = &method.kind
                {
                    let (w, sg) = self.method_ret_typedef_fit(&f.return_type, &cname);
                    ret = Self::ret_convert(ret, ret_conv, w, sg);
                }
                // §8.25: a return typed by a class typedef sized by a class
                // value parameter (`typedef bit [W-1:0] vec_t;`).
                if dyn_ret_type.is_none()
                    && !ret.is_real
                    && !ret_is_string
                    && let ClassMethodKind::Function(f) = &method.kind
                    && matches!(&f.return_type, DataType::TypeReference { .. })
                    && let Some(w) = self.method_formal_param_width(handle, &cname, &f.return_type)
                {
                    if w != ret.width || ret.is_fill {
                        ret = ret.resize_for_assign(w);
                    }
                    if let DataType::TypeReference { name, .. } = &f.return_type
                        && let Some(td) = self.class_local_typedef(&cname, &name.name.name)
                    {
                        ret.is_signed = super::elaborate::is_type_signed(td);
                    }
                }
                // Per-instance return clamp for a class-parameter-sized
                // return type: `box#(4)` with `function bit [W-1:0] mk()`
                // must hand back 4 bits, not whatever width the body's
                // last assignment happened to carry.
                if let Some(rt) = &dyn_ret_type {
                    if !ret.is_real {
                        let w = self.instance_dyn_ret_width(handle, rt, static_dyn_w);
                        if w > 0 && (w != ret.width || ret.is_fill) {
                            ret = ret.resize_for_assign(w);
                        }
                    }
                }
                // §6.20.2 / §8.25: a return typed by a TYPE PARAMETER
                // (`function T get();`) takes the type bound on this object
                // — `return '1` is eight 1s for `T = byte`, not one.
                if let Some((w, sg)) = tp_ret_fit.filter(|_| !ret.is_real) {
                    if w != ret.width || ret.is_fill {
                        ret = ret.resize_for_assign(w);
                    }
                    if let Some(sg) = sg {
                        ret.is_signed = sg;
                    }
                }
                // §13.4.1: a class method's return takes its DECLARED type,
                // exactly as a module-level function's does. Only the
                // parameter-sized case above was handled, so
                // `function bit [15:0] u; return -1;` handed back the
                // literal's signedness and `c.u() > 0` read it as -1.
                if let ClassMethodKind::Function(f) = &method.kind {
                    // Only PLAINLY integral declared types are stamped — a
                    // TypeReference may name a class (the return is a heap
                    // HANDLE whose "width" is meaningless and whose value
                    // must pass through untouched), and Implicit means no
                    // declared type at all. The first version of this stamp
                    // resized those and broke handle-returning methods.
                    let plainly_integral = matches!(
                        f.return_type,
                        DataType::IntegerVector { .. } | DataType::IntegerAtom { .. }
                    );
                    if plainly_integral && !ret.is_real && !ret_is_string && dyn_ret_type.is_none()
                    {
                        let w = match plan.ret.as_ref() {
                            Some(r) if plan.type_gen == self.type_tables_gen => r.width,
                            _ => resolve_type_width(
                                &f.return_type,
                                Some(&self.module.parameters),
                                Some(&self.module.typedefs),
                            ),
                        };
                        if w > 0 && (w != ret.width || ret.is_fill) {
                            ret = ret.resize_for_assign(w);
                        }
                        ret.is_signed = plan.ret.as_ref().map_or_else(
                            || super::elaborate::is_type_signed(&f.return_type),
                            |r| r.signed,
                        );
                    }
                }
                // §13.4.1: a typedef of an integer has the same signing
                // as the underlying type. Unresolved handle types pass through.
                if !ret.is_real && !ret_is_string && dyn_ret_type.is_none()
                    && let ClassMethodKind::Function(f) = &method.kind
                    && let DataType::TypeReference { name, dimensions, .. } = &f.return_type
                    && dimensions.is_empty()
                {
                    let base = if name.has_scope() { None } else {
                        self.class_local_typedef(&cname, &name.name.name)
                    }.unwrap_or(&f.return_type);
                    let ty = super::elaborate::resolve_typedef_chain(base, self.method_typedef_types());
                    if matches!(ty, DataType::IntegerVector { .. } | DataType::IntegerAtom { .. }) {
                        ret.is_signed = super::elaborate::is_type_signed(ty);
                    }
                }
                ret = Self::ret_two_state(ret, ret_conv);
                // Snapshot output/ref formal values before dropping locals.
                let writebacks: Vec<(String, Value, Expression)> = output_bindings
                    .iter()
                    .filter_map(|(pn, caller)| {
                        self.local_stack
                            .last()
                            .and_then(|l| l.get(pn).cloned())
                            .map(|v| (pn.clone(), v, caller.clone()))
                    })
                    .collect();
                // Member-wise struct output formals: snapshot each member
                // local (`o.a`, `o.b`) before the frame is popped.
                let struct_wb: Vec<(Expression, Value)> = struct_output_writebacks
                    .iter()
                    .filter_map(|(local_key, caller_lval)| {
                        self.local_stack
                            .last()
                            .and_then(|l| l.get(local_key).cloned())
                            .map(|v| (caller_lval.clone(), v))
                    })
                    .collect();
                let default_wb = if default_out_bindings.is_empty() {
                    Vec::new()
                } else {
                    self.snapshot_default_outs(&default_out_bindings)
                };
                if ref_frame {
                    let frame = self.ref_alias_stack.pop().unwrap();
                    self.ref_pins_release(&frame);
                    self.ref_binding_stack.pop();
                    self.ref_identity_stack.pop();
                    self.refresh_ref_redirect_hot();
                }
                self.pop_local_frame();
                if !default_wb.is_empty() {
                    self.apply_default_outs(default_wb, &cname);
                }
                self.this_stack.pop();
                // Capture the callee's formals, restore the caller's
                // shadowed storage, then apply — see `stage_queue_param`.
                let mut staged_wb: Vec<(String, String)> = Vec::new();
                for (param, caller) in &queue_writebacks {
                    if caller.is_empty() || param == caller {
                        continue;
                    }
                    let tmp = self.stage_queue_param(param);
                    staged_wb.push((tmp, caller.clone()));
                }
                // An assoc OUTPUT formal's per-call key is torn down by the
                // restore below, so stage its element data onto a temp key
                // now; the writeback applies after the restore (the caller's
                // shadowed storage is then put back — doing the copy now
                // would let a same-name callee local wipe it).
                let assoc_params = std::mem::take(&mut assoc_params);
                let assoc_wb = self.stage_assoc_writebacks(
                    assoc_params
                        .iter()
                        .map(|(p, c, out, _)| (p.as_str(), c.as_str(), *out)),
                );
                let staged_arrays = self.stage_array_writebacks(&array_writebacks);
                self.pop_and_restore_queue_frame();
                for (tmp, caller) in staged_wb {
                    self.writeback_queue_param(&tmp, &caller);
                    self.drop_staged_queue(&tmp);
                }
                // The caller's shadowed storage is now restored — apply the
                // deferred assoc writebacks (from staged temp keys).
                self.apply_assoc_writebacks(assoc_wb);
                for (param, caller, _is_out, prior) in assoc_params {
                    if param == caller {
                        // Identity binding — the body's writes landed directly
                        // in the caller's namespace; just restore the prior
                        // registration (a nested same-name formal must not
                        // leave the flat `module.associative_arrays` entry
                        // clobbered).
                        match prior {
                            Some(v) => {
                                class_metadata!(
                                    self.module.associative_arrays,
                                    insert(param.clone(), v)
                                );
                            }
                            None => {
                                class_metadata!(self.module.associative_arrays, remove(&param));
                            }
                        }
                        continue;
                    }
                    // `is_out` element copy already applied from the staged
                    // temp key above — the formal's per-call key is gone now,
                    // so calling ``writeback_assoc_param`` would wipe the
                    // restored caller's data. Purge alone.
                    self.purge_assoc_param(&param, prior);
                }
                // §13.5.2: copy `output`/`inout`/`ref` fixed-array formals
                // back onto the caller's array (a plain `input` formal is
                // by value and must NOT write back — §18.5.12 relies on
                // that for array args to constraint functions).
                if !array_writebacks.is_empty() {
                    self.writeback_array_args(&staged_arrays);
                    self.purge_array_formals(&staged_arrays);
                    self.purge_array_formals(&array_writebacks);
                }
                if !array_inputs.is_empty() {
                    self.purge_array_formals(&array_inputs);
                }
                for (pn, v, caller) in writebacks {
                    if let Some(canon) = Self::decode_event_handle_value(&v) {
                        self.assign_event_handle_canon(&caller, &canon);
                        continue;
                    }
                    self.vif_writeback(
                        &caller,
                        &v,
                        vif_alias_ended
                            .as_deref()
                            .and_then(|f| f.bindings.get(&pn))
                            .map(String::as_str),
                    );
                }
                for (caller_lval, v) in struct_wb {
                    self.assign_value(&caller_lval, &v);
                }
                if let Some(frame) = meta_open.then(|| self.meta_frames.pop()).flatten() {
                    if !frame.full {
                        self.meta_pending -= 1;
                    }
                    // The saved names in the eager order (last position
                    // first); a name never written still holds its entry
                    // state.
                    let mut formal_parts = frame.parts;
                    formal_parts.sort_by_key(|(k, _)| *k);
                    while let Some((k, parts)) = formal_parts.pop() {
                        let n = match ports.get(k) {
                            Some(p) => p.name.name.as_str(),
                            None => fn_ret_name.unwrap_or_default(),
                        };
                        self.restore_formal_parts(n, parts);
                    }
                    if self.formal_parts_pool.len() < 64 {
                        self.formal_parts_pool.push(formal_parts);
                    }
                }
                return ret;
            }
        }
        Value::zero(32)
    }
}
